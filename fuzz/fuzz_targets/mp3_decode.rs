#![no_main]
use libfuzzer_sys::fuzz_target;
use qy_codec_mp3::{Buffers, FrameDecoder, Mp3Decoder};
use qy_testkit::{Chunking, decode};
use std::sync::{Mutex, OnceLock};
fn leak<T: Default + Clone>(n: usize) -> &'static mut [T] {
    Box::leak(vec![T::default(); n].into_boxed_slice())
}
fn make() -> Mp3Decoder {
    Mp3Decoder::new(
        FrameDecoder::new(Buffers {
            pcm: leak(2304),
            quant: leak(1152),
            spectrum: leak(1152),
            overlap: leak(1152),
            hybrid: leak(1152),
            work: leak(576),
            polyphase: leak(2048),
            reservoir: leak(2048),
            scalefactors: leak(128),
            intensity_limits: leak(64),
        })
        .unwrap(),
        2048,
    )
    .unwrap()
}
fuzz_target!(|bytes: &[u8]| {
    let Some((&seed, bytes)) = bytes.split_first() else {
        return;
    };
    static STATE: OnceLock<Mutex<Mp3Decoder>> = OnceLock::new();
    let mut d = STATE.get_or_init(|| Mutex::new(make())).lock().unwrap();
    let whole = decode(&mut *d, bytes, Chunking::Whole).unwrap();
    let details = (d.last_detail(), d.skipped_tag_bytes(), d.gapless());
    assert_eq!(
        whole,
        decode(
            &mut *d,
            bytes,
            Chunking::Random {
                seed: u64::from(seed) + 1,
                max: 97
            }
        )
        .unwrap()
    );
    assert_eq!(
        details,
        (d.last_detail(), d.skipped_tag_bytes(), d.gapless())
    );
});
