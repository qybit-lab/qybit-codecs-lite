//! ISO/IEC 14496-3:2001 Annex 4.A, tables 4.A.1 through 4.A.12.
use crate::tables::*;
use qy_codec_mp4::bits::Bits;
use qy_core::DecodeError;
fn tree(book: u8) -> Result<&'static [[i16; 2]], DecodeError> {
    Ok(match book {
        0 => &HUFF_0,
        1 => &HUFF_1,
        2 => &HUFF_2,
        3 => &HUFF_3,
        4 => &HUFF_4,
        5 => &HUFF_5,
        6 => &HUFF_6,
        7 => &HUFF_7,
        8 => &HUFF_8,
        9 => &HUFF_9,
        10 => &HUFF_10,
        11 => &HUFF_11,
        _ => return Err(DecodeError::Malformed),
    })
}
fn index(bits: &mut Bits<'_>, book: u8) -> Result<u16, DecodeError> {
    let tree = tree(book)?;
    let mut at = 0;
    for _ in 0..19 {
        let node = tree.get(at).ok_or(DecodeError::Malformed)?;
        let next = node[bits.read(1)? as usize];
        if next == i16::MIN {
            return Err(DecodeError::Malformed);
        }
        if next < 0 {
            return Ok((-next - 1) as u16);
        }
        at = next as usize;
    }
    Err(DecodeError::Malformed)
}
pub fn scalefactor(bits: &mut Bits<'_>) -> Result<i16, DecodeError> {
    Ok(index(bits, 0)? as i16 - 60)
}
/// Decode one signed tuple. Unused output entries are zero, length is 2 or 4.
pub fn spectrum(bits: &mut Bits<'_>, book: u8) -> Result<([i16; 4], usize), DecodeError> {
    let (count, radix, offset, signed) = match book {
        1 | 2 => (4, 3, 1, true),
        3 | 4 => (4, 3, 0, false),
        5 | 6 => (2, 9, 4, true),
        7 | 8 => (2, 8, 0, false),
        9 | 10 => (2, 13, 0, false),
        11 => (2, 17, 0, false),
        _ => return Err(DecodeError::Malformed),
    };
    let mut i = index(bits, book)? as i16;
    let mut out = [0; 4];
    for value in out[..count].iter_mut().rev() {
        *value = i % radix - offset;
        i /= radix;
    }
    if !signed {
        for value in &mut out[..count] {
            if *value != 0 && bits.read(1)? != 0 {
                *value = -*value;
            }
        }
    }
    if book == 11 {
        for value in &mut out[..count] {
            if value.unsigned_abs() == 16 {
                let mut n = 4;
                while bits.read(1)? != 0 {
                    n += 1;
                    if n > 12 {
                        return Err(DecodeError::Malformed);
                    }
                }
                let magnitude = (1i16 << n) | bits.read(n)? as i16;
                *value = value.signum() * magnitude;
            }
        }
    }
    Ok((out, count))
}
