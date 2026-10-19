#![allow(clippy::unwrap_used, clippy::expect_used)]
use qy_codec_mp4::relocate_moov;
use qy_core::DecodeError;
fn boxed(tag: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut b = ((body.len() + 8) as u32).to_be_bytes().to_vec();
    b.extend(tag);
    b.extend(body);
    b
}
fn moov(wide: bool, offsets: &[u64]) -> Vec<u8> {
    let mut data = vec![0; 4];
    data.extend((offsets.len() as u32).to_be_bytes());
    for offset in offsets {
        if wide {
            data.extend(offset.to_be_bytes());
        } else {
            data.extend((*offset as u32).to_be_bytes());
        }
    }
    let mut b = boxed(if wide { b"co64" } else { b"stco" }, &data);
    for tag in [b"stbl", b"minf", b"mdia", b"trak", b"moov"] {
        b = boxed(tag, &b);
    }
    b
}
#[test]
fn only_offsets_in_the_shifted_region_change_in_both_table_widths() {
    for wide in [false, true] {
        let mut b = moov(wide, &[0, 19, 20, 21, 999, 2000]);
        let n = b.len() as u64;
        let expected = moov(wide, &[0, 19, 20 + n, 21 + n, 999 + n, 2000]);
        relocate_moov(&mut b, 20, 1000).unwrap();
        assert_eq!(b, expected);
    }
}
#[test]
fn overlapping_offsets_and_narrow_overflow_are_not_wrapped() {
    let mut overlap = moov(true, &[1000]);
    assert_eq!(
        relocate_moov(&mut overlap, 20, 1000),
        Err(DecodeError::Malformed)
    );
    let mut narrow = moov(false, &[u64::from(u32::MAX) - 1]);
    assert_eq!(
        relocate_moov(&mut narrow, 20, u64::from(u32::MAX)),
        Err(DecodeError::Unsupported)
    );
    let mut wide = moov(true, &[u64::from(u32::MAX) - 1]);
    let n = wide.len() as u64;
    relocate_moov(&mut wide, 20, u64::from(u32::MAX)).unwrap();
    assert_eq!(wide, moov(true, &[u64::from(u32::MAX) - 1 + n]));
}
#[test]
fn all_truncated_metadata_is_rejected_without_panicking() {
    let b = moov(true, &[100]);
    for n in 1..b.len() {
        assert!(relocate_moov(&mut b[..n].to_vec(), 20, 1000).is_err());
    }
}
