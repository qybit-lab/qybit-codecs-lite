//! X1 public desktop assembly; only the source and timed output device are fake.
#![allow(clippy::unwrap_used, clippy::expect_used)]
#[path = "../../qy-codecs-lite/tests/common/mod.rs"]
mod common;
#[path = "../../../tests/support/aifc.rs"]
mod support;
use qy_codecs_lite_desktop::DesktopDecoder;
use qy_ext_demo::{MemorySource, Recorder};
use qy_player::{Diagnostics, HostResources, PlayControl, play_with};

fn aifc(tag: &[u8; 4]) -> (Vec<u8>, Vec<u8>) {
    let samples: Vec<i16> = (0..17_640).map(|i| (i as i16).wrapping_mul(101)).collect();
    let payload: Vec<u8> = samples
        .iter()
        .flat_map(|s| {
            if tag == b"sowt" {
                s.to_le_bytes()
            } else {
                s.to_be_bytes()
            }
        })
        .collect();
    let expected = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
    (
        support::form(&[
            support::fver(),
            support::comm(tag, 16, 2, 8_820, b""),
            support::sound(&payload, 0, 0),
        ]),
        expected,
    )
}
fn data(wav: &[u8]) -> Vec<u8> {
    let mut i = 12;
    while i + 8 <= wav.len() {
        let n = u32::from_le_bytes(wav[i + 4..i + 8].try_into().unwrap()) as usize;
        if &wav[i..i + 4] == b"data" {
            return wav[i + 8..i + 8 + n].to_vec();
        }
        i += 8 + n + (n & 1);
    }
    panic!("fixture has no data")
}
fn run(
    tracks: Vec<(String, Vec<u8>)>,
) -> (
    qy_player::PlaybackReport<qy_ext_demo::Attempt>,
    Vec<qy_ext_demo::Output>,
    String,
) {
    let decoder = DesktopDecoder(common::make());
    let window = decoder.required_window();
    let mut res =
        HostResources::with_decoder(decoder, window, qy_codec_auto::profile::DESKTOP).unwrap();
    let mut backend = Recorder::new(&[(16, 16)]);
    let mut source = MemorySource {
        tracks,
        seekable: true,
    };
    let mut lines = Vec::new();
    let report = play_with(
        &mut backend,
        &mut res,
        &mut source,
        PlayControl {
            on_line: &mut |l| lines.push(l.to_string()),
            stop: None,
            commands: None,
            first: 0,
            on_status: None,
        },
    );
    assert!(res.consumer.is_some());
    (report, backend.outputs(), lines.join("\n"))
}
#[test]
fn mixed_aifc_none_wav_flac_play_through_public_host() {
    let (sowt, e1) = aifc(b"sowt");
    let (none, e2) = aifc(b"NONE");
    let (twos, e3) = aifc(b"twos");
    let wav = common::fixture("qy-codec-wav", "pcm16_stereo_44k.wav");
    let flac = common::fixture("qy-codec-flac", "cli_16_stereo_44k_default.flac");
    let raw = common::fixture("qy-codec-flac", "cli_16_stereo_44k_default.s32le");
    let ef: Vec<u8> = raw
        .chunks_exact(4)
        .flat_map(|b| (i32::from_le_bytes(b.try_into().unwrap()) as i16).to_le_bytes())
        .collect();
    let expected = [e1, e2, e3, data(&wav), ef].concat();
    let tracks = [sowt, none, twos, wav, flac]
        .into_iter()
        .enumerate()
        .map(|(i, b)| (format!("{i}.audio"), b))
        .collect();
    let (r, out, _) = run(tracks);
    assert!(r.finished && r.software_path_intact(), "{}", r.summary());
    assert_eq!(out.len(), 1, "same format should reuse device stream");
    assert_eq!(out[0].bytes, expected);
    assert_eq!(out[0].report.as_ref().unwrap().underrun_events, 0);
}
#[test]
fn upstream_diagnostics_and_streamed_headers_reach_desktop_report() {
    let bad = support::form(&[support::fver(), support::comm(b"fl32", 24, 1, 0, b"")]);
    let (r, _, lines) = run(vec![("bad.aifc".into(), bad)]);
    assert!(!r.software_path_intact());
    assert!(
        lines.contains("compressionType 'fl32'") && lines.contains("sampleSize 却为 24"),
        "{lines}"
    );
    let (good, expected) = aifc(b"sowt");
    let (r, out, _) = run(vec![("large-header.aifc".into(), good)]);
    assert!(r.software_path_intact());
    assert_eq!(out[0].bytes, expected);
    let mut d = DesktopDecoder(common::make());
    // Default/empty diagnostics must not invent a failure.
    let mut details = Vec::new();
    d.failure_details(&mut details);
    assert!(details.is_empty());
    assert_eq!(d.skipped_tag_bytes(), 0);
    qy_core::Decoder::reset(&mut d);
}
