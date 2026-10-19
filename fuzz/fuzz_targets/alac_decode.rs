#![no_main]
use libfuzzer_sys::fuzz_target;
use qy_codec_alac::{AlacDecoder, AlacPackets};
use qy_testkit::{Chunking, decode};
use std::sync::{Mutex, OnceLock};
fn leak<T: Default + Clone>(n: usize) -> &'static mut [T] {
    Box::leak(vec![T::default(); n].into_boxed_slice())
}
fuzz_target!(|bytes: &[u8]| {
    // Optional diagnostic only: preserve the active input if a watchdog reports
    // a slow case. Disabled unless explicitly requested via the environment.
    static TRACE: OnceLock<Option<std::path::PathBuf>> = OnceLock::new();
    if let Some(path) = TRACE.get_or_init(|| std::env::var_os("QY_FUZZ_TRACE").map(Into::into)) {
        std::fs::write(path, bytes).unwrap();
    }
    let Some((&seed, bytes)) = bytes.split_first() else {
        return;
    };
    static DECODER: OnceLock<Mutex<AlacDecoder>> = OnceLock::new();
    let lock = DECODER.get_or_init(|| {
        Mutex::new(
            AlacDecoder::new(
                AlacPackets::new(leak(8192), leak(8192)).unwrap(),
                leak(65536),
                65536,
            )
            .unwrap(),
        )
    });
    let mut d = lock.lock().unwrap();
    let whole = decode(&mut *d, bytes, Chunking::Whole).unwrap();
    let details = (d.last_detail(), d.audio().last_detail());
    let split = decode(
        &mut *d,
        bytes,
        Chunking::Random {
            seed: u64::from(seed) + 1,
            max: 97,
        },
    )
    .unwrap();
    assert_eq!(whole, split);
    assert_eq!(details, (d.last_detail(), d.audio().last_detail()));
});
