#![cfg(feature = "alac")]
#![allow(clippy::unwrap_used, clippy::expect_used)]
mod common;
use qy_codecs_lite::{Active, AlacPackets, LiteMp4Decoder, Mp4Packets};
use qy_core::{Action, Core, Event};
use qy_testkit::{Chunking, Ending, SeekSupport, check, check_seek, decode};
fn make() -> qy_codecs_lite::LiteDecoder {
    common::make().with_mp4(
        LiteMp4Decoder::new(
            Mp4Packets::new()
                .with_alac(AlacPackets::new(common::leak(8192), common::leak(8192)).unwrap()),
            common::leak(65536),
            65536,
        )
        .unwrap(),
    )
}
fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!(
        "{}/../qy-codec-alac/tests/fixtures/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}
#[test]
fn alac_is_dispatched_and_reused_through_the_lite_assembly() {
    let mut bytes = vec![];
    let mut reference = vec![];
    for bits in [16, 24] {
        for channels in [1, 2] {
            for rate in [44100, 192000] {
                let stem = format!("alac{bits}_{channels}ch_{rate}");
                bytes.push(fixture(&format!("{stem}.m4a")));
                reference.push(
                    fixture(&format!("{stem}.s32le"))
                        .chunks_exact(4)
                        .map(|b| i32::from_le_bytes(b.try_into().unwrap()))
                        .collect::<Vec<_>>(),
                );
            }
        }
    }
    let sources: Vec<_> = bytes.iter().map(Vec::as_slice).collect();
    let got = check(make, &sources).unwrap();
    for (g, e) in got.iter().zip(reference) {
        assert_eq!(g.ending, Ending::End);
        assert!(!g.format.unwrap().is_lossy());
        assert_eq!(g.words, e);
    }
    assert_eq!(
        check_seek(make, &bytes[0], &[0, 1, 4096, 4606, 4607]),
        Ok(SeekSupport::Supported)
    );
    let mut d = make();
    decode(&mut d, &bytes[0], Chunking::Whole).unwrap();
    assert_eq!(d.active(), Some(Active::Mp4));
}

fn core_play(read_limit: usize, target: u64, seek_fails: bool) {
    let stems = ["alac16_2ch_44100", "alac24_1ch_192000"];
    let tracks: Vec<_> = stems.iter().map(|s| fixture(&format!("{s}.m4a"))).collect();
    let expected: Vec<Vec<i32>> = stems
        .iter()
        .map(|s| {
            fixture(&format!("{s}.s32le"))
                .chunks_exact(4)
                .map(|b| i32::from_le_bytes(b.try_into().unwrap()))
                .collect()
        })
        .collect();
    let d = make();
    let window = d.required_window();
    let mut core = Core::with_window(common::leak(window), window, d).unwrap();
    core.play_at(0, tracks.len() as u32, target);
    let mut current = 0;
    let mut offset = 0;
    let mut reads = 0;
    let mut seeks = 0;
    let mut output = vec![vec![]; tracks.len()];
    for _ in 0..500_000 {
        let Some(action) = core.poll() else { continue };
        match action {
            Action::Open { generation, track } => {
                current = track as usize;
                offset = 0;
                core.handle(Event::Opened { generation }).unwrap();
            }
            Action::Read {
                generation,
                request,
                max,
            } => {
                reads += 1;
                let source = &tracks[current];
                let n = if reads % 11 == 0 {
                    0
                } else {
                    (source.len() - offset).min(max).min(read_limit)
                };
                core.read_target(generation, request).unwrap()[..n]
                    .copy_from_slice(&source[offset..offset + n]);
                let event = if offset == source.len() {
                    Event::ReadEof {
                        generation,
                        request,
                    }
                } else {
                    Event::ReadDone {
                        generation,
                        request,
                        len: n,
                    }
                };
                offset += n;
                core.handle(event).unwrap();
            }
            Action::Configure { generation, format } => {
                let (rate, channels, bits) = if current == 0 {
                    (44100, 2, 16)
                } else {
                    (192000, 1, 24)
                };
                assert_eq!(
                    (format.sample_rate(), format.channels(), format.bits()),
                    (rate, channels, bits)
                );
                core.handle(Event::Configured { generation }).unwrap();
            }
            Action::Output { generation, frames } => {
                let pcm = core.pcm().unwrap();
                let n = frames.div_ceil(2);
                output[current]
                    .extend_from_slice(&pcm.samples()[..n * pcm.format().words_per_frame()]);
                core.handle(Event::Output {
                    generation,
                    frames: n,
                })
                .unwrap();
            }
            Action::Seek {
                generation,
                request,
                offset: at,
            } => {
                seeks += 1;
                let event = if seek_fails {
                    Event::SeekFailed {
                        generation,
                        request,
                    }
                } else {
                    offset = at as usize;
                    Event::SeekDone {
                        generation,
                        request,
                    }
                };
                core.handle(event).unwrap();
            }
            Action::Close { .. } => {}
            Action::Finished { .. } => {
                assert_eq!(output[0], expected[0][target as usize * 2..]);
                assert_eq!(output[1], expected[1]);
                assert_eq!(seeks != 0, target != 0);
                return;
            }
            Action::Failed { fault, .. } => panic!("ALAC Core failed: {fault:?}"),
        }
    }
    panic!("ALAC Core did not finish")
}

#[test]
fn real_core_short_reads_partial_release_format_change_and_seek_failure_fallback() {
    for read_limit in [1, 17, 65536] {
        core_play(read_limit, 0, false);
    }
    for target in [1, 4096, 4606] {
        core_play(17, target, false);
        core_play(17, target, true);
    }
}
