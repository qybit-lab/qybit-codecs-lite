//! GA ICS/sections/scalefactors/spectral syntax, Part 4 tables 4.6 and 4.44-50.
use crate::{config::Config, huffman, tables::*};
use qy_codec_mp4::bits::Bits;
use qy_core::DecodeError;
pub const BAND_WORK: usize = 8 * 64;
#[derive(Debug, Clone, Copy)]
pub struct Ics {
    pub(crate) sequence: u8,
    pub(crate) shape: bool,
    pub(crate) max_sfb: usize,
    pub(crate) groups: usize,
    pub(crate) lengths: [u8; 8],
    pub(crate) bands: &'static [u16],
}
impl Ics {
    pub fn sequence(self) -> u8 {
        self.sequence
    }
    pub fn shape(self) -> bool {
        self.shape
    }
    pub fn short(self) -> bool {
        self.sequence == 2
    }
    pub fn window_len(self) -> usize {
        if self.short() { 128 } else { 1024 }
    }
    pub fn parse(bits: &mut Bits<'_>, cfg: Config) -> Result<Self, DecodeError> {
        if bits.read(1)? != 0 {
            return Err(DecodeError::Malformed);
        }
        let sequence = bits.read(2)? as u8;
        let shape = bits.read(1)? != 0;
        let short = sequence == 2;
        let bands: &'static [u16] = match (cfg.rate_index, short) {
            (0 | 1, false) => &BANDS_84,
            (0 | 1, true) => &BANDS_85,
            (2, false) => &BANDS_82,
            (2, true) => &BANDS_83,
            (3 | 4, false) => &BANDS_73,
            (3..=5, true) => &BANDS_74,
            (5, false) => &BANDS_75,
            (6 | 7, false) => &BANDS_80,
            (6 | 7, true) => &BANDS_81,
            (8..=10, false) => &BANDS_78,
            (8..=10, true) => &BANDS_79,
            (11, false) => &BANDS_76,
            (11, true) => &BANDS_77,
            _ => return Err(DecodeError::Unsupported),
        };
        let max_sfb = bits.read(if short { 4 } else { 6 })? as usize;
        if max_sfb >= bands.len() {
            return Err(DecodeError::Malformed);
        }
        let mut lengths = [0; 8];
        lengths[0] = 1;
        let mut groups = 1;
        if short {
            let grouping = bits.read(7)?;
            for i in (0..7).rev() {
                if grouping & (1 << i) != 0 {
                    lengths[groups - 1] += 1;
                } else {
                    lengths[groups] = 1;
                    groups += 1;
                }
            }
        } else if bits.read(1)? != 0 {
            return Err(DecodeError::Malformed);
        } // LC has no prediction
        Ok(Self {
            sequence,
            shape,
            max_sfb,
            groups,
            lengths,
            bands,
        })
    }
}
#[derive(Debug, Clone, Copy, Default)]
pub struct TnsFilter {
    pub window: u8,
    pub start: u16,
    pub end: u16,
    pub order: usize,
    pub reverse: bool,
    pub resolution: u8,
    pub coefficients: [i8; 12],
}
fn tns(
    bits: &mut Bits<'_>,
    ics: Ics,
    cfg: Config,
    filters: &mut [TnsFilter],
) -> Result<usize, DecodeError> {
    let short = ics.short();
    let max_bands = if short {
        [9, 9, 10, 14, 14, 14, 14, 14, 14, 14, 14, 14]
    } else {
        [31, 31, 34, 40, 42, 51, 46, 46, 42, 42, 42, 39]
    };
    let limit = *max_bands
        .get(usize::from(cfg.rate_index))
        .ok_or(DecodeError::Malformed)?;
    let mut used = 0;
    for window in 0..if short { 8 } else { 1 } {
        let n = bits.read(if short { 1 } else { 2 })? as usize;
        let resolution = if n != 0 { bits.read(1)? as u8 + 3 } else { 3 };
        let mut bottom = ics.bands.len() - 1;
        for _ in 0..n {
            let top = bottom;
            bottom = top.saturating_sub(bits.read(if short { 4 } else { 6 })? as usize);
            let order = bits.read(if short { 3 } else { 5 })? as usize;
            let mut filter = TnsFilter {
                window,
                start: ics.bands[bottom.min(limit).min(ics.max_sfb)],
                end: ics.bands[top.min(limit).min(ics.max_sfb)],
                order: order.min(if short { 7 } else { 12 }),
                resolution,
                ..TnsFilter::default()
            };
            if order != 0 {
                filter.reverse = bits.read(1)? != 0;
                let width = u32::from(resolution) - bits.read(1)? as u32;
                for i in 0..order {
                    let coefficient = bits.signed(width)? as i8;
                    if i < filter.order {
                        filter.coefficients[i] = coefficient;
                    }
                }
            }
            *filters.get_mut(used).ok_or(DecodeError::CapacityExceeded)? = filter;
            used += 1;
        }
    }
    Ok(used)
}
#[derive(Debug, Clone, Copy)]
pub struct Channel {
    pub ics: Ics,
    pub filters: usize,
}
/// Parse quantized spectra and tool metadata only; pseudo codebooks do not yet
/// synthesize audio. The packet layer must apply PNS/IS/TNS before publishing PCM.
#[allow(clippy::too_many_arguments)]
pub fn parse(
    bits: &mut Bits<'_>,
    cfg: Config,
    common: Option<Ics>,
    quant: &mut [i16],
    books: &mut [u8],
    scales: &mut [i16],
    filters: &mut [TnsFilter],
    right: bool,
) -> Result<Channel, DecodeError> {
    let gain = bits.read(8)? as i16;
    let ics = match common {
        Some(ics) => ics,
        None => Ics::parse(bits, cfg)?,
    };
    let quant = quant.get_mut(..1024).ok_or(DecodeError::CapacityExceeded)?;
    let books = books
        .get_mut(..BAND_WORK)
        .ok_or(DecodeError::CapacityExceeded)?;
    let scales = scales
        .get_mut(..BAND_WORK)
        .ok_or(DecodeError::CapacityExceeded)?;
    quant.fill(0);
    books.fill(0);
    scales.fill(0);
    let width = if ics.short() { 3 } else { 5 };
    let escape = (1 << width) - 1;
    for g in 0..ics.groups {
        let mut band = 0;
        while band < ics.max_sfb {
            let book = bits.read(4)? as u8;
            if book == 12 || (!right && book >= 14) {
                return Err(DecodeError::Malformed);
            }
            let mut n = 0;
            loop {
                let add = bits.read(width)? as usize;
                n += add;
                if n > ics.max_sfb - band {
                    return Err(DecodeError::Malformed);
                }
                if add != escape {
                    break;
                }
            }
            if n == 0 {
                return Err(DecodeError::Malformed);
            }
            books[g * 64 + band..g * 64 + band + n].fill(book);
            band += n;
        }
    }
    let (mut sf, mut intensity, mut noise, mut first_noise) = (gain, 0i16, gain - 90, true);
    for g in 0..ics.groups {
        for band in 0..ics.max_sfb {
            let at = g * 64 + band;
            scales[at] = match books[at] {
                0 => 0,
                13 => {
                    let delta = if first_noise {
                        first_noise = false;
                        bits.read(9)? as i16 - 256
                    } else {
                        huffman::scalefactor(bits)?
                    };
                    noise = noise.checked_add(delta).ok_or(DecodeError::Malformed)?;
                    noise
                }
                14 | 15 => {
                    intensity = intensity
                        .checked_add(huffman::scalefactor(bits)?)
                        .ok_or(DecodeError::Malformed)?;
                    intensity
                }
                _ => {
                    sf = sf
                        .checked_add(huffman::scalefactor(bits)?)
                        .ok_or(DecodeError::Malformed)?;
                    if !(0..=255).contains(&sf) {
                        return Err(DecodeError::Malformed);
                    }
                    sf
                }
            };
        }
    }
    let mut pulses = [(0usize, 0i16); 4];
    let mut pulse_count = 0;
    if bits.read(1)? != 0 {
        if ics.short() {
            return Err(DecodeError::Malformed);
        }
        pulse_count = bits.read(2)? as usize + 1;
        let start = bits.read(6)? as usize;
        if start >= ics.bands.len() - 1 {
            return Err(DecodeError::Malformed);
        }
        let mut bin = usize::from(ics.bands[start]);
        for pulse in &mut pulses[..pulse_count] {
            bin += bits.read(5)? as usize;
            if bin >= 1024 {
                return Err(DecodeError::Malformed);
            }
            *pulse = (bin, bits.read(4)? as i16);
        }
    }
    let filter_count = if bits.read(1)? != 0 {
        tns(bits, ics, cfg, filters)?
    } else {
        0
    };
    if bits.read(1)? != 0 {
        return Err(DecodeError::Unsupported);
    } // SSR gain control
    let mut first_window = 0;
    for g in 0..ics.groups {
        for band in 0..ics.max_sfb {
            let book = books[g * 64 + band];
            if book == 0 || book >= 13 {
                continue;
            }
            for w in first_window..first_window + usize::from(ics.lengths[g]) {
                let start = w * ics.window_len() + usize::from(ics.bands[band]);
                let end = w * ics.window_len() + usize::from(ics.bands[band + 1]);
                let mut at = start;
                while at < end {
                    let (tuple, n) = huffman::spectrum(bits, book)?;
                    quant
                        .get_mut(at..at + n)
                        .ok_or(DecodeError::Malformed)?
                        .copy_from_slice(&tuple[..n]);
                    at += n;
                }
                if at != end {
                    return Err(DecodeError::Malformed);
                }
            }
        }
        first_window += usize::from(ics.lengths[g]);
    }
    for &(bin, amp) in &pulses[..pulse_count] {
        let sample = &mut quant[bin];
        *sample += if *sample > 0 { amp } else { -amp };
        if sample.unsigned_abs() > 8191 {
            return Err(DecodeError::Malformed);
        }
    }
    Ok(Channel {
        ics,
        filters: filter_count,
    })
}
