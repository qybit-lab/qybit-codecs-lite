#![allow(clippy::unwrap_used, clippy::expect_used)]
use qy_codec_mp3::{Buffers, FrameDecoder, Mp3Decoder, header::Header};
use qy_core::engine::Resources;
use qy_core::{DecodeError, Decoder, Status};
use qy_testkit::{Chunking, Ending, check, decode};
fn leak<T: Default + Clone>(n: usize) -> &'static mut [T] {
    Box::leak(vec![T::default(); n].into_boxed_slice())
}
fn buffers() -> Buffers {
    Buffers {
        pcm: leak(2304),
        quant: leak(1152),
        spectrum: leak(1152),
        overlap: leak(1152),
        hybrid: leak(1152),
        work: leak(576),
        polyphase: leak(2048),
        reservoir: leak(2048),
        scalefactors: leak(128),
        intensity_limits: leak(64),
    }
}
fn make() -> Mp3Decoder {
    Mp3Decoder::new(FrameDecoder::new(buffers()).unwrap(), 2048).unwrap()
}
fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!(
        "{}/tests/fixtures/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}
fn zero(header: [u8; 4]) -> Vec<u8> {
    let h = Header::parse(&header).unwrap();
    let mut data = vec![0; h.frame_bytes];
    data[..4].copy_from_slice(&header);
    data
}
#[test]
fn all_truncations_backpressure_partial_release_sticky_errors_and_reset() {
    let source = zero([0xff, 0xfb, 0x90, 0]);
    let prefixes: Vec<_> = (0..=source.len()).map(|n| &source[..n]).collect();
    let results = check(make, &prefixes).unwrap();
    assert!(
        results[..source.len()]
            .iter()
            .all(|r| matches!(r.ending, Ending::Error(_)))
    );
    assert_eq!(results[source.len()].ending, Ending::End);
    assert_eq!(results[source.len()].words, vec![0; 2304]);
    let mut d = make();
    assert_eq!(
        d.decode(&source, true).unwrap().status,
        Status::Frames(1152)
    );
    assert_eq!(d.demand().unwrap().decode_unit.codec, "MP3 (lossy)");
    let p = d.decode(b"bad", true).unwrap();
    assert_eq!(p.consumed, 0);
    assert_eq!(p.status, Status::NeedOutput);
    d.release(17);
    assert_eq!(d.pcm().len(), 2270);
    d.release(usize::MAX);
    assert_eq!(d.decode(b"bad!", true), Err(DecodeError::Malformed));
    let detail = d.last_detail();
    assert!(d.pcm().is_empty());
    assert_eq!(d.decode(&source, true), Err(DecodeError::Malformed));
    assert_eq!(d.last_detail(), detail);
    d.reset();
    assert_eq!(d.format(), None);
    assert_eq!(d.last_detail(), None);
    assert_eq!(
        d.decode(&source, true).unwrap().status,
        Status::Frames(1152)
    );
}
#[test]
fn complete_frame_bit_budget_corruption_is_malformed_but_missing_bytes_are_truncated() {
    let source = zero([0xff, 0xfb, 0x90, 0]);
    let mut bad = source.clone();
    // First granule/channel's part2_3_length begins at side-info bit20.
    // 4095 exceeds all available main-data bits in this complete physical frame.
    for bit in 20..32 {
        bad[4 + bit / 8] |= 1 << (7 - bit % 8);
    }
    let result = check(make, &[&bad, &source[..source.len() - 1], &source]).unwrap();
    assert_eq!(result[0].ending, Ending::Error(DecodeError::Malformed));
    assert_eq!(result[1].ending, Ending::Error(DecodeError::Truncated));
    assert_eq!(result[2].ending, Ending::End);
    let mut raw = FrameDecoder::new(buffers()).unwrap();
    assert_eq!(raw.decode_frame(&bad), Err(DecodeError::Malformed));
    assert_eq!(raw.decode_frame(&source), Err(DecodeError::Malformed));
    raw.reset();
    assert_eq!(
        raw.decode_frame(&source[..source.len() - 1]),
        Err(DecodeError::Truncated)
    );
}
#[test]
fn every_workspace_and_atomic_input_budget_is_explicit() {
    for field in 0..7 {
        let mut b = buffers();
        match field {
            0 => b.pcm = leak(2303),
            1 => b.quant = leak(1151),
            2 => b.spectrum = leak(1151),
            3 => b.overlap = leak(1151),
            4 => b.hybrid = leak(1151),
            5 => b.polyphase = leak(2047),
            _ => b.scalefactors = leak(127),
        }
        let mut d = Mp3Decoder::new(FrameDecoder::new(b).unwrap(), 2048).unwrap();
        assert_eq!(
            d.decode(&zero([0xff, 0xfb, 0x90, 0]), true),
            Err(DecodeError::CapacityExceeded)
        );
        assert!(d.capacity_rejection().is_some());
        assert!(d.pcm().is_empty());
    }
    for field in 0..3 {
        let mut b = buffers();
        match field {
            0 => b.work = leak(575),
            1 => b.reservoir = leak(2047),
            _ => b.intensity_limits = leak(63),
        }
        assert!(matches!(
            FrameDecoder::new(b),
            Err(DecodeError::CapacityExceeded)
        ));
    }
    let mut d = Mp3Decoder::new(FrameDecoder::new(buffers()).unwrap(), 10).unwrap();
    assert_eq!(
        d.decode(&zero([0xff, 0xfb, 0x90, 0]), true),
        Err(DecodeError::CapacityExceeded)
    );
    assert!(d.capacity_rejection().is_some());
    let mut d = Mp3Decoder::new(FrameDecoder::new(buffers()).unwrap(), 72).unwrap();
    d.decode(&zero([0xff, 0xe3, 0x18, 0xc0]), true).unwrap();
    d.release(576);
    let mut tail = vec![0; 128];
    tail[..3].copy_from_slice(b"TAG");
    assert_eq!(d.decode(&tail, true), Err(DecodeError::CapacityExceeded));
    assert!(d.capacity_rejection().is_some());
}
#[test]
fn xing_metadata_frames_keep_their_physical_mpeg_crc_protection() {
    fn crc(mut value: u16, bytes: &[u8]) -> u16 {
        // Independent polynomial long division, MSB first, no reflected table.
        for &byte in bytes {
            for bit in (0..8).rev() {
                let top = value & 0x8000 != 0;
                value <<= 1;
                if top ^ (byte & (1 << bit) != 0) {
                    value ^= 0x8005;
                }
            }
        }
        value
    }
    for header in [
        [0xff, 0xfa, 0x90, 0],
        [0xff, 0xf2, 0x40, 0xc0],
        [0xff, 0xe2, 0x40, 0],
    ] {
        let h = Header::parse(&header).unwrap();
        let mut tag = zero(header);
        let at = 4 + h.side_bytes;
        tag[at..at + 4].copy_from_slice(b"Xing");
        let code = crc(crc(0xffff, &tag[2..4]), &tag[6..6 + h.side_bytes]);
        tag[4..6].copy_from_slice(&code.to_be_bytes());
        let mut source = tag.clone();
        source.extend(zero(header));
        // The zero audio frame also needs a valid CRC.
        let next = h.frame_bytes;
        let code = crc(
            crc(0xffff, &source[next + 2..next + 4]),
            &source[next + 6..next + 6 + h.side_bytes],
        );
        source[next + 4..next + 6].copy_from_slice(&code.to_be_bytes());
        assert_eq!(check(make, &[&source]).unwrap()[0].ending, Ending::End);
        source[4] ^= 1;
        assert_eq!(
            check(make, &[&source]).unwrap()[0].ending,
            Ending::Error(DecodeError::Malformed)
        );
    }
}
#[test]
fn generated_reference_files_match_under_all_chunkings_and_reuse() {
    let stems = ["mp3_2ch_44100", "mp3_1ch_22050", "mp3_2ch_8000"];
    let sources: Vec<_> = stems
        .iter()
        .flat_map(|s| {
            [
                fixture(&format!("{s}.mp3")),
                fixture(&format!("{s}_gapless.mp3")),
            ]
        })
        .collect();
    let views: Vec<_> = sources.iter().map(Vec::as_slice).collect();
    let results = check(make, &views).unwrap();
    for (i, result) in results.iter().enumerate() {
        assert_eq!(result.ending, Ending::End);
        let suffix = if i % 2 == 1 { "_gapless" } else { "" };
        let reference: Vec<i32> = fixture(&format!("{}{suffix}.s32le", stems[i / 2]))
            .chunks_exact(4)
            .map(|b| i32::from_le_bytes(b.try_into().unwrap()))
            .collect();
        assert_eq!(result.words.len(), reference.len());
        let channels = if i / 2 == 1 { 1 } else { 2 };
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
        if i % 2 == 1 {
            assert_eq!(result.words.len() / channels, 4097);
        }
    }
}
#[test]
fn large_id3_multiple_tags_footer_tail_and_damaged_gapless_metadata() {
    let source = fixture("mp3_2ch_44100.mp3");
    let expected = decode(&mut make(), &source, Chunking::Whole).unwrap();
    let size = 150007u32;
    let mut tagged = vec![b'I', b'D', b'3', 4, 0, 16, 0, 0, 0, 0];
    for i in 0..4 {
        tagged[6 + i] = ((size >> (7 * (3 - i))) & 127) as u8;
    }
    let mut footer = tagged.clone();
    footer[..3].copy_from_slice(b"3DI");
    tagged.extend(vec![0; size as usize]);
    tagged.extend(footer);
    tagged.extend(b"ID3\x03\0\0\0\0\0\0");
    let prefix = tagged.len();
    tagged.extend(&source);
    let mut tail = vec![0; 128];
    tail[..3].copy_from_slice(b"TAG");
    tagged.extend(tail);
    let result = check(make, &[&tagged]).unwrap();
    assert_eq!(result[0], expected);
    let mut d = make();
    decode(&mut d, &tagged, Chunking::Whole).unwrap();
    assert_eq!(d.skipped_tag_bytes(), prefix as u64);
    let short = &tagged[..100];
    let result = check(make, &[short]).unwrap();
    assert_eq!(result[0].ending, Ending::Error(DecodeError::Truncated));
    for name in ["mp3_2ch_44100_gapless.mp3", "mp3_1ch_22050_gapless.mp3"] {
        let mut bad = fixture(name);
        let start = qy_codec_mp3::tags::id3_length(&bad).unwrap() as usize;
        let h = Header::parse(&bad[start..]).unwrap();
        let tag = start + 4 + h.side_bytes + 120;
        bad[tag + 21] ^= 1;
        let result = check(make, &[&bad]).unwrap();
        assert_eq!(result[0].ending, Ending::Error(DecodeError::Malformed));
    }
}
