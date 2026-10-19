#![no_main]
use libfuzzer_sys::fuzz_target;
use qy_codecs_lite::{AlacPackets, LiteMp4Decoder, Mp4Packets};
use std::sync::{Mutex, OnceLock};
fn leak<T: Default + Clone>(n: usize) -> &'static mut [T] {
    Box::leak(vec![T::default(); n].into_boxed_slice())
}
fn aac() -> qy_codec_aac::AacPackets {
    qy_codec_aac::AacPackets::new(qy_codec_aac::Buffers {
        pcm: leak(2048),
        quant: leak(2048),
        spectrum: leak(2048),
        overlap: leak(2048),
        time: leak(2048),
        short: leak(256),
        fft: leak(4096),
        books: leak(1024),
        scales: leak(1024),
        filters: leak(16),
        mask: leak(512),
    })
    .unwrap()
}

fn make() -> LiteMp4Decoder {
    LiteMp4Decoder::new(Mp4Packets::new()
        .with_alac(AlacPackets::new(leak(8192), leak(8192)).unwrap())
        .with_aac(aac()), leak(65536), 65536).unwrap()
}
fuzz_target!(|input: &[u8]| {
    let Some((_, bytes)) = input.split_first() else { return; };
    static DECODERS: OnceLock<Mutex<(LiteMp4Decoder, LiteMp4Decoder)>> = OnceLock::new();
    let mut pair = DECODERS.get_or_init(|| Mutex::new((make(), make()))).lock().unwrap();
    let (recognizer, decoder) = &mut *pair;
    let identification = recognizer.identify(bytes, true);
    let checked = qy_testkit::check_identify(|h, eof| recognizer.identify(h, eof), decoder, |d| d.last_detail(), bytes);
    assert!(checked.is_ok(), "{checked:?}; identify={identification:?}; detail={:?}", decoder.last_detail());
});
