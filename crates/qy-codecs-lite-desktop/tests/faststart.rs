#![allow(clippy::unwrap_used, clippy::expect_used)]
use qy_codec_alac::{AlacDecoder, AlacPackets};
use qy_codecs_lite_desktop::FastStartSource;
use qy_ext_demo::MemorySource;
use qy_player::TrackSource;
use std::io::{Read, Seek, SeekFrom};
fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!(
        "{}/../qy-codec-alac/tests/fixtures/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}
fn decode(bytes: &[u8]) -> Vec<i32> {
    let make = || {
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
    };
    qy_testkit::check(make, &[bytes]).unwrap().remove(0).words
}
#[test]
fn tail_moov_is_read_virtualized_and_seeks_exactly_without_changing_audio() {
    for depth in [16, 24] {
        for channels in [1, 2] {
            for rate in [44100, 192000] {
                let stem = format!("alac{depth}_{channels}ch_{rate}");
                let original = fixture(&format!("{stem}_tail.m4a"));
                let memory = MemorySource {
                    tracks: vec![
                        (stem.clone(), original.clone()),
                        ("raw".into(), b"not an mp4 file".to_vec()),
                    ],
                    seekable: true,
                };
                let mut source =
                    FastStartSource::new(memory, Box::leak(vec![0; 65536].into_boxed_slice()));
                let mut reader = source.open(0).unwrap();
                let mut normalized = vec![];
                reader.read_to_end(&mut normalized).unwrap();
                assert_eq!(normalized.len(), original.len());
                for at in [
                    0,
                    7,
                    12,
                    47,
                    500,
                    normalized.len() / 2,
                    normalized.len() - 1,
                    normalized.len(),
                    normalized.len() + 7,
                ] {
                    assert_eq!(reader.seek(SeekFrom::Start(at as u64)).unwrap(), at as u64);
                    let mut buf = [0; 97];
                    let n = reader.read(&mut buf).unwrap();
                    assert_eq!(
                        &buf[..n],
                        &normalized[at.min(normalized.len())..(at + n).min(normalized.len())]
                    );
                }
                drop(reader);
                let expected: Vec<i32> = fixture(&format!("{stem}.s32le"))
                    .chunks_exact(4)
                    .map(|b| i32::from_le_bytes(b.try_into().unwrap()))
                    .collect();
                assert_eq!(decode(&normalized), expected);
                let mut raw = source.open(1).unwrap();
                let mut actual = vec![];
                raw.read_to_end(&mut actual).unwrap();
                assert_eq!(actual, b"not an mp4 file");
            }
        }
    }
}
#[test]
fn workspace_is_reused_after_failed_open_and_front_moov_stays_unchanged() {
    let tail = fixture("alac16_2ch_44100_tail.m4a");
    let front = fixture("alac16_2ch_44100.m4a");
    let memory = MemorySource {
        tracks: vec![("tail".into(), tail), ("front".into(), front.clone())],
        seekable: true,
    };
    let mut source = FastStartSource::new(memory, Box::leak(vec![0; 32].into_boxed_slice()));
    assert!(source.open(0).is_err());
    let mut r = source.open(1).unwrap();
    let mut actual = vec![];
    r.read_to_end(&mut actual).unwrap();
    assert_eq!(actual, front);
    assert!(source.open(1).is_err());
    drop(r);
    assert!(source.open(1).is_ok());
}
