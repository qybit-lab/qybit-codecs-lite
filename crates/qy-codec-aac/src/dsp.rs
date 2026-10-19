//! ISO/IEC 14496-3:2001 Part 4, 4.6.1/2 and 4.6.11.
//! Spectral and time samples use Q16 in the standard's native PCM amplitude.
//! Wide checked intermediates avoid a runtime float path or precision fallback.
use crate::tables::*;
use qy_core::DecodeError;
pub const FRACTION: u32 = 16;
pub fn inverse_quant(value: i16, sf: i16) -> Result<i128, DecodeError> {
    if !(0..=255).contains(&sf) {
        return Err(DecodeError::Malformed);
    }
    let inv = *INV_QUANT_Q32
        .get(usize::from(value.unsigned_abs()))
        .ok_or(DecodeError::Malformed)?;
    let product = i128::from(inv) * i128::from(POW_QUARTER_Q32[(sf % 4) as usize]);
    let shift = 73 - sf / 4; // Q64 * 2^(sf/4-25) -> Q16
    let magnitude = (product + (1i128 << (shift - 1))) >> shift;
    Ok(if value < 0 { -magnitude } else { magnitude })
}
fn cos(index: usize) -> i32 {
    let at = index % 8192;
    match at / 2048 {
        0 => COS_Q30[at],
        1 => -COS_Q30[4096 - at],
        2 => -COS_Q30[at - 4096],
        _ => COS_Q30[8192 - at],
    }
}
fn sin(index: usize) -> i32 {
    cos(index + 6144)
}
fn complex_product(re: i128, im: i128, c: i32, s: i32) -> Result<(i128, i128), DecodeError> {
    let a = re
        .checked_mul(i128::from(c))
        .ok_or(DecodeError::Malformed)?;
    let b = im
        .checked_mul(i128::from(s))
        .ok_or(DecodeError::Malformed)?;
    let x = re
        .checked_mul(i128::from(s))
        .ok_or(DecodeError::Malformed)?;
    let y = im
        .checked_mul(i128::from(c))
        .ok_or(DecodeError::Malformed)?;
    Ok((
        a.checked_sub(b).ok_or(DecodeError::Malformed)? >> 30,
        x.checked_add(y).ok_or(DecodeError::Malformed)? >> 30,
    ))
}
/// A 2M-point complex FFT computes the M-point DCT-IV, then IMDCT folding.
/// Pre-rotation exp(-i*pi*k/(2M)), FFT, post-rotation exp(-i*pi*(2t+1)/(4M)).
/// `fft` needs 4M i128 words (4096 for a long block), all host-owned.
pub fn imdct_fast(
    spectrum: &[i128],
    time: &mut [i128],
    fft: &mut [i128],
) -> Result<(), DecodeError> {
    let m = spectrum.len();
    if !matches!(m, 128 | 1024) {
        return Err(DecodeError::Unsupported);
    }
    let time = time.get_mut(..2 * m).ok_or(DecodeError::CapacityExceeded)?;
    let fft = fft.get_mut(..4 * m).ok_or(DecodeError::CapacityExceeded)?;
    if spectrum.iter().all(|v| *v == 0) {
        time.fill(0);
        return Ok(());
    }
    fft.fill(0);
    for (k, &value) in spectrum.iter().enumerate() {
        let phase = 2 * k * (1024 / m);
        let (re, im) = complex_product(value, 0, cos(phase), -sin(phase))?;
        fft[2 * k] = re;
        fft[2 * k + 1] = im;
    }
    let n = 2 * m;
    let shift = usize::BITS - n.trailing_zeros();
    for i in 0..n {
        let j = i.reverse_bits() >> shift;
        if j > i {
            fft.swap(2 * i, 2 * j);
            fft.swap(2 * i + 1, 2 * j + 1);
        }
    }
    let mut len = 2;
    while len <= n {
        for base in (0..n).step_by(len) {
            for j in 0..len / 2 {
                let a = 2 * (base + j);
                let b = 2 * (base + j + len / 2);
                let phase = 8192 * j / len;
                let (re, im) = complex_product(fft[b], fft[b + 1], cos(phase), -sin(phase))?;
                let (u, v) = (fft[a], fft[a + 1]);
                fft[a] = u.checked_add(re).ok_or(DecodeError::Malformed)?;
                fft[a + 1] = v.checked_add(im).ok_or(DecodeError::Malformed)?;
                fft[b] = u.checked_sub(re).ok_or(DecodeError::Malformed)?;
                fft[b + 1] = v.checked_sub(im).ok_or(DecodeError::Malformed)?;
            }
        }
        len *= 2;
    }
    // The compacted real DCT values overwrite only already-read FFT elements.
    for t in 0..m {
        let phase = (2 * t + 1) * (1024 / m);
        fft[t] =
            complex_product(fft[2 * t], fft[2 * t + 1], cos(phase), -sin(phase))?.0 / m as i128;
    }
    for (n, value) in time.iter_mut().enumerate() {
        *value = if n < m / 2 {
            fft[n + m / 2]
        } else if n < 3 * m / 2 {
            fft[3 * m / 2 - 1 - n]
                .checked_neg()
                .ok_or(DecodeError::Malformed)?
        } else {
            fft[n - 3 * m / 2]
                .checked_neg()
                .ok_or(DecodeError::Malformed)?
        };
    }
    Ok(())
}
/// Direct IMDCT: correctness baseline, not an MCU real-time claim.
pub fn imdct(spectrum: &[i128], time: &mut [i128]) -> Result<(), DecodeError> {
    let n = spectrum.len();
    if !matches!(n, 128 | 1024) {
        return Err(DecodeError::Unsupported);
    }
    let time = time.get_mut(..2 * n).ok_or(DecodeError::CapacityExceeded)?;
    if spectrum.iter().all(|v| *v == 0) {
        time.fill(0);
        return Ok(());
    }
    for (i, sample) in time.iter_mut().enumerate() {
        let phase = (2 * i + 1 + n) * (1024 / n);
        let mut sum = 0i128;
        for (k, &value) in spectrum.iter().enumerate() {
            if value == 0 {
                continue;
            }
            let product = value
                .checked_mul(i128::from(cos(phase * (2 * k + 1))))
                .ok_or(DecodeError::Malformed)?;
            sum = sum.checked_add(product).ok_or(DecodeError::Malformed)?;
        }
        *sample = sum / ((n as i128) << 30);
    }
    Ok(())
}
fn window(short: bool, kbd: bool, at: usize) -> i32 {
    match (short, kbd) {
        (false, false) => SIN_1024_Q30[at],
        (false, true) => KBD_1024_Q30[at],
        (true, false) => SIN_128_Q30[at],
        (true, true) => KBD_128_Q30[at],
    }
}
fn multiply(value: i128, gain: i32) -> Result<i128, DecodeError> {
    value
        .checked_mul(i128::from(gain))
        .map(|x| x >> 30)
        .ok_or(DecodeError::Malformed)
}
/// Apply window sequencing and overlap-add, writing one channel of 24-bit PCM.
/// `previous=None` is the first block: use its own shape for both window halves.
#[allow(clippy::too_many_arguments)]
pub fn synthesize(
    spectrum: &[i128],
    overlap: &mut [i128],
    time: &mut [i128],
    short_work: &mut [i128],
    fft: &mut [i128],
    pcm: &mut [i32],
    channel: usize,
    channels: usize,
    sequence: u8,
    shape: bool,
    previous: Option<bool>,
) -> Result<(), DecodeError> {
    if channels == 0 || channel >= channels || sequence > 3 {
        return Err(DecodeError::Malformed);
    }
    let spectrum = spectrum.get(..1024).ok_or(DecodeError::CapacityExceeded)?;
    let overlap = overlap
        .get_mut(..1024)
        .ok_or(DecodeError::CapacityExceeded)?;
    let time = time.get_mut(..2048).ok_or(DecodeError::CapacityExceeded)?;
    let short_work = short_work
        .get_mut(..256)
        .ok_or(DecodeError::CapacityExceeded)?;
    let needed = 1024usize
        .checked_mul(channels)
        .ok_or(DecodeError::CapacityExceeded)?;
    let pcm = pcm.get_mut(..needed).ok_or(DecodeError::CapacityExceeded)?;
    let previous = previous.unwrap_or(shape);
    if sequence == 2 {
        time.fill(0);
        for w in 0..8 {
            imdct_fast(&spectrum[w * 128..(w + 1) * 128], short_work, fft)?;
            let base = 448 + w * 128;
            for i in 0..256 {
                let gain = if i < 128 {
                    window(true, if w == 0 { previous } else { shape }, i)
                } else {
                    window(true, shape, 255 - i)
                };
                time[base + i] = time[base + i]
                    .checked_add(multiply(short_work[i], gain)?)
                    .ok_or(DecodeError::Malformed)?;
            }
        }
    } else {
        imdct_fast(spectrum, time, fft)?;
        for (i, value) in time.iter_mut().enumerate() {
            let gain = match (sequence, i) {
                (0 | 1, 0..=1023) => window(false, previous, i),
                (0 | 3, 1024..=2047) => window(false, shape, 2047 - i),
                (1, 1024..=1471) | (3, 576..=1023) => 1 << 30,
                (1, 1472..=1599) => window(true, shape, 1599 - i),
                (3, 448..=575) => window(true, previous, i - 448),
                _ => 0,
            };
            *value = multiply(*value, gain)?;
        }
    }
    for i in 0..1024 {
        let value = time[i]
            .checked_add(overlap[i])
            .ok_or(DecodeError::Malformed)?;
        let rounded = value.checked_add(128).ok_or(DecodeError::Malformed)? >> 8;
        pcm[i * channels + channel] = rounded.clamp(-8_388_608, 8_388_607) as i32;
        overlap[i] = time[1024 + i];
    }
    Ok(())
}
