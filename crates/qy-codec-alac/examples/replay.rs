//! Reproduce an ALAC fuzz input outside sanitizer instrumentation.
use qy_codec_alac::{AlacDecoder, AlacPackets};
use qy_testkit::{Chunking, decode};
fn leak<T: Default + Clone>(n: usize) -> &'static mut [T] {
    Box::leak(vec![T::default(); n].into_boxed_slice())
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args_os().nth(1).ok_or("missing fuzz input")?;
    let input = std::fs::read(path)?;
    let (&seed, input) = input.split_first().ok_or("empty input")?;
    let mut d = AlacDecoder::new(
        AlacPackets::new(leak(8192), leak(8192)).map_err(|e| format!("{e:?}"))?,
        leak(65536),
        65536,
    )
    .map_err(|e| format!("{e:?}"))?;
    for mode in [
        Chunking::Whole,
        Chunking::Random {
            seed: u64::from(seed) + 1,
            max: 97,
        },
    ] {
        eprintln!("before {mode:?}");
        let got = decode(&mut d, input, mode).map_err(|e| format!("{e:?}"))?;
        eprintln!(
            "after: frames={} ending={:?} container={:?} packet={:?}",
            got.frames(),
            got.ending,
            d.last_detail(),
            d.audio().last_detail()
        );
    }
    Ok(())
}
