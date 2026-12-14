#![cfg(feature = "mp3")]
#![allow(clippy::unwrap_used, clippy::expect_used)]
mod common;
use qy_codecs_lite::{Active, LiteDecoder, Mp3Buffers, Mp3Decoder, Mp3Frames};
use qy_core::Decoder;
use qy_testkit::{Chunking, Ending, check, decode};
fn mp3() -> Mp3Decoder {
    Mp3Decoder::new(
        Mp3Frames::new(Mp3Buffers {
            pcm: common::leak(2304),
            quant: common::leak(1152),
            spectrum: common::leak(1152),
            overlap: common::leak(1152),
            hybrid: common::leak(1152),
            work: common::leak(576),
            polyphase: common::leak(2048),
            reservoir: common::leak(2048),
            scalefactors: common::leak(128),
            intensity_limits: common::leak(64),
        })
        .unwrap(),
        2048,
    )
    .unwrap()
}
fn make() -> LiteDecoder {
    common::make().with_mp3(mp3())
}
fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!(
        "{}/../qy-codec-mp3/tests/fixtures/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}
#[test]
fn all_versions_id3_raw_gapless_and_diagnostics_route_without_fallback() {
    let names = [
        "mp3_2ch_44100.mp3",
        "mp3_2ch_44100_gapless.mp3",
        "mp3_1ch_22050.mp3",
        "mp3_1ch_22050_gapless.mp3",
        "mp3_2ch_8000.mp3",
        "mp3_2ch_8000_gapless.mp3",
    ];
    let sources: Vec<_> = names.iter().map(|n| fixture(n)).collect();
    let views: Vec<_> = sources.iter().map(Vec::as_slice).collect();
    let actual = check(make, &views).unwrap();
    for (source, result) in sources.iter().zip(&actual) {
        let mut direct = mp3();
        let expected = decode(&mut direct, source, Chunking::Whole).unwrap();
        assert_eq!(result, &expected);
        assert_eq!(result.ending, Ending::End);
        assert!(result.format.unwrap().is_lossy());
        let mut d = make();
        decode(&mut d, source, Chunking::Whole).unwrap();
        assert_eq!(d.active(), Some(Active::Mp3));
        assert_eq!(d.skipped_tag_bytes(), direct.skipped_tag_bytes());
        assert_eq!(d.mp3().unwrap().gapless(), direct.gapless());
    }
    let source = &sources[1];
    let mut d = make();
    let mut bad = source.clone();
    let prefix = qy_codec_mp3::tags::id3_length(source).unwrap() as usize;
    bad[prefix + 2] = 0xfc;
    assert_eq!(
        decode(&mut d, &bad, Chunking::Whole).unwrap().ending,
        Ending::Error(qy_core::DecodeError::Malformed)
    );
    assert_eq!(d.active(), Some(Active::Mp3));
    assert!(d.builtin().is_none());
}
#[test]
fn large_id3_forwarding_preserves_builtin_offsets_and_terminal_diagnostics() {
    let wav = common::fixture("qy-codec-wav", "pcm16_stereo_44k.wav");
    let size = 150007u32;
    let mut tagged = vec![b'I', b'D', b'3', 4, 0, 0, 0, 0, 0, 0];
    for i in 0..4 {
        tagged[6 + i] = ((size >> (7 * (3 - i))) & 127) as u8;
    }
    tagged.extend(vec![0; size as usize]);
    let prefix = tagged.len();
    for source in [wav, fixture("mp3_2ch_44100.mp3")] {
        let mut wrapped = tagged.clone();
        wrapped.extend(&source);
        let expected = decode(&mut make(), &source, Chunking::Whole).unwrap();
        let checked = check(make, &[&wrapped]).unwrap();
        assert_eq!(checked[0], expected);
        let mut d = make();
        decode(&mut d, &wrapped, Chunking::Whole).unwrap();
        assert_eq!(d.skipped_tag_bytes(), prefix as u64);
        // Both seek exactly; MP3 positions include the 150 KB ID3 prefix.
        let targets: &[u64] = if d.active() == Some(Active::Builtin) {
            &[0, 1]
        } else {
            assert_eq!(d.active(), Some(Active::Mp3));
            &[0, 1, 1152, 3000, 5000]
        };
        assert_eq!(
            qy_testkit::check_seek(make, &wrapped, targets),
            Ok(qy_testkit::SeekSupport::Supported)
        );
    }
    let bytes = b"ID3\x22\x22\0\0\0\0\x04*IF\x01ID3\0\x01\0r$\0X";
    for mode in [
        Chunking::Whole,
        Chunking::Bytewise,
        Chunking::Random { seed: 44, max: 43 },
    ] {
        let mut d = make();
        assert_eq!(
            decode(&mut d, bytes, mode).unwrap().ending,
            Ending::Error(qy_core::DecodeError::Truncated)
        );
        assert_eq!(d.active(), Some(Active::Builtin));
        let count = d.skipped_tag_bytes();
        assert_eq!(count, bytes.len() as u64);
        for _ in 0..3 {
            assert_eq!(d.decode(bytes, true), Err(qy_core::DecodeError::Truncated));
            assert_eq!(d.skipped_tag_bytes(), count);
        }
        d.reset();
        assert_eq!(d.active(), None);
        assert_eq!(d.skipped_tag_bytes(), 0);
    }
}
#[test]
fn real_core_seek_keeps_reservoir_overlap_and_gapless_state() {
    use qy_core::{Action, Core, Event};
    for name in [
        "mp3_2ch_44100_gapless.mp3",
        "mp3_1ch_22050.mp3",
        "mp3_2ch_8000_gapless.mp3",
    ] {
        let bytes = fixture(name);
        let reference = decode(&mut mp3(), &bytes, Chunking::Whole).unwrap();
        let mut direct = mp3();
        decode(&mut direct, &bytes, Chunking::Whole).unwrap();
        let channels = usize::from(direct.format().unwrap().channels());
        // A seekable source is positioned directly; an unseekable one makes the
        // core reopen it and decode sequentially. Both must be exact.
        for (target, seekable) in [1usize, 1152, 4096]
            .into_iter()
            .flat_map(|t| [(t, true), (t, false)])
        {
            let d = make();
            let window = d.required_window();
            let mut core = Core::with_window(common::leak(window), window, d).unwrap();
            core.play_at(0, 1, target as u64);
            let mut at = 0;
            let mut opens = 0;
            let mut words = vec![];
            let mut finished = false;
            let mut sequential = false;
            let mut seeks = 0;
            for _ in 0..10000 {
                let action = core.poll();
                sequential |= core.take_sequential_seek();
                let Some(action) = action else { continue };
                match action {
                    Action::Open { generation, .. } => {
                        opens += 1;
                        at = 0;
                        core.handle(Event::Opened { generation }).unwrap();
                    }
                    Action::Read {
                        generation,
                        request,
                        max,
                    } => {
                        let n = max.min(37).min(bytes.len() - at);
                        if n == 0 {
                            core.handle(Event::ReadEof {
                                generation,
                                request,
                            })
                            .unwrap();
                        } else {
                            core.read_target(generation, request).unwrap()[..n]
                                .copy_from_slice(&bytes[at..at + n]);
                            at += n;
                            core.handle(Event::ReadDone {
                                generation,
                                request,
                                len: n,
                            })
                            .unwrap();
                        }
                    }
                    Action::Configure { generation, .. } => {
                        core.handle(Event::Configured { generation }).unwrap()
                    }
                    Action::Output { generation, frames } => {
                        let n = frames.min(17);
                        words.extend_from_slice(&core.pcm().unwrap().samples()[..n * channels]);
                        core.handle(Event::Output {
                            generation,
                            frames: n,
                        })
                        .unwrap();
                    }
                    Action::Seek {
                        generation,
                        request,
                        offset,
                    } => {
                        seeks += 1;
                        if seekable {
                            at = offset as usize;
                            core.handle(Event::SeekDone {
                                generation,
                                request,
                            })
                            .unwrap();
                        } else {
                            core.handle(Event::SeekFailed {
                                generation,
                                request,
                            })
                            .unwrap();
                        }
                    }
                    Action::Close { .. } => {}
                    Action::Finished { .. } => {
                        finished = true;
                        break;
                    }
                    other => panic!("unexpected core action {other:?}"),
                }
            }
            assert!(finished);
            assert!(seeks >= 1);
            assert_eq!(
                (opens, sequential),
                if seekable { (1, false) } else { (2, true) }
            );
            assert_eq!(words, reference.words[target * channels..]);
        }
    }
}
