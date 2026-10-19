#![cfg(feature = "aac")]
#![allow(clippy::unwrap_used, clippy::expect_used)]
#[path = "../../qy-codecs-lite/tests/common/mod.rs"]
mod common;
use qy_codec_aac::{AacPackets, AdtsDecoder, Buffers};
use qy_codecs_lite::{AlacPackets, LiteMp4Decoder, Mp4Packets};
use qy_codecs_lite_desktop::DesktopDecoder;
use qy_ext_demo::{MemorySource, Recorder};
use qy_player::{HostResources, PlayControl, play_with};
use qy_testkit::{Chunking, Ending, decode};
fn packets() -> AacPackets {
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
fn fixture(codec: &str, name: &str) -> Vec<u8> {
    std::fs::read(format!(
        "{}/../qy-codec-{codec}/tests/fixtures/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}
#[test]
fn real_x1_desktop_adts_front_tail_alac_format_change_and_lossy_report() {
    let m4a = LiteMp4Decoder::new(
        Mp4Packets::new()
            .with_aac(packets())
            .with_alac(AlacPackets::new(common::leak(8192), common::leak(8192)).unwrap()),
        common::leak(65536),
        65536,
    )
    .unwrap();
    let d = DesktopDecoder(
        common::make()
            .with_mp4(m4a)
            .with_adts(AdtsDecoder::new(packets(), 8192).unwrap()),
    );
    #[cfg(feature = "mp3")]
    let d = DesktopDecoder(d.0.with_mp3(common::mp3()));
    let mut resources =
        HostResources::with_decoder(d, 65536, qy_codec_auto::profile::DESKTOP).unwrap();
    let mut tracks = vec![];
    let mut expected = vec![];
    for stem in ["aac_1ch_44100", "aac_2ch_48000"] {
        let source = fixture("aac", &format!("{stem}.aac"));
        let mut direct = AdtsDecoder::new(packets(), 8192).unwrap();
        let result = decode(&mut direct, &source, Chunking::Whole).unwrap();
        assert_eq!(result.ending, Ending::End);
        // Independent pack boundary: interleaved 24-bit words -> low three LE bytes.
        let bytes: Vec<u8> = result
            .words
            .iter()
            .flat_map(|w| w.to_le_bytes()[..3].to_vec())
            .collect();
        expected.push([bytes.clone(), bytes.clone(), bytes].concat());
        for suffix in [".aac", ".m4a", "_tail.m4a"] {
            tracks.push((
                format!("{stem}{suffix}"),
                fixture("aac", &format!("{stem}{suffix}")),
            ));
        }
    }
    tracks.push(("alac".into(), fixture("alac", "alac16_2ch_44100.m4a")));
    expected.push(
        fixture("alac", "alac16_2ch_44100.s32le")
            .chunks_exact(4)
            .flat_map(|b| {
                (i32::from_le_bytes(b.try_into().unwrap()) << 8).to_le_bytes()[..3].to_vec()
            })
            .collect(),
    );
    #[cfg(feature = "mp3")]
    for (i, name) in [
        "mp3_2ch_44100_gapless.mp3",
        "mp3_1ch_22050_gapless.mp3",
        "mp3_2ch_8000_gapless.mp3",
    ]
    .into_iter()
    .enumerate()
    {
        let bytes = fixture("mp3", name);
        let result = decode(&mut common::mp3(), &bytes, Chunking::Whole).unwrap();
        assert_eq!(result.ending, Ending::End);
        let packed: Vec<u8> = result
            .words
            .iter()
            .flat_map(|w| w.to_le_bytes()[..3].to_vec())
            .collect();
        // ALAC and the first MP3 share 44.1kHz/stereo/24-bit output; X1 reuses the stream.
        if i == 0 {
            expected.last_mut().unwrap().extend(packed);
        } else {
            expected.push(packed);
        }
        tracks.push((name.into(), bytes));
    }
    let mut source = MemorySource {
        tracks,
        seekable: true,
    };
    let mut backend = Recorder::new(&[(24, 24)]);
    let report = play_with(
        &mut backend,
        &mut resources,
        &mut source,
        PlayControl {
            on_line: &mut |_| {},
            stop: None,
            commands: None,
            first: 0,
            on_status: None,
        },
    );
    assert!(
        report.finished && report.software_path_intact(),
        "{}",
        report.summary()
    );
    assert!(
        report.summary().contains("AAC-LC (lossy)"),
        "{}",
        report.summary()
    );
    let outputs = backend.outputs();
    let expected_lossy: &[u32] = if cfg!(feature = "mp3") {
        &[0, 1, 2, 3, 4, 5, 7, 8, 9]
    } else {
        &[0, 1, 2, 3, 4, 5]
    };
    assert_eq!(report.lossy_tracks, expected_lossy);
    #[cfg(feature = "mp3")]
    assert!(
        report.summary().contains("MP3 (lossy)"),
        "{}",
        report.summary()
    );
    assert_eq!(outputs.len(), expected.len());
    for (output, expected) in outputs.iter().zip(expected) {
        assert_eq!(output.bytes, expected);
        assert_eq!(output.report.as_ref().unwrap().underrun_events, 0);
    }
}
