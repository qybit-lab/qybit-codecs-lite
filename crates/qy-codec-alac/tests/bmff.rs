//! Small, independently constructed ALAC/ISO BMFF files (no reference encoder).
#![allow(clippy::unwrap_used, clippy::expect_used)]
use qy_codec_alac::{AlacDecoder, AlacPackets};
use qy_core::engine::Resources;
use qy_core::{DecodeError, Decoder, Status};
use qy_testkit::{Ending, SeekSupport, check, check_seek};

fn make() -> AlacDecoder {
    AlacDecoder::new(
        AlacPackets::new(
            Box::leak(vec![0; 4].into_boxed_slice()),
            Box::leak(vec![0; 4].into_boxed_slice()),
        )
        .unwrap(),
        Box::leak(vec![0; 4096].into_boxed_slice()),
        4096,
    )
    .unwrap()
}
fn boxed(tag: &[u8; 4], b: &[u8], wide: bool) -> Vec<u8> {
    let size = b.len() + if wide { 16 } else { 8 };
    let mut out = if wide { 1u32 } else { size as u32 }.to_be_bytes().to_vec();
    out.extend(tag);
    if wide {
        out.extend((size as u64).to_be_bytes());
    }
    out.extend(b);
    out
}
fn words(w: &[u32]) -> Vec<u8> {
    w.iter().flat_map(|x| x.to_be_bytes()).collect()
}
fn raw_packet() -> Vec<u8> {
    let mut out = vec![];
    let mut bit = 0;
    for (v, n) in [
        (0u64, 3),
        (0, 4),
        (0, 12),
        (1, 1),
        (0, 2),
        (1, 1),
        (2, 32),
        (0x8000, 16),
        (0x7fff, 16),
        (7, 3),
    ] {
        for i in (0..n).rev() {
            if bit % 8 == 0 {
                out.push(0);
            }
            let last = out.len() - 1;
            out[last] |= (((v >> i) & 1) as u8) << (7 - bit % 8);
            bit += 1;
        }
    }
    out
}
fn moov(
    offset: u64,
    count: u32,
    packet_size: u32,
    wide: bool,
    co64: bool,
    edit: Option<(u32, u32, u32)>,
) -> Vec<u8> {
    let bx = |tag: &[u8; 4], b: &[u8]| boxed(tag, b, wide);
    let mut cookie = 2u32.to_be_bytes().to_vec();
    cookie.extend([0, 16, 40, 10, 14, 1, 0, 255]);
    cookie.extend([0; 8]);
    cookie.extend(44100u32.to_be_bytes());
    let mut config = vec![0; 4];
    config.extend(cookie);
    let mut entry = vec![0; 28];
    entry[7] = 1; // self-contained data reference
    entry[17] = 1; // mono
    entry[19] = 16;
    entry[24..28].copy_from_slice(&(44100u32 << 16).to_be_bytes());
    entry.extend(bx(b"alac", &config));
    let mut stsd = words(&[0, 1]);
    stsd.extend(bx(b"alac", &entry));
    let mut stbl = bx(b"stsd", &stsd);
    stbl.extend(bx(b"stts", &words(&[0, 1, count, 2])));
    stbl.extend(bx(b"stsc", &words(&[0, 1, 1, count, 1])));
    stbl.extend(bx(b"stsz", &words(&[0, packet_size, count])));
    let mut offsets = words(&[0, 1]);
    if co64 {
        offsets.extend(offset.to_be_bytes());
    } else {
        offsets.extend(u32::try_from(offset).unwrap().to_be_bytes());
    }
    stbl.extend(bx(if co64 { b"co64" } else { b"stco" }, &offsets));
    let mut dref = words(&[0, 1]);
    // DataEntryUrlBox is kept ordinary; largesize support here is not claimed.
    dref.extend(boxed(b"url ", &words(&[1]), false));
    let mut minf = bx(b"dinf", &bx(b"dref", &dref));
    minf.extend(bx(b"stbl", &stbl));
    let mut mdhd = vec![0; 24];
    mdhd[12..16].copy_from_slice(&44100u32.to_be_bytes());
    mdhd[16..20].copy_from_slice(&count.saturating_mul(2).to_be_bytes());
    let mut handler = vec![0; 24];
    handler[8..12].copy_from_slice(b"soun");
    let mut mdia = bx(b"mdhd", &mdhd);
    mdia.extend(bx(b"hdlr", &handler));
    mdia.extend(bx(b"minf", &minf));
    let mut trak = bx(b"mdia", &mdia);
    let mut movie = vec![];
    if let Some((duration, scale, start)) = edit {
        let mut mvhd = vec![0; 100];
        mvhd[12..16].copy_from_slice(&scale.to_be_bytes());
        movie.extend(bx(b"mvhd", &mvhd));
        trak.extend(bx(
            b"edts",
            &bx(b"elst", &words(&[0, 1, duration, start, 0x10000])),
        ));
    }
    movie.extend(bx(b"trak", &trak));
    bx(b"moov", &movie)
}
fn source(wide: bool, co64: bool, count: u32) -> (Vec<u8>, u64, usize) {
    source_with_edit(wide, co64, count, None)
}
fn source_with_edit(
    wide: bool,
    co64: bool,
    count: u32,
    edit: Option<(u32, u32, u32)>,
) -> (Vec<u8>, u64, usize) {
    let packet = raw_packet();
    let ftyp = boxed(b"ftyp", b"M4A \0\0\0\0M4A ", wide);
    let first = moov(0, count, packet.len() as u32, wide, co64, edit);
    let header = if wide || count > 1 { 16 } else { 8 };
    let offset = (ftyp.len() + first.len() + header) as u64;
    let mut bytes = ftyp;
    bytes.extend(moov(offset, count, packet.len() as u32, wide, co64, edit));
    let size = u64::from(count) * packet.len() as u64 + header as u64;
    bytes.extend(if header == 16 { 1u32 } else { size as u32 }.to_be_bytes());
    bytes.extend(b"mdat");
    if header == 16 {
        bytes.extend(size.to_be_bytes());
    }
    bytes.extend(&packet);
    (bytes, offset, packet.len())
}

