#![allow(clippy::unwrap_used, clippy::expect_used)]
use qy_codec_alac::{AlacDecoder, AlacPackets};
use qy_core::{DecodeError, Decoder, Status};
use qy_testkit::{Chunking, Ending, SeekSupport, check, check_seek, decode};
fn make() -> AlacDecoder {
    AlacDecoder::new(
        AlacPackets::new(
            Box::leak(vec![0; 8192].into_boxed_slice()),
            Box::leak(vec![0; 8192].into_boxed_slice()),
        )
        .unwrap(),
        Box::leak(vec![0; 65536].into_boxed_slice()),
        65536,
    )
    .unwrap()
}
fn file(name: &str) -> Vec<u8> {
    std::fs::read(format!(
        "{}/tests/fixtures/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}
#[test]
fn full_m4a_contract_and_independent_reference() {
    let mut sources = vec![];
    let mut references = vec![];
    for bits in [16, 24] {
        for ch in [1, 2] {
            for rate in [44100, 192000] {
                let stem = format!("alac{bits}_{ch}ch_{rate}");
                sources.push(file(&format!("{stem}.m4a")));
                sources.push(file(&format!("{stem}_tail.m4a")));
                references.push(
                    file(&format!("{stem}.s32le"))
                        .chunks_exact(4)
                        .map(|b| i32::from_le_bytes(b.try_into().unwrap()))
                        .collect::<Vec<_>>(),
                );
            }
        }
    }
    let references: Vec<_> = references
        .into_iter()
        .flat_map(|r| [r.clone(), r])
        .collect();
    let refs: Vec<_> = sources.iter().map(Vec::as_slice).collect();
    let got = check(make, &refs).unwrap();
    for (decoded, expected) in got.iter().zip(&references) {
        assert_eq!(decoded.ending, Ending::End);
        assert_eq!(&decoded.words, expected);
    }
    for b in &sources {
        assert_eq!(
            check_seek(make, b, &[0, 1, 4095, 4096, 4606, 4607, 9000]),
            Ok(SeekSupport::Supported)
        );
    }
}
#[test]
fn errors_freeze_reset_recovers_and_metadata_capacity_is_reported() {
    let source = file("alac16_2ch_44100.m4a");
    let mut corpus = vec![vec![], b"not mp4".to_vec()];
    for n in [1, 7, 8, 12, 100, source.len() / 2, source.len() - 1] {
        corpus.push(source[..n].to_vec());
    }
    corpus.push(file("alac16_2ch_44100_tail.m4a"));
    corpus.push(source.clone());
    let refs: Vec<_> = corpus.iter().map(Vec::as_slice).collect();
    let got = check(make, &refs).unwrap();
    assert_eq!(got.last().unwrap().ending, Ending::End);
    assert_eq!(got[got.len() - 2].ending, Ending::End);
    let mut d = AlacDecoder::new(
        AlacPackets::new(
            Box::leak(vec![0; 8192].into_boxed_slice()),
            Box::leak(vec![0; 8192].into_boxed_slice()),
        )
        .unwrap(),
        Box::leak(vec![0; 32].into_boxed_slice()),
        65536,
    )
    .unwrap();
    assert_eq!(
        decode(&mut d, &source, Chunking::Bytewise).unwrap().ending,
        Ending::Error(DecodeError::CapacityExceeded)
    );
    assert!(matches!(
        d.last_detail(),
        Some(qy_codec_mp4::Detail::MetadataCapacity { .. })
    ));
    d.reset();
    assert!(d.format().is_none());
}
#[test]
fn bounded_arbitrary_and_mutated_inputs_have_chunk_independent_output() {
    let source = file("alac16_2ch_44100.m4a");
    let mut d = make();
    let mut seed = 0x123456789u64;
    for i in 0..2000 {
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        let b = if i < 1000 {
            let n = (next() % 1000) as usize;
            (0..n).map(|_| next() as u8).collect::<Vec<_>>()
        } else {
            let mut b = source.clone();
            let at = next() as usize % b.len();
            b[at] ^= next() as u8;
            b
        };
        let whole = decode(&mut d, &b, Chunking::Whole).unwrap();
        let detail = d.last_detail();
        let split = decode(
            &mut d,
            &b,
            Chunking::Random {
                seed: i + 1,
                max: 97,
            },
        )
        .unwrap();
        assert_eq!(whole, split);
        assert_eq!(detail, d.last_detail());
    }
}

#[test]
fn empty_sample_description_box_is_malformed_without_crossing_its_span() {
    let mut bytes = file("alac16_2ch_44100.m4a");
    let at = bytes.windows(4).position(|b| b == b"stsd").unwrap();
    bytes[at - 4..at].copy_from_slice(&8u32.to_be_bytes());
    let checked = check(make, &[&bytes]).unwrap();
    assert_eq!(checked[0].ending, Ending::Error(DecodeError::Malformed));
    assert!(checked[0].words.is_empty());
}

#[test]
fn mdat_zero_size_remains_open_until_eof_under_bytewise_reads() {
    let mut source = file("alac16_2ch_44100.m4a");
    let at = source.windows(4).position(|b| b == b"mdat").unwrap();
    source[at - 4..at].copy_from_slice(&[0; 4]);
    let got = check(make, &[&source]).unwrap();
    assert_eq!(got[0].ending, Ending::End);
    assert_eq!(got[0].frames(), 4607);
}

#[test]
fn pending_packet_preserves_backpressure_partial_release_and_error_stickiness() {
    let mut source = file("alac16_2ch_44100.m4a");
    let mut decoder = make();
    let first = decoder.decode(&source, true).unwrap();
    assert_eq!(first.status, Status::Frames(4096));
    let before = decoder.pcm().to_vec();
    for released in [0, 1, 2047] {
        decoder.release(released);
        let left = decoder.pcm().to_vec();
        let p = decoder.decode(&source[first.consumed..], true).unwrap();
        assert_eq!(p.consumed, 0);
        assert_eq!(p.status, Status::NeedOutput);
        assert_eq!(decoder.pcm(), left);
    }
    assert_eq!(decoder.pcm(), &before[4096..]);
    decoder.release(usize::MAX);
    assert!(decoder.pcm().is_empty());
    source.truncate(first.consumed + 1);
    let e = decoder.decode(&source[first.consumed..], true).unwrap_err();
    assert_eq!(e, DecodeError::Truncated);
    let details = (decoder.last_detail(), decoder.audio().last_detail());
    for input in [&[][..], b"ignored after error".as_slice()] {
        assert_eq!(decoder.decode(input, false), Err(e));
        assert!(decoder.pcm().is_empty());
        assert_eq!(
            details,
            (decoder.last_detail(), decoder.audio().last_detail())
        );
    }
    decoder.reset();
    let full = file("alac16_2ch_44100.m4a");
    assert_eq!(
        decode(&mut decoder, &full, Chunking::Bytewise)
            .unwrap()
            .frames(),
        4607
    );
}

#[test]
fn front_tail_identification_matches_the_jump_aware_decoder() {
    let recognizer = make();
    let mut decoder = make();
    for name in [
        "alac16_2ch_44100.m4a",
        "alac16_2ch_44100_tail.m4a",
        "alac24_1ch_192000_tail.m4a",
    ] {
        let bytes = file(name);
        assert!(matches!(
            recognizer.identify(&bytes[..12], false),
            qy_core::Identify::NeedMore {
                container: true,
                ..
            }
        ));
        qy_testkit::check_identify(
            |h, eof| recognizer.identify(h, eof),
            &mut decoder,
            |d| d.last_detail(),
            &bytes,
        )
        .unwrap();
        // Every moov truncation must agree with streaming parsing as well.
        let at = bytes.windows(4).position(|w| w == b"moov").unwrap() - 4;
        let size = u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
        for end in [at, at + 7, at + 8, at + size - 1] {
            qy_testkit::check_identify(
                |h, eof| recognizer.identify(h, eof),
                &mut decoder,
                |d| d.last_detail(),
                &bytes[..end],
            )
            .unwrap();
        }
    }
}

/// Observe actual requests while qy-testkit executes the normal Decoder protocol.
struct CountedJumps {
    decoder: AlacDecoder,
    header: usize,
    data: usize,
    emitted: bool,
}
impl Decoder for CountedJumps {
    fn reset(&mut self) {
        self.decoder.reset();
        self.header = 0;
        self.data = 0;
        self.emitted = false;
    }
    fn format(&self) -> Option<qy_core::SourceFormat> {
        self.decoder.format()
    }
    fn decode(&mut self, input: &[u8], eof: bool) -> Result<qy_core::Progress, DecodeError> {
        let progress = self.decoder.decode(input, eof)?;
        self.emitted |= matches!(progress.status, Status::Frames(_));
        Ok(progress)
    }
    fn pcm(&self) -> &[i32] {
        self.decoder.pcm()
    }
    fn release(&mut self, frames: usize) {
        self.decoder.release(frames);
    }
    fn take_jump(&mut self) -> Option<u64> {
        let target = self.decoder.take_jump()?;
        if self.emitted {
            self.data += 1;
        } else {
            self.header += 1;
        }
        Some(target)
    }
}

#[test]
fn mcu_jump_budget_covers_front_tail_and_multiple_media_boxes() {
    let reference: Vec<_> = file("alac16_2ch_44100.s32le")
        .chunks_exact(4)
        .map(|b| i32::from_le_bytes(b.try_into().unwrap()))
        .collect();
    let mut sources = vec![(file("alac16_2ch_44100.m4a"), 0)];
    let tail = file("alac16_2ch_44100_tail.m4a");
    let moov = tail.windows(4).position(|b| b == b"moov").unwrap() - 4;
    for extra_media in [0, 1, 3, 7] {
        // Empty mdat boxes follow all audio, preserving the sample offsets.
        let mut bytes = tail[..moov].to_vec();
        for _ in 0..extra_media {
            bytes.extend_from_slice(&[0, 0, 0, 8, b'm', b'd', b'a', b't']);
        }
        bytes.extend_from_slice(&tail[moov..]);
        sources.push((bytes, extra_media + 2));
    }
    let mut observed = CountedJumps {
        decoder: make(),
        header: 0,
        data: 0,
        emitted: false,
    };
    for (bytes, header_jumps) in sources {
        for chunking in [
            Chunking::Whole,
            Chunking::Bytewise,
            Chunking::Random { seed: 83, max: 97 },
        ] {
            let got = decode(&mut observed, &bytes, chunking).unwrap();
            assert_eq!(got.ending, Ending::End);
            assert_eq!(got.words, reference);
            assert_eq!(observed.header, header_jumps);
            assert_eq!(observed.data, 0);
        }
        let recognizer = make();
        qy_testkit::check_identify(
            |head, eof| recognizer.identify(head, eof),
            &mut make(),
            |d| d.last_detail(),
            &bytes,
        )
        .unwrap();
    }
}

#[test]
fn unknown_open_ended_box_identifies_as_the_streaming_truncation() {
    let bytes = include_bytes!("../../../tests/fixtures/regressions/mp4-open-ended-unknown.m4a");
    let recognizer = make();
    qy_testkit::check_identify(
        |h, eof| recognizer.identify(h, eof),
        &mut make(),
        |d| d.last_detail(),
        bytes,
    )
    .unwrap();
}

#[test]
fn a_foreign_first_box_is_never_decoded_as_audio() {
    let bytes = include_bytes!("../../../tests/fixtures/regressions/mp4-foreign-first-box.m4a");
    let recognizer = make();
    qy_testkit::check_identify(
        |h, eof| recognizer.identify(h, eof),
        &mut make(),
        |d| d.last_detail(),
        bytes,
    )
    .unwrap();
}

#[test]
fn malformed_box_before_first_packet_is_not_supported_by_identify() {
    let bytes = include_bytes!("../../../tests/fixtures/regressions/mp4-bad-box-before-packet.m4a");
    let recognizer = make();
    qy_testkit::check_identify(
        |h, eof| recognizer.identify(h, eof),
        &mut make(),
        |d| d.last_detail(),
        bytes,
    )
    .unwrap();
}

#[test]
fn incomplete_gap_reports_truncation_before_a_later_invalid_packet_range() {
    let bytes = include_bytes!(
        "../../../tests/fixtures/regressions/mp4-truncated-gap-before-invalid-packet.m4a"
    );
    let recognizer = make();
    qy_testkit::check_identify(
        |h, eof| recognizer.identify(h, eof),
        &mut make(),
        |d| d.last_detail(),
        bytes,
    )
    .unwrap();
}
