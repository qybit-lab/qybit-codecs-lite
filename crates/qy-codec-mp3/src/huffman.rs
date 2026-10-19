//! Primary authors' tables 24..41; linbits and signs follow each magnitude.
use crate::{bits::Bits, tables::*};
use qy_core::DecodeError;
fn table(book: u8) -> Result<(&'static [[i16; 2]], usize, u32), DecodeError> {
    Ok(match book {
        1 => (&HUFF_1, 2, 0),
        2 => (&HUFF_2, 3, 0),
        3 => (&HUFF_3, 3, 0),
        5 => (&HUFF_5, 4, 0),
        6 => (&HUFF_6, 4, 0),
        7 => (&HUFF_7, 6, 0),
        8 => (&HUFF_8, 6, 0),
        9 => (&HUFF_9, 6, 0),
        10 => (&HUFF_10, 8, 0),
        11 => (&HUFF_11, 8, 0),
        12 => (&HUFF_12, 8, 0),
        13 => (&HUFF_13, 16, 0),
        15 => (&HUFF_15, 16, 0),
        16..=23 => (
            &HUFF_16,
            16,
            [1, 2, 3, 4, 6, 8, 10, 13][(book - 16) as usize],
        ),
        24..=31 => (
            &HUFF_24,
            16,
            [4, 5, 6, 7, 8, 9, 11, 13][(book - 24) as usize],
        ),
        32 => (&HUFF_32, 0, 0),
        33 => (&HUFF_33, 0, 0),
        _ => return Err(DecodeError::Malformed),
    })
}
pub fn symbol(bits: &mut Bits<'_>, book: u8) -> Result<usize, DecodeError> {
    if book == 0 {
        return Ok(0);
    }
    let (tree, _, _) = table(book)?;
    let mut at = 0;
    for _ in 0..19 {
        let next = tree.get(at).ok_or(DecodeError::Malformed)?[bits.read(1)? as usize];
        if next < 0 {
            return Ok((-next - 1) as usize);
        }
        at = next as usize;
    }
    Err(DecodeError::Malformed)
}
pub fn pair(bits: &mut Bits<'_>, book: u8) -> Result<[i16; 2], DecodeError> {
    if book == 0 {
        return Ok([0; 2]);
    }
    let (_, radix, linbits) = table(book)?;
    if radix == 0 {
        return Err(DecodeError::Malformed);
    }
    let symbol = symbol(bits, book)?;
    let mut out = [(symbol / radix) as i16, (symbol % radix) as i16];
    for value in &mut out {
        if *value == 15 && linbits != 0 {
            *value += bits.read(linbits)? as i16;
        }
        if *value != 0 && bits.read(1)? != 0 {
            *value = -*value;
        }
    }
    Ok(out)
}
pub fn quad(bits: &mut Bits<'_>, book: u8) -> Result<[i16; 4], DecodeError> {
    if !matches!(book, 32 | 33) {
        return Err(DecodeError::Malformed);
    }
    let index = symbol(bits, book)?;
    let mut out = [0; 4];
    for (n, value) in out.iter_mut().enumerate() {
        if index & (8 >> n) != 0 {
            *value = if bits.read(1)? != 0 { -1 } else { 1 };
        }
    }
    Ok(out)
}
