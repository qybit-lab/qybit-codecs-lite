//! Scalefactors and bounded main_data entropy decoding.
use crate::{bits::Bits, header::Header, huffman, side::Granule, tables::*};
use qy_core::DecodeError;
pub(crate) fn bands(rate: u32) -> Result<(&'static [u16], &'static [u16]), DecodeError> {
    Ok(match rate {
        8000 => (&LONG_8000, &SHORT_8000),
        11025 => (&LONG_11025, &SHORT_11025),
        12000 => (&LONG_12000, &SHORT_12000),
        16000 => (&LONG_16000, &SHORT_16000),
        22050 => (&LONG_22050, &SHORT_22050),
        24000 => (&LONG_24000, &SHORT_24000),
        32000 => (&LONG_32000, &SHORT_32000),
        44100 => (&LONG_44100, &SHORT_44100),
        48000 => (&LONG_48000, &SHORT_48000),
        _ => return Err(DecodeError::Unsupported),
    })
}
pub(crate) fn long_count(h: Header, g: Granule) -> usize {
    if g.block != 2 {
        22
    } else if !g.mixed {
        0
    } else if h.version == 3 {
        8
    } else {
        6
    }
}
#[derive(Debug, Clone, Copy)]
pub(crate) struct Band {
    pub start: usize,
    pub end: usize,
    pub sf: usize,
    pub band: usize,
    pub window: Option<usize>,
}
pub(crate) fn band(h: Header, g: Granule, index: usize) -> Result<Option<Band>, DecodeError> {
    let (long, short) = bands(h.rate)?;
    let count = long_count(h, g);
    if index < count {
        return Ok(Some(Band {
            start: usize::from(long[index]),
            end: usize::from(long[index + 1]),
            sf: index,
            band: index,
            window: None,
        }));
    }
    if g.block != 2 {
        return Ok(None);
    }
    let at = index - count;
    let b = if g.mixed { 3 } else { 0 } + at / 3;
    let window = at % 3;
    if b >= 13 {
        return Ok(None);
    }
    let width = usize::from(short[b + 1] - short[b]);
    let start = 3 * usize::from(short[b]) + window * width;
    Ok(Some(Band {
        start,
        end: start + width,
        sf: 24 + 3 * b + window,
        band: b,
        window: Some(window),
    }))
}
fn slot(h: Header, g: Granule, index: usize) -> usize {
    if g.block != 2 {
        index
    } else {
        let count = long_count(h, g);
        if index < count {
            index
        } else {
            24 + (if g.mixed { 9 } else { 0 }) + index - count
        }
    }
}
#[allow(clippy::too_many_arguments)] // independent host slices, no allocation or copied workspace
pub(crate) fn scalefactors(
    bits: &mut Bits<'_>,
    h: Header,
    g: &mut Granule,
    granule: usize,
    scfsi: u8,
    sf: &mut [u8],
    limits: &mut [u8],
    right: bool,
) -> Result<(), DecodeError> {
    let sf = sf.get_mut(..64).ok_or(DecodeError::CapacityExceeded)?;
    let limits = limits.get_mut(..64).ok_or(DecodeError::CapacityExceeded)?;
    limits.fill(if h.version == 3 { 7 } else { 255 });
    if h.version == 3 {
        let first = [0, 0, 0, 0, 3, 1, 1, 1, 2, 2, 2, 3, 3, 3, 4, 4][g.compress as usize];
        let last = [0, 1, 2, 3, 0, 1, 2, 3, 1, 2, 3, 1, 2, 3, 2, 3][g.compress as usize];
        if g.block == 2 {
            sf.fill(0);
            let count = if g.mixed { 35 } else { 36 };
            let split = if g.mixed { 17 } else { 18 };
            for i in 0..count {
                sf[slot(h, *g, i)] = bits.read(if i < split { first } else { last })? as u8;
            }
        } else {
            let offsets = [0, 6, 11, 16, 21];
            for group in 0..4 {
                if granule == 0 || scfsi & (8 >> group) == 0 {
                    for value in &mut sf[offsets[group]..offsets[group + 1]] {
                        *value = bits.read(if group < 2 { first } else { last })? as u8;
                    }
                }
            }
            sf[21] = 0;
        }
    } else {
        sf.fill(0);
        let mut compress = usize::from(g.compress);
        let intensity = right && h.extension & 1 != 0;
        let (class, widths) = if !intensity {
            if compress < 400 {
                (
                    0,
                    [
                        (compress >> 4) / 5,
                        (compress >> 4) % 5,
                        (compress % 16) >> 2,
                        compress % 4,
                    ],
                )
            } else if compress < 500 {
                compress -= 400;
                (
                    1,
                    [(compress >> 2) / 5, (compress >> 2) % 5, compress % 4, 0],
                )
            } else {
                compress -= 500;
                g.pre = true;
                (2, [compress / 3, compress % 3, 0, 0])
            }
        } else {
            compress >>= 1;
            if compress < 180 {
                (3, [compress / 36, (compress % 36) / 6, compress % 6, 0])
            } else if compress < 244 {
                compress -= 180;
                (4, [compress >> 4, (compress % 16) >> 2, compress % 4, 0])
            } else {
                compress -= 244;
                (5, [compress / 3, compress % 3, 0, 0])
            }
        };
        let counts = [
            [[6, 5, 5, 5], [9, 9, 9, 9], [6, 9, 9, 9]],
            [[6, 5, 7, 3], [9, 9, 12, 6], [6, 9, 12, 6]],
            [[11, 10, 0, 0], [18, 18, 0, 0], [15, 18, 0, 0]],
            [[7, 7, 7, 0], [12, 12, 12, 0], [6, 15, 12, 0]],
            [[6, 6, 6, 3], [12, 9, 9, 6], [6, 12, 9, 6]],
            [[8, 8, 5, 0], [15, 12, 9, 0], [6, 18, 9, 0]],
        ];
        let kind = if g.block != 2 {
            0
        } else if g.mixed {
            2
        } else {
            1
        };
        let mut logical = 0;
        for (part, &width) in widths.iter().enumerate() {
            for _ in 0..counts[class][kind][part] {
                let at = slot(h, *g, logical);
                logical += 1;
                *sf.get_mut(at).ok_or(DecodeError::Malformed)? = bits.read(width as u32)? as u8;
                limits[at] = if width == 0 { 255 } else { (1u8 << width) - 1 };
            }
        }
    }
    Ok(())
}
pub(crate) fn entropy(
    bits: &mut Bits<'_>,
    h: Header,
    g: Granule,
    quant: &mut [i16],
) -> Result<(), DecodeError> {
    let quant = quant.get_mut(..576).ok_or(DecodeError::CapacityExceeded)?;
    quant.fill(0);
    let (long, short) = bands(h.rate)?;
    let (a, b) = if g.block == 2 {
        let a = if !g.mixed {
            3 * usize::from(short[3])
        } else {
            let n = long_count(h, g);
            let extra = (g.regions[0] + 1).saturating_sub(n);
            usize::from(long[n]) + extra * usize::from(short[4] - short[3])
        };
        (a, 576)
    } else {
        (
            usize::from(*long.get(g.regions[0] + 1).ok_or(DecodeError::Malformed)?),
            usize::from(
                *long
                    .get(g.regions[0] + g.regions[1] + 2)
                    .ok_or(DecodeError::Malformed)?,
            ),
        )
    };
    let mut at = 0;
    while at < g.big * 2 {
        let book = g.tables[if at < a {
            0
        } else if at < b {
            1
        } else {
            2
        }];
        quant[at..at + 2].copy_from_slice(&huffman::pair(bits, book)?);
        at += 2;
    }
    while at + 4 <= 576 && bits.remaining() != 0 {
        let mut trial = bits.clone();
        match huffman::quad(&mut trial, 32 + g.quad) {
            Ok(values) => {
                quant[at..at + 4].copy_from_slice(&values);
                *bits = trial;
                at += 4;
            }
            Err(DecodeError::Truncated) => break, // final incomplete count1 tuple is stuffing
            Err(error) => return Err(error),
        }
    }
    bits.skip(bits.remaining())?;
    Ok(())
}