#[test]
fn all_box_widths_and_both_offset_tables_decode_and_seek() {
    for wide in [false, true] {
        for co64 in [false, true] {
            let (bytes, _, _) = source(wide, co64, 1);
            let got = check(make, &[&bytes]).unwrap();
            assert_eq!(got[0].ending, Ending::End);
            assert_eq!(got[0].words, [-32768, 32767]);
            assert_eq!(
                check_seek(make, &bytes, &[0, 1, 2, 3]),
                Ok(SeekSupport::Supported)
            );
        }
    }
}

#[test]
fn every_truncation_of_a_complete_small_file_has_consistent_failure() {
    for wide in [false, true] {
        let (bytes, _, _) = source(wide, wide, 1);
        let inputs: Vec<_> = (0..bytes.len()).map(|n| &bytes[..n]).collect();
        for got in check(make, &inputs).unwrap() {
            assert_eq!(got.ending, Ending::Error(DecodeError::Truncated));
            assert!(got.words.is_empty());
        }
    }
}

#[test]
fn billions_of_fixed_size_samples_do_not_require_billions_of_iterations() {
    let (bytes, first, size) = source(false, true, u32::MAX);
    let mut decoder = make();
    let progress = decoder.decode(&bytes, false).unwrap();
    assert_eq!(progress.status, Status::Frames(2));
    let demand = decoder.demand().unwrap();
    assert_eq!(demand.max_unit_frames, 2);
    assert_eq!(demand.unit_frames_capacity, 4);
    assert_eq!(demand.max_unit_bytes, size as u32);
    assert_eq!(demand.window, 4096);
    let frame = 2 * (u64::from(u32::MAX) - 1) + 1;
    assert_eq!(
        decoder.seek(frame),
        Ok(first + (u64::from(u32::MAX) - 1) * size as u64)
    );
    assert_eq!(decoder.declared_frames(), Some(2 * u64::from(u32::MAX)));
}

#[test]
fn edits_slice_exact_samples_or_explicitly_reject_fractional_sample_ends() {
    for (edit, expected) in [
        ((1, 44100, 0), vec![-32768]),
        ((1, 44100, 1), vec![32767]),
        ((1, 1000, 0), vec![-32768, 32767]), // coarse clock extends beyond media
    ] {
        let (bytes, _, _) = source_with_edit(false, true, 1, Some(edit));
        let got = check(make, &[&bytes]).unwrap();
        assert_eq!(got[0].ending, Ending::End);
        assert_eq!(got[0].words, expected);
    }
    let (bytes, _, _) = source_with_edit(false, true, 1, Some((1, 88200, 0)));
    let got = check(make, &[&bytes]).unwrap();
    assert_eq!(got[0].ending, Ending::Error(DecodeError::Unsupported));
    assert!(got[0].words.is_empty());
}
