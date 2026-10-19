#![allow(clippy::unwrap_used, clippy::expect_used)]
#[path = "../../qy-codecs-lite/tests/common/mod.rs"]
mod common;
use qy_codecs_lite::{AlacPackets, LiteMp4Decoder, Mp4Packets};
use qy_codecs_lite_desktop::DesktopDecoder;
use qy_ext_demo::{MemorySource, Recorder};
use qy_player::{HostResources, PlayControl, play_with};
fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!(
        "{}/../qy-codec-alac/tests/fixtures/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}
#[test]
fn tail_and_front_m4a_play_in_the_real_x1_desktop_pipeline() {
    let packet = AlacPackets::new(common::leak(8192), common::leak(8192)).unwrap();
    let m4a = LiteMp4Decoder::new(
        Mp4Packets::new().with_alac(packet),
        common::leak(65536),
        65536,
    )
    .unwrap();
    let decoder = DesktopDecoder(common::make().with_mp4(m4a));
    let window = decoder.required_window();
    let mut resources =
        HostResources::with_decoder(decoder, window, qy_codec_auto::profile::DESKTOP).unwrap();
    let samples = fixture("alac16_2ch_44100.s32le");
    let reference: Vec<u8> = samples
        .chunks_exact(4)
        .flat_map(|b| (i32::from_le_bytes(b.try_into().unwrap()) as i16).to_le_bytes())
        .collect();
    let memory = MemorySource {
        tracks: vec![
            ("front".into(), fixture("alac16_2ch_44100.m4a")),
            ("tail".into(), fixture("alac16_2ch_44100_tail.m4a")),
        ],
        seekable: true,
    };
    let mut source = memory;
    let mut backend = Recorder::new(&[(16, 16)]);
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
    let out = backend.outputs();
    assert_eq!(out.len(), 1);
    assert!(out[0].bytes == [reference.clone(), reference].concat());
    assert_eq!(out[0].report.as_ref().unwrap().underrun_events, 0);
}
