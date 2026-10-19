#![cfg(feature = "base")]
#![allow(clippy::unwrap_used, clippy::expect_used)]
mod common;
#[path = "../../../tests/support/aifc.rs"]
mod support;
use qy_codecs_lite::Active;
use qy_core::{DecodeError, Decoder};
use qy_testkit::{Chunking, Ending, SeekSupport, check, check_seek, decode};

#[test]
fn current_basic_variants_match_upstream_independent_golden_words() {
    for (codec, stem, extension) in [
        ("qy-codec-wav", "rf64_pcm16_stereo", "wav"),
        ("qy-codec-wav", "bw64_pcm24_mono_adm", "wav"),
        ("qy-codec-aiff", "aifc_twos_24_mono", "aiff"),
        ("qy-codec-aiff", "aifc_twos_1_mono", "aiff"),
        ("qy-codec-aiff", "aifc_twos_32_stereo", "aiff"),
        ("qy-codec-aiff", "aifc_sowt_8_mono", "aiff"),
        ("qy-codec-aiff", "aifc_sowt_20_dirty_pad_offset", "aiff"),
        ("qy-codec-aiff", "aifc_sowt_24_stereo", "aiff"),
        ("qy-codec-aiff", "aifc_sowt_32_mono", "aiff"),
        ("qy-codec-aiff", "aifc_fl32_stereo", "aiff"),
        ("qy-codec-aiff", "aifc_FL32_stereo", "aiff"),
        ("qy-codec-aiff", "aifc_fl64_mono", "aiff"),
        ("qy-codec-aiff", "aifc_FL64_mono", "aiff"),
    ] {
        let bytes = common::fixture(codec, &format!("{stem}.{extension}"));
        // These .expect files are written by upstream's independent fixture
        // generators; the expected PCM is not obtained by decoding with Auto.
        let text = String::from_utf8(common::fixture(codec, &format!("{stem}.expect"))).unwrap();
        let mut lines = text.lines();
        assert_eq!(lines.next(), Some("result ok"));
        let format: Vec<_> = lines.next().unwrap().split_whitespace().collect();
        let mut samples = None;
        for line in lines.by_ref() {
            if let Some(count) = line.strip_prefix("samples ") {
                samples = Some(count.parse::<usize>().unwrap());
                break;
            }
        }
        let expected: Vec<i32> = lines
            .flat_map(str::split_whitespace)
            .map(|s| s.parse().unwrap())
            .collect();
        assert_eq!(samples, Some(expected.len()));
        let result = check(common::make, &[&bytes]).unwrap();
        assert_eq!(result[0].ending, Ending::End, "{stem}");
        assert_eq!(result[0].words, expected, "{stem}");
        let actual = result[0].format.unwrap();
        assert_eq!(actual.sample_rate(), format[1].parse::<u32>().unwrap());
        assert_eq!(
            usize::from(actual.channels()),
            format[2].parse::<usize>().unwrap()
        );
        assert_eq!(
            usize::from(actual.bits()),
            format[3].parse::<usize>().unwrap()
        );
        assert!(!actual.is_lossy());
    }
}

#[test]
fn mixed_extension_and_builtin_sources_reuse_the_same_decoder() {
    let mut sources = Vec::new();
    let mut expected = Vec::new();
    for tag in [b"sowt", b"twos", b"fl32", b"fl64"] {
        for ch in 1..=3 {
            let (b, e) = support::fixture(tag, ch);
            sources.push(b);
            expected.push(e);
        }
    }
    // AIFC/NONE must still go through the upstream strict decoder.
    let (mut none, e) = support::fixture(b"twos", 2);
    let at = none.windows(4).position(|b| b == b"twos").unwrap();
    none[at..at + 4].copy_from_slice(b"NONE");
    sources.push(none);
    expected.push(e);
    for (dir, name) in [
        ("qy-codec-wav", "pcm16_stereo_44k.wav"),
        ("qy-codec-flac", "cli_16_stereo_44k_default.flac"),
    ] {
        let b = common::fixture(dir, name);
        let reference = qy_testkit::decode(&mut common::make(), &b, Chunking::Whole).unwrap();
        sources.push(b);
        expected.push(reference.words);
    }
    let refs: Vec<_> = sources.iter().map(Vec::as_slice).collect();
    let got = check(common::make, &refs).unwrap();
    for (d, e) in got.iter().zip(&expected) {
        assert_eq!(d.ending, Ending::End);
        assert!(!d.format.unwrap().is_lossy());
        assert_eq!(&d.words, e);
    }
    for b in &sources[..13] {
        assert_eq!(
            check_seek(common::make, b, &[0, 1, 9, 18, 19, 27]),
            Ok(SeekSupport::Supported)
        );
    }
    let mut d = common::make();
    decode(&mut d, &sources[0], Chunking::Bytewise).unwrap();
    assert_eq!(d.active(), Some(Active::Builtin));
    decode(&mut d, &sources[12], Chunking::Bytewise).unwrap();
    assert_eq!(d.active(), Some(Active::Builtin));
}

#[test]
fn official_base_needs_no_extra_routing_workspace() {
    let (b, expected) = support::fixture(b"sowt", 2);
    let got = check(common::make, &[&b, b"", b"FORM", &b]).unwrap();
    assert_eq!(got[0].ending, Ending::End);
    assert_eq!(got[0].words, expected);
    assert_eq!(got[3].words, expected);
    let mut d = common::make();
    let base_window = d.base().required_window();
    assert_eq!(d.required_window(), base_window);
    decode(&mut d, &b, Chunking::Bytewise).unwrap();
    assert_eq!(d.routing_detail(), None);
    assert_eq!(d.builtin().unwrap().codec(), qy_codec_auto::Codec::Aiff);
}

#[test]
fn routing_preserves_bad_input_contracts_and_streams_large_metadata() {
    let (b, _) = support::fixture(b"fl64", 3);
    let mut corpus: Vec<Vec<u8>> = (0..b.len()).map(|n| b[..n].to_vec()).collect();
    corpus.extend([
        support::form(&[
            support::sound(&[], 0, 0),
            support::comm(b"sowt", 16, 1, 0, b""),
        ]),
        support::form(&[
            support::fver(),
            support::chunk(b"JUNK", &vec![0; 20_001]),
            support::comm(b"sowt", 16, 1, 0, b""),
        ]),
    ]);
    let refs: Vec<_> = corpus.iter().map(Vec::as_slice).collect();
    check(common::make, &refs).unwrap();
    let large = corpus.last().unwrap();
    assert_eq!(
        check(common::make, &[large]).unwrap()[0].ending,
        Ending::End
    );
}

#[test]
fn terminal_errors_freeze_id3_diagnostics_until_reset() {
    // Minimized libFuzzer regression: complete first tag, truncated second tag.
    let bytes = b"ID3\x22\x22\0\0\0\0\x04*IF\x01ID3\0\x01\0r$\0X";
    for mode in [
        Chunking::Whole,
        Chunking::Bytewise,
        Chunking::Random { seed: 44, max: 43 },
    ] {
        let mut d = common::make();
        let got = decode(&mut d, bytes, mode).unwrap();
        assert_eq!(got.ending, Ending::Error(DecodeError::Truncated));
        let count = d.builtin().unwrap().skipped_tag_bytes();
        assert_eq!(count, bytes.len() as u64);
        for _ in 0..3 {
            assert_eq!(d.decode(bytes, true), Err(DecodeError::Truncated));
        }
        assert_eq!(d.builtin().unwrap().skipped_tag_bytes(), count);
        d.reset();
        assert_eq!(d.active(), None);
        assert_eq!(d.routing_detail(), None);
    }
}
