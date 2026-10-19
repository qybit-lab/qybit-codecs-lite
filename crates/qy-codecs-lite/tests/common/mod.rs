#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]
use qy_codecs_lite::{AutoDecoder, LiteDecoder};
pub fn leak<T: Default + Clone>(n: usize) -> &'static mut [T] {
    Box::leak(vec![T::default(); n].into_boxed_slice())
}
pub fn make() -> LiteDecoder {
    let cap = qy_codec_flac::Capacity::DESKTOP_MULTICHANNEL;
    let base = AutoDecoder::new(
        leak(qy_core::PCM_WORK_SAMPLES),
        cap,
        leak(cap.workspace_len()),
        leak(cap.pcm_len()),
    )
    .unwrap();
    LiteDecoder::new(base)
}
pub fn fixture(dir: &str, name: &str) -> Vec<u8> {
    std::fs::read(format!(
        "{}/../../tests/fixtures/base/{dir}/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}
#[cfg(feature = "mp3")]
pub fn mp3() -> qy_codecs_lite::Mp3Decoder {
    use qy_codecs_lite::{Mp3Buffers, Mp3Decoder, Mp3Frames};
    Mp3Decoder::new(
        Mp3Frames::new(Mp3Buffers {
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
