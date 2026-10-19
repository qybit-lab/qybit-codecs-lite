#![cfg(feature = "base")]
// Real Core exercises the composed Lite decoder with the same independent fixtures.
#![allow(clippy::unwrap_used, clippy::expect_used)]
mod common;
#[path = "../../../tests/support/aifc.rs"]
mod support;

use qy_core::{Action, Core, CoreError, Event, Generation, INPUT_WINDOW_BYTES};
use support::*;

fn play(read_limit: usize, target: u64, seek_fails: bool) {
    let tracks: Vec<_> = [b"sowt", b"twos", b"fl32", b"fl64"]
        .iter()
        .map(|tag| fixture(tag, 2))
        .collect();
    let mut core = Core::new(
        Box::leak(vec![0; INPUT_WINDOW_BYTES].into_boxed_slice()),
        common::make(),
    )
    .unwrap();
    core.play_at(0, tracks.len() as u32, target);
    let mut current = 0;
    let mut offset = 0;
    let mut read_calls = 0;
    let mut seen_seek = false;
    let mut actual: Vec<Vec<i32>> = vec![vec![]; tracks.len()];
    for _ in 0..100_000 {
        let Some(action) = core.poll() else {
            continue;
        };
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
                read_calls += 1;
                let source = &tracks[current].0;
                let n = if read_calls % 11 == 0 {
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
                assert_eq!(format.channels(), 2);
                assert_eq!(format.sample_rate(), 44100);
                core.handle(Event::Configured { generation }).unwrap();
            }
            Action::Output { generation, frames } => {
                let pcm = core.pcm().unwrap();
                let take = frames.div_ceil(2);
                let width = pcm.format().words_per_frame();
                actual[current].extend_from_slice(&pcm.samples()[..take * width]);
                core.handle(Event::Output {
                    generation,
                    frames: take,
                })
                .unwrap();
            }
            Action::Seek {
                generation,
                request,
                offset: at,
            } => {
                seen_seek = true;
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
                for (i, (_, expected)) in tracks.iter().enumerate() {
                    let words = if i == 3 { 4 } else { 2 };
                    let skip = if i == 0 { target as usize * words } else { 0 };
                    assert_eq!(actual[i], expected[skip..]);
                }
                assert_eq!(seen_seek, target != 0);
                return;
            }
            Action::Failed { fault, .. } => panic!("Core failed: {fault:?}"),
        }
    }
    panic!("Core did not finish")
}

#[test]
fn public_decoder_works_in_real_core_with_short_reads_partial_output_and_mixed_formats() {
    for read_limit in [1, 17, INPUT_WINDOW_BYTES] {
        play(read_limit, 0, false);
    }
}

#[test]
fn core_seek_and_io_seek_failure_both_produce_the_same_target_samples() {
    play(17, 9, false);
    play(17, 9, true);
}

#[test]
fn stopped_core_rejects_late_io_without_decoder_changes() {
    let mut core = Core::new(
        Box::leak(vec![0; INPUT_WINDOW_BYTES].into_boxed_slice()),
        common::make(),
    )
    .unwrap();
    core.play(0, 1);
    let Some(Action::Open { generation, .. }) = core.poll() else {
        panic!("expected Open");
    };
    core.handle(Event::Opened { generation }).unwrap();
    let Some(Action::Read {
        generation,
        request,
        ..
    }) = core.poll()
    else {
        panic!("expected Read");
    };
    core.stop();
    assert!(core.read_target(generation, request).is_none());
    assert_eq!(
        core.handle(Event::ReadDone {
            generation,
            request,
            len: 0
        }),
        Err(CoreError::Stale)
    );
    assert_eq!(
        core.handle(Event::Opened {
            generation: Generation(0)
        }),
        Err(CoreError::Stale)
    );
}
