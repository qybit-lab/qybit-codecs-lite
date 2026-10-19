#![no_main]
use libfuzzer_sys::fuzz_target;
use qy_codecs_lite_desktop::FastStartSource;
use qy_player::TrackSource;
use std::{
    io::{self, Cursor, Read, Seek, SeekFrom},
    sync::{Arc, Mutex, OnceLock},
};
struct Input(Arc<Mutex<Vec<u8>>>);
impl TrackSource for Input {
    type Reader = Cursor<Vec<u8>>;
    fn count(&self) -> u32 {
        1
    }
    fn open(&mut self, track: u32) -> io::Result<Self::Reader> {
        if track != 0 {
            return Err(io::ErrorKind::NotFound.into());
        }
        Ok(Cursor::new(self.0.lock().unwrap().clone()))
    }
}
type State = (Mutex<FastStartSource<Input>>, Arc<Mutex<Vec<u8>>>);
fuzz_target!(|bytes: &[u8]| {
    let Some((_, bytes)) = bytes.split_first() else {
        return;
    };
    static STATE: OnceLock<State> = OnceLock::new();
    let (source, input) = STATE.get_or_init(|| {
        let input = Arc::new(Mutex::new(vec![]));
        (
            Mutex::new(FastStartSource::new(
                Input(Arc::clone(&input)),
                Box::leak(vec![0; 65536].into_boxed_slice()),
            )),
            input,
        )
    });
    *input.lock().unwrap() = bytes.to_vec();
    let mut source = source.lock().unwrap();
    let mut reader = match source.open(0) {
        Ok(reader) => reader,
        Err(first) => {
            // A failed prepare must release the workspace, not poison the pool.
            let second = match source.open(0) {
                Ok(_) => panic!("inconsistent open"),
                Err(e) => e,
            };
            assert_eq!(first.kind(), second.kind());
            return;
        }
    };
    let mut normalized = vec![];
    reader.read_to_end(&mut normalized).unwrap();
    assert_eq!(normalized.len(), bytes.len());
    for at in [0, 7, 12, bytes.len() / 2, bytes.len(), bytes.len() + 7] {
        assert_eq!(reader.seek(SeekFrom::Start(at as u64)).unwrap(), at as u64);
        let mut buf = [0; 97];
        let n = reader.read(&mut buf).unwrap();
        assert_eq!(
            &buf[..n],
            &normalized[at.min(normalized.len())..(at + n).min(normalized.len())]
        );
    }
    drop(reader);
    let mut reader = source.open(0).unwrap();
    let mut split = vec![];
    loop {
        let mut buf = [0; 37];
        let n = reader.read(&mut buf).unwrap();
        if n == 0 {
            break;
        }
        split.extend_from_slice(&buf[..n]);
    }
    assert_eq!(normalized, split);
});
