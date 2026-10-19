//! Stereo, PNS and TNS, ISO/IEC 14496-3:2009 Part 4 tool definitions.
use crate::{
    noiseless::{BAND_WORK, Ics, TnsFilter},
    tables::*,
};
use qy_core::DecodeError;
pub fn scale_quarter(value: i128, exponent: i16) -> Result<i128, DecodeError> {
    if value == 0 {
        return Ok(0);
    }
    let shift = i32::from(exponent).div_euclid(4) - 32;
    let product = value
        .checked_mul(i128::from(
            POW_QUARTER_Q32[i32::from(exponent).rem_euclid(4) as usize],
        ))
        .ok_or(DecodeError::Malformed)?;
    if shift >= 0 {
        let factor = 1i128
            .checked_shl(shift as u32)
            .filter(|x| *x > 0)
            .ok_or(DecodeError::Malformed)?;
        product.checked_mul(factor).ok_or(DecodeError::Malformed)
    } else if shift <= -128 {
        Ok(0)
    } else {
        Ok(product >> (-shift as u32))
    }
}
fn sqrt(n: u128) -> u128 {
    if n == 0 {
        return 0;
    }
    let mut x = 1u128 << (128 - n.leading_zeros()).div_ceil(2);
    loop {
        let next = (x + n / x) / 2;
        if next >= x {
            return x;
        }
        x = next;
    }
}
fn random(spectrum: &mut [i128], rng: &mut u32) -> u128 {
    let mut energy = 0u128;
    for value in spectrum {
        *rng ^= *rng << 13;
        *rng ^= *rng >> 17;
        *rng ^= *rng << 5;
        *value = i128::from((*rng >> 16) as i16);
        energy += (*value * *value) as u128;
    }
    energy
}
fn noise_scale(spectrum: &mut [i128], energy: u128, gain: i16) -> Result<(), DecodeError> {
    let root = sqrt(energy.checked_shl(32).ok_or(DecodeError::Malformed)?);
    if root == 0 {
        return Err(DecodeError::Malformed);
    }
    for value in spectrum {
        *value = scale_quarter(*value << 32, gain)? / root as i128;
    }
    Ok(())
}
pub fn pns(
    spectrum: &mut [i128],
    ics: Ics,
    books: &[u8],
    scales: &[i16],
    rng: &mut u32,
) -> Result<(), DecodeError> {
    let spectrum = spectrum
        .get_mut(..1024)
        .ok_or(DecodeError::CapacityExceeded)?;
    let books = books
        .get(..BAND_WORK)
        .ok_or(DecodeError::CapacityExceeded)?;
    let scales = scales
        .get(..BAND_WORK)
        .ok_or(DecodeError::CapacityExceeded)?;
    let mut first = 0;
    for g in 0..ics.groups {
        for band in 0..ics.max_sfb {
            if books[g * 64 + band] != 13 {
                continue;
            }
            for window in first..first + usize::from(ics.lengths[g]) {
                let base = window * ics.window_len();
                let values = &mut spectrum
                    [base + usize::from(ics.bands[band])..base + usize::from(ics.bands[band + 1])];
                let energy = random(values, rng);
                noise_scale(values, energy, scales[g * 64 + band])?;
            }
        }
        first += usize::from(ics.lengths[g]);
    }
    Ok(())
}
/// Common-window channel pair: correlated PNS is generated jointly, then stereo.
#[allow(clippy::too_many_arguments)]
pub fn stereo(
    spectrum: &mut [i128],
    ics: Ics,
    books: &[u8],
    scales: &[i16],
    mask: &[u8],
    mask_mode: u8,
    rng: &mut u32,
) -> Result<(), DecodeError> {
    let spectrum = spectrum
        .get_mut(..2048)
        .ok_or(DecodeError::CapacityExceeded)?;
    let books = books
        .get(..2 * BAND_WORK)
        .ok_or(DecodeError::CapacityExceeded)?;
    let scales = scales
        .get(..2 * BAND_WORK)
        .ok_or(DecodeError::CapacityExceeded)?;
    let mask = mask.get(..BAND_WORK).ok_or(DecodeError::CapacityExceeded)?;
    let (left, right) = spectrum.split_at_mut(1024);
    let mut first = 0;
    for g in 0..ics.groups {
        for band in 0..ics.max_sfb {
            let at = g * 64 + band;
            let (lcb, rcb) = (books[at], books[BAND_WORK + at]);
            for window in first..first + usize::from(ics.lengths[g]) {
                let base = window * ics.window_len();
                let range =
                    base + usize::from(ics.bands[band])..base + usize::from(ics.bands[band + 1]);
                let (l, r) = (&mut left[range.clone()], &mut right[range]);
                if lcb == 13 {
                    let energy = random(l, rng);
                    if rcb == 13 && mask[at] != 0 {
                        r.copy_from_slice(l);
                        noise_scale(r, energy, scales[BAND_WORK + at])?;
                    }
                    noise_scale(l, energy, scales[at])?;
                }
                if rcb == 13 && (lcb != 13 || mask[at] == 0) {
                    let energy = random(r, rng);
                    noise_scale(r, energy, scales[BAND_WORK + at])?;
                }
                if matches!(rcb, 14 | 15) {
                    let mut sign = if rcb == 15 { 1i128 } else { -1 };
                    if mask_mode == 1 && mask[at] != 0 {
                        sign = -sign;
                    }
                    let position = scales[BAND_WORK + at]
                        .checked_neg()
                        .ok_or(DecodeError::Malformed)?;
                    for (l, r) in l.iter().zip(r.iter_mut()) {
                        *r = scale_quarter(*l, position)?
                            .checked_mul(sign)
                            .ok_or(DecodeError::Malformed)?;
                    }
                } else if mask[at] != 0 && lcb != 13 && rcb != 13 {
                    for (l, r) in l.iter_mut().zip(r.iter_mut()) {
                        let a = l.checked_add(*r).ok_or(DecodeError::Malformed)?;
                        *r = l.checked_sub(*r).ok_or(DecodeError::Malformed)?;
                        *l = a;
                    }
                }
            }
        }
        first += usize::from(ics.lengths[g]);
    }
    Ok(())
}
pub fn tns(spectrum: &mut [i128], ics: Ics, filters: &[TnsFilter]) -> Result<(), DecodeError> {
    let spectrum = spectrum
        .get_mut(..1024)
        .ok_or(DecodeError::CapacityExceeded)?;
    for filter in filters {
        if filter.order > 12
            || filter.start > filter.end
            || usize::from(filter.end) > ics.window_len()
        {
            return Err(DecodeError::Malformed);
        }
        let mut a = [0i128; 13];
        a[0] = 1 << 30;
        let mut b = [0i128; 13];
        for m in 1..=filter.order {
            let q = i32::from(filter.coefficients[m - 1]);
            let reflection = match filter.resolution {
                3 => TNS_3_Q30.get((q + 4) as usize),
                4 => TNS_4_Q30.get((q + 8) as usize),
                _ => None,
            }
            .copied()
            .ok_or(DecodeError::Malformed)?;
            for i in 1..m {
                b[i] = a[i] + ((i128::from(reflection) * a[m - i]) >> 30);
            }
            a[1..m].copy_from_slice(&b[1..m]);
            a[m] = i128::from(reflection);
        }
        let base = usize::from(filter.window) * ics.window_len();
        let range = base + usize::from(filter.start)..base + usize::from(filter.end);
        let values = spectrum.get_mut(range).ok_or(DecodeError::Malformed)?;
        for n in 0..values.len() {
            let at = if filter.reverse {
                values.len() - 1 - n
            } else {
                n
            };
            let mut prediction = 0i128;
            for (j, coefficient) in a.iter().enumerate().take(filter.order.min(n) + 1).skip(1) {
                let before = if filter.reverse { at + j } else { at - j };
                prediction = prediction
                    .checked_add(
                        coefficient
                            .checked_mul(values[before])
                            .ok_or(DecodeError::Malformed)?,
                    )
                    .ok_or(DecodeError::Malformed)?;
            }
            values[at] = values[at]
                .checked_sub(prediction >> 30)
                .ok_or(DecodeError::Malformed)?;
        }
    }
    Ok(())
}
