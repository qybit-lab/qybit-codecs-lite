#![cfg(feature = "aac")]
#![allow(clippy::unwrap_used, clippy::expect_used)]
mod common;
use qy_codecs_lite::{
    AacPackets, Active, AdtsDecoder, LiteDecoder, LiteMp4Decoder, Mp4Codec, Mp4Packets,
};
use qy_core::engine::Resources;
use qy_testkit::{Chunking, Ending, SeekSupport, check, check_seek, decode};
fn packets() -> AacPackets {
    use qy_codec_aac::Buffers;
    AacPackets::new(Buffers {
        pcm: common::leak(2048),
        quant: common::leak(2048),
        spectrum: common::leak(2048),
        overlap: common::leak(2048),
        time: common::leak(2048),
        short: common::leak(256),
        fft: common::leak(4096),
        books: common::leak(1024),
        scales: common::leak(1024),
        filters: common::leak(16),
        mask: common::leak(512),
    })
    .unwrap()
}
fn make() -> LiteDecoder {
    common::make()
        .with_adts(AdtsDecoder::new(packets(), 8192).unwrap())
        .with_mp4(
            LiteMp4Decoder::new(
                Mp4Packets::new().with_aac(packets()),
                common::leak(65536),
                65536,
            )
            .unwrap(),
        )
}
fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!(
        "{}/../qy-codec-aac/tests/fixtures/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}
#[test]
fn aac_adts_m4a_routing_reset_chunking_seek_and_lossy_resource_report() {
    let mut sources = vec![];
    for stem in ["aac_1ch_44100", "aac_2ch_48000"] {
        sources.push(fixture(&format!("{stem}.aac")));
        sources.push(fixture(&format!("{stem}.m4a")));
    }
    let refs: Vec<_> = sources.iter().map(Vec::as_slice).collect();
    let got = check(make, &refs).unwrap();
    for (index, result) in got.iter().enumerate() {
        assert_eq!(result.ending, Ending::End);
        assert!(result.format.unwrap().is_lossy());
        if index % 2 == 1 {
            assert_eq!(result.words, got[index - 1].words);
        }
        let channels = if index < 2 { 1 } else { 2 };
        let reference: Vec<i32> = fixture(if channels == 1 {
            "aac_1ch_44100.s32le"
        } else {
            "aac_2ch_48000.s32le"
        })
        .chunks_exact(4)
        .map(|b| i32::from_le_bytes(b.try_into().unwrap()))
        .collect();
        assert_eq!(result.words.len(), reference.len());
        for ch in 0..channels {
            let errors: Vec<f64> = result
                .words
                .iter()
                .skip(ch)
                .step_by(channels)
                .zip(reference.iter().skip(ch).step_by(channels))
                .map(|(&a, &b)| f64::from(a - b) / 8388608.0)
                .collect();
            assert!(
                (errors.iter().map(|e| e * e).sum::<f64>() / errors.len() as f64).sqrt()
                    < 2f64.powi(-15) / 12f64.sqrt()
            );
            assert!(errors.iter().all(|e| e.abs() <= 2f64.powi(-14)));
        }
        assert_eq!(
            check_seek(make, &sources[index], &[0, 1, 1024]),
            Ok(SeekSupport::Unsupported)
        );
        let mut d = make();
        decode(&mut d, &sources[index], Chunking::Whole).unwrap();
        assert_eq!(
            d.active(),
            Some(if index % 2 == 0 {
                Active::Adts
            } else {
                Active::Mp4
            })
        );
        if index % 2 == 1 {
            assert_eq!(d.mp4().unwrap().audio().active(), Some(Mp4Codec::Aac));
        }
        assert_eq!(d.demand().unwrap().decode_unit.codec, "AAC-LC (lossy)");
    }
}
