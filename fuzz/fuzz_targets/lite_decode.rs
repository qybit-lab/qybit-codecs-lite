#![no_main]
use libfuzzer_sys::fuzz_target;
use qy_codecs_lite::{AdtsDecoder, AlacPackets, LiteMp4Decoder, Mp4Packets};
use qy_codecs_lite::{AutoDecoder, LiteDecoder};
use qy_testkit::{Chunking, decode};
use qy_core::engine::Resources;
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
fn mp3() -> qy_codec_mp3::Mp3Decoder {
    use qy_codec_mp3::{Buffers, FrameDecoder, Mp3Decoder};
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
fuzz_target!(|input: &[u8]| {
    let Some((&seed, data)) = input.split_first() else {
        return;
    };
    static DECODER: OnceLock<Mutex<LiteDecoder>> = OnceLock::new();
    let lock = DECODER.get_or_init(|| {
        let cap = qy_codec_flac::Capacity::MCU;
        let base = AutoDecoder::new(leak(qy_core::PCM_WORK_SAMPLES), cap, leak(cap.workspace_len()), leak(cap.pcm_len())).unwrap();
        let mp4 = LiteMp4Decoder::new(
            Mp4Packets::new()
                .with_aac(aac())
                .with_alac(AlacPackets::new(leak(8192), leak(8192)).unwrap()),
            leak(65536),
            65536,
        )
        .unwrap();
        Mutex::new(
            LiteDecoder::new(base)
                .with_mp4(mp4)
                .with_adts(AdtsDecoder::new(aac(), 8192).unwrap())
                .with_mp3(mp3()),
        )
    });
    let mut d = lock.lock().unwrap();
    let whole = decode(&mut *d, data, Chunking::Whole).unwrap();
    let repairs: Vec<_> = (0..d.repair_count()).map(|i| d.repair(i)).collect();
    let detail = (
        d.active(),
        d.routing_detail(),
        d.builtin().and_then(AutoDecoder::wav_detail),
        d.builtin().and_then(AutoDecoder::aiff_detail),
        d.skipped_tag_bytes(),
        d.mp3().map(|d| (d.last_detail(), d.gapless())),
        d.mp4().map(|d| (d.last_detail(), d.audio().active())),
        d.adts().map(|d| (d.last_detail(), d.audio().last_detail())),
    );
    let split = decode(
        &mut *d,
        data,
        Chunking::Random {
            seed: u64::from(seed) + 1,
            max: 43,
        },
    )
    .unwrap();
    assert_eq!(whole, split);
    assert_eq!(repairs, (0..d.repair_count()).map(|i| d.repair(i)).collect::<Vec<_>>());
    assert_eq!(
        detail,
        (
            d.active(),
            d.routing_detail(),
                d.builtin().and_then(AutoDecoder::wav_detail),
            d.builtin().and_then(AutoDecoder::aiff_detail),
            d.skipped_tag_bytes(),
            d.mp3().map(|d| (d.last_detail(), d.gapless())),
            d.mp4().map(|d| (d.last_detail(), d.audio().active())),
            d.adts().map(|d| (d.last_detail(), d.audio().last_detail())),
        )
    );
});
