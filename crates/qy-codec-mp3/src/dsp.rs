//! Checked fixed-point Layer III hybrid and polyphase filterbanks, normalized Q40.
//!
//! Samples are stored as `i64` Q40 (full scale 2^40, headroom 2^23); every
//! product is formed exactly in `i128` and a sum is rounded to Q40 once.
//! A value that does not fit is a decode error, never a wrap. The IMDCT and the
//! polyphase matrixing use exact symmetries of their cosine kernels (see
//! `hybrid` and `synth`); the unit tests check both against direct float
//! evaluation of the defining equations.
use crate::{header::Header, side::Granule, spectral, tables::*};
use qy_core::DecodeError;
pub const FRACTION: u32 = 40;
fn narrow(value: i128) -> Result<i64, DecodeError> {
    i64::try_from(value).map_err(|_| DecodeError::Malformed)
}
/// Round a sum of exact Q40 × Q40 products (Q80) to Q40.
fn round40(sum: i128) -> Result<i64, DecodeError> {
    narrow((sum + (1i128 << 39)) >> 40)
}
pub fn inverse_quant(value: i16, quarter: i16) -> Result<i64, DecodeError> {
    if !(-512..=45).contains(&quarter) {
        return Err(DecodeError::Malformed);
    }
    let magnitude = *INV_QUANT_Q32
        .get(usize::from(value.unsigned_abs()))
        .ok_or(DecodeError::Malformed)?;
    let product =
        i128::from(magnitude) * i128::from(POW_QUARTER_Q32[quarter.rem_euclid(4) as usize]);
    let shift = 24 - quarter.div_euclid(4);
    let result = if shift >= 128 {
        0
    } else {
        (product + (1i128 << (shift - 1))) >> shift
    };
    narrow(if value < 0 { -result } else { result })
}
pub(crate) fn mul(value: i64, gain: i64) -> Result<i64, DecodeError> {
    narrow((i128::from(value) * i128::from(gain)) >> 40)
}
pub(crate) fn requant(
    quant: &[i16],
    spectrum: &mut [i64],
    sf: &[u8],
    h: Header,
    g: Granule,
) -> Result<(), DecodeError> {
    let pre = [
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 3, 3, 3, 2, 0,
    ];
    for i in 0..64 {
        let Some(b) = spectral::band(h, g, i)? else {
            break;
        };
        let emphasis = if b.window.is_none() && g.pre {
            pre[b.band]
        } else {
            0
        };
        let sub = b.window.map_or(0, |w| g.subgain[w]);
        let quarter = i16::from(g.gain)
            - 210
            - 8 * i16::from(sub)
            - 2 * (1 + i16::from(g.scale)) * (i16::from(sf[b.sf]) + emphasis);
        for at in b.start..b.end {
            spectrum[at] = inverse_quant(quant[at], quarter)?;
        }
    }
    Ok(())
}
pub(crate) fn stereo(
    spectrum: &mut [i64],
    quant: &[i16],
    sf: &[u8],
    limits: &[u8],
    h: Header,
    g: [Granule; 2],
) -> Result<(), DecodeError> {
    if h.channels != 2 || h.extension == 0 {
        return Ok(());
    }
    if g[0].block != g[1].block || g[0].mixed != g[1].mixed {
        return Err(DecodeError::Malformed);
    }
    let (left, right) = spectrum.split_at_mut(576);
    let mut bound = [if g[1].mixed { 3usize } else { 0 }; 4];
    bound[3] = 0;
    for index in 0..64 {
        let Some(b) = spectral::band(h, g[1], index)? else {
            break;
        };
        if quant[576 + b.start..576 + b.end].iter().any(|&v| v != 0) {
            bound[b.window.unwrap_or(3)] = b.band + 1;
        }
    }
    for index in 0..64 {
        let Some(b) = spectral::band(h, g[1], index)? else {
            break;
        };
        let allowed = b.band >= bound[b.window.unwrap_or(3)]
            && (b.window.is_some() || g[1].block != 2 || bound[..3].iter().all(|&n| n <= 3));
        // An implicit final band inherits the previous intensity position only
        // if that previous band belongs to the intensity-coded zero part.
        // A normal scalefactor below the boundary is not an intensity position.
        let slot = if b.window.is_some() && b.band == 12 && bound[b.window.unwrap_or(3)] <= 11 {
            b.sf - 3
        } else if b.window.is_none() && b.band == 21 && bound[3] <= 20 {
            20
        } else {
            b.sf
        };
        let position = sf[64 + slot];
        let intensity = h.extension & 1 != 0 && allowed && position != limits[slot];
        if intensity {
            let (kl, kr) = if h.version == 3 {
                let l = *IS_LEFT_Q40
                    .get(usize::from(position))
                    .ok_or(DecodeError::Malformed)?;
                (l, (1i64 << 40) - l)
            } else {
                let attenuation = if position % 2 == 1 {
                    position + 1
                } else {
                    position
                };
                let quarter =
                    -i16::from(attenuation) / (if g[1].compress & 1 == 0 { 2 } else { 1 });
                let gain = ((i128::from(POW_QUARTER_Q32[quarter.rem_euclid(4) as usize]) << 8)
                    >> (-quarter.div_euclid(4))) as i64;
                if position % 2 == 1 {
                    (gain, 1i64 << 40)
                } else {
                    (1i64 << 40, gain)
                }
            };
            for at in b.start..b.end {
                right[at] = mul(left[at], kr)?;
                left[at] = mul(left[at], kl)?;
            }
        } else if h.extension & 2 != 0 {
            for at in b.start..b.end {
                let l = left[at];
                let r = right[at];
                left[at] = mul(
                    l.checked_add(r).ok_or(DecodeError::Malformed)?,
                    INV_SQRT2_Q40[0],
                )?;
                right[at] = mul(
                    l.checked_sub(r).ok_or(DecodeError::Malformed)?,
                    INV_SQRT2_Q40[0],
                )?;
            }
        }
    }
    Ok(())
}
pub(crate) fn reorder(
    spectrum: &mut [i64],
    work: &mut [i64],
    h: Header,
    g: Granule,
) -> Result<(), DecodeError> {
    if g.block != 2 {
        return Ok(());
    }
    work[..576].copy_from_slice(&spectrum[..576]);
    let (_, short) = spectral::bands(h.rate)?;
    for i in 0..64 {
        let Some(b) = spectral::band(h, g, i)? else {
            break;
        };
        if let Some(window) = b.window {
            for offset in 0..b.end - b.start {
                spectrum[3 * (usize::from(short[b.band]) + offset) + window] =
                    work[b.start + offset];
            }
        }
    }
    Ok(())
}
pub(crate) fn alias(spectrum: &mut [i64], h: Header, g: Granule) -> Result<(), DecodeError> {
    let subbands = if g.block != 2 {
        32
    } else if !g.mixed {
        0
    } else if h.rate == 8000 {
        4
    } else {
        2
    };
    for sb in 1..subbands {
        for i in 0..8 {
            let a = 18 * sb - 1 - i;
            let b = 18 * sb + i;
            let left = spectrum[a];
            let right = spectrum[b];
            spectrum[a] = mul(left, ALIAS_CS_Q40[i])?
                .checked_sub(mul(right, ALIAS_CA_Q40[i])?)
                .ok_or(DecodeError::Malformed)?;
            spectrum[b] = mul(right, ALIAS_CS_Q40[i])?
                .checked_add(mul(left, ALIAS_CA_Q40[i])?)
                .ok_or(DecodeError::Malformed)?;
        }
    }
    Ok(())
}
/// One subband's 18-point IMDCT for long, start and stop blocks. The kernel
/// rows satisfy x[i] = -x[17 - i] and x[18 + i] = x[35 - i] exactly (also in
/// IMDCT_18_Q40), so only rows 9..27 are evaluated.
fn imdct_long(x: &[i64; 18], window: &[i64; 36], time: &mut [i64; 36]) -> Result<(), DecodeError> {
    let mut half = [0i64; 18];
    for (r, out) in half.iter_mut().enumerate() {
        let start = 18 * (9 + r);
        let Some(row) = IMDCT_18_Q40.get(start..start + 18) else {
            return Err(DecodeError::Malformed);
        };
        let mut sum = 0i128;
        for (&v, &c) in x.iter().zip(row) {
            sum += i128::from(v) * i128::from(c);
        }
        *out = round40(sum)?;
    }
    for (i, t) in time.iter_mut().enumerate() {
        let sum = match i {
            0..=8 => half[8 - i].checked_neg().ok_or(DecodeError::Malformed)?,
            9..=26 => half[i - 9],
            _ => half[44 - i],
        };
        *t = mul(sum, window[i])?;
    }
    Ok(())
}
fn imdct_short(x: &[i64; 18], time: &mut [i64; 36]) -> Result<(), DecodeError> {
    for w in 0..3 {
        for i in 0..12 {
            let sum: i128 = (0..6)
                .map(|k| i128::from(x[3 * k + w]) * i128::from(IMDCT_6_Q40[6 * i + k]))
                .sum();
            let at = 6 + 6 * w + i;
            time[at] = time[at]
                .checked_add(mul(round40(sum)?, WINDOW_SHORT_Q40[i])?)
                .ok_or(DecodeError::Malformed)?;
        }
    }
    Ok(())
}
pub(crate) fn hybrid(
    spectrum: &[i64],
    overlap: &mut [i64],
    output: &mut [i64],
    h: Header,
    g: Granule,
) -> Result<(), DecodeError> {
    for sb in 0..32 {
        let block = if g.mixed && sb < (if h.rate == 8000 { 4 } else { 2 }) {
            0
        } else {
            g.block
        };
        let x: &[i64; 18] = spectrum[18 * sb..18 * sb + 18]
            .try_into()
            .map_err(|_| DecodeError::Malformed)?;
        let mut time = [0i64; 36];
        // Subbands above the coded bandwidth are all zero: the IMDCT of zero
        // is zero, only the previous overlap remains.
        if x.iter().any(|&v| v != 0) {
            match block {
                0 => imdct_long(x, &WINDOW_LONG_Q40, &mut time)?,
                1 => imdct_long(x, &WINDOW_START_Q40, &mut time)?,
                2 => imdct_short(x, &mut time)?,
                3 => imdct_long(x, &WINDOW_STOP_Q40, &mut time)?,
                _ => return Err(DecodeError::Malformed),
            }
        } else if block > 3 {
            return Err(DecodeError::Malformed);
        }
        for i in 0..18 {
            let value = time[i]
                .checked_add(overlap[18 * sb + i])
                .ok_or(DecodeError::Malformed)?;
            output[18 * sb + i] = if sb % 2 == 1 && i % 2 == 1 {
                value.checked_neg().ok_or(DecodeError::Malformed)?
            } else {
                value
            };
            overlap[18 * sb + i] = time[18 + i];
        }
    }
    Ok(())
}
/// C[j][k] = cos(j(2k + 1)π/64), the 32-point DCT kernel, read from the rows
/// of SYNTH_N_Q40 (N[i][k] = cos((16 + i)(2k + 1)π/64) = C[16 + i] for i < 16
/// and -C[i - 48] for i >= 48). No other table and no float at run time.
static DCT32_Q40: [[i64; 16]; 32] = {
    let mut c = [[0i64; 16]; 32];
    let mut j = 0;
    while j < 32 {
        let mut k = 0;
        while k < 16 {
            c[j][k] = if j >= 16 {
                SYNTH_N_Q40[32 * (j - 16) + k]
            } else {
                -SYNTH_N_Q40[32 * (j + 48) + k]
            };
            k += 1;
        }
        j += 1;
    }
    c
};
/// One output sample: 16 window products, each exact in `i128`.
fn window_sum(state: &[i64], j: usize) -> i128 {
    let mut sum = 0i128;
    for i in 0..16 {
        let at = 128 * (i / 2) + (if i % 2 == 0 { 0 } else { 96 }) + j;
        sum += i128::from(state[at]) * i128::from(SYNTH_D_Q16[32 * i + j]);
    }
    sum
}
pub(crate) fn synth(
    hybrid: &[i64],
    state: &mut [i64],
    pcm: &mut [i32],
    channel: usize,
    channels: usize,
    output: crate::Output,
    clipped: &mut u64,
) -> Result<(), DecodeError> {
    // 2^-56: the window sum is Q40 × Q16. Exact power of two.
    const SCALE: f32 = 1.0 / 72_057_594_037_927_936.0;
    for time in 0..18 {
        // Matrixing V[i] = sum N[i][k] x[k] through S = DCT-32 of x:
        // V[i] = S[i + 16] (i < 16), 0 (i = 16), -S[48 - i] (16 < i < 48),
        // -S[i - 48] (i >= 48). C[j][31 - k] = (-1)^j C[j][k] halves the
        // products of S.
        let mut even = [0i64; 16];
        let mut odd = [0i64; 16];
        for k in 0..16 {
            let a = hybrid[18 * k + time];
            let b = hybrid[18 * (31 - k) + time];
            even[k] = a.checked_add(b).ok_or(DecodeError::Malformed)?;
            odd[k] = a.checked_sub(b).ok_or(DecodeError::Malformed)?;
        }
        let mut s = [0i64; 32];
        for (j, (out, row)) in s.iter_mut().zip(&DCT32_Q40).enumerate() {
            let source = if j % 2 == 0 { &even } else { &odd };
            let mut sum = 0i128;
            for k in 0..16 {
                sum += i128::from(source[k]) * i128::from(row[k]);
            }
            *out = round40(sum)?;
        }
        state.copy_within(..960, 64);
        for i in 0..64 {
            state[i] = match i {
                0..=15 => s[i + 16],
                16 => 0,
                17..=47 => s[48 - i].checked_neg().ok_or(DecodeError::Malformed)?,
                _ => s[i - 48].checked_neg().ok_or(DecodeError::Malformed)?,
            };
        }
        let state: &[i64] = state;
        for j in 0..32 {
            let value = window_sum(state, j);
            pcm[(time * 32 + j) * channels + channel] = match output {
                crate::Output::Int24 => {
                    let rounded = ((value >> 16) + (1i128 << 16)) >> 17;
                    if !(-8388608..=8388607).contains(&rounded) {
                        *clipped += 1;
                    }
                    rounded.clamp(-8388608, 8388607) as i32
                }
                // The only float operations: one correctly rounded conversion
                // of the exact integer sum and an exact power-of-two scale.
                crate::Output::Float32 => ((value as f32) * SCALE).to_bits() as i32,
            };
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec;
    #[test]
    fn lsf_implicit_highest_intensity_band_uses_zero_not_previous_position() {
        let h = Header::parse(&[0xff, 0xf3, 0x80, 0x50]).unwrap_or_else(|e| panic!("{e:?}"));
        let g = Granule {
            compress: 86,
            ..Granule::default()
        };
        let mut spectrum = vec![1i64 << 40; 1152];
        spectrum[576..].fill(0);
        let mut quant = vec![0; 1152];
        quant[576 + 521] = 1;
        let mut sf = vec![0; 128];
        sf[64 + 20] = 1;
        let mut limits = vec![1; 64];
        limits[21] = 255;
        assert_eq!(
            stereo(&mut spectrum, &quant, &sf, &limits, h, [g; 2]),
            Ok(())
        );
        // 22.05kHz long band20 is [464,522); final band21 is implicit.
        assert_eq!(spectrum[576 + 521], 0);
        assert_eq!(spectrum[576 + 522], 1i64 << 40);
    }
    #[test]
    fn inverse_quantization_matches_independent_equation_across_valid_gain_extremes() {
        for quarter in -512..=45 {
            for q in [-8206i16, -8191, -16, -1, 0, 1, 16, 8191, 8206] {
                let expected = f64::from(q).signum()
                    * f64::from(q).abs().powf(4.0 / 3.0)
                    * 2f64.powf(f64::from(quarter) / 4.0);
                // Q40 in i64 holds 2^23 times full scale (+138 dBFS); larger
                // syntactically valid values are rejected, not wrapped.
                if expected.abs() >= 2f64.powi(23) {
                    assert_eq!(inverse_quant(q, quarter), Err(DecodeError::Malformed));
                    continue;
                }
                let actual = inverse_quant(q, quarter).unwrap_or_else(|e| panic!("{e:?}")) as f64
                    / 2f64.powi(40);
                assert!(
                    (actual - expected).abs() <= expected.abs() * 2e-10 + 2f64.powi(-40),
                    "q{q} quarter{quarter}"
                );
            }
        }
        assert_eq!(inverse_quant(8207, 0), Err(DecodeError::Malformed));
        assert_eq!(inverse_quant(1, 46), Err(DecodeError::Malformed));
    }
    fn window(block: u8, i: usize) -> f64 {
        let sin = |n: usize, j: usize| (std::f64::consts::PI * (j as f64 + 0.5) / n as f64).sin();
        match block {
            0 => sin(36, i),
            1 => match i {
                0..=17 => sin(36, i),
                18..=23 => 1.0,
                24..=29 => sin(12, i - 18),
                _ => 0.0,
            },
            3 => match i {
                0..=5 => 0.0,
                6..=11 => sin(12, i - 6),
                12..=17 => 1.0,
                _ => sin(36, i),
            },
            _ => sin(12, i),
        }
    }
    #[test]
    fn hybrid_long_start_short_mixed_stop_overlap_and_frequency_inversion() {
        let h = Header::parse(&[0xff, 0xe3, 0x48, 0xc0]).unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(h.rate, 8000);
        let mut overlap = vec![0; 576];
        let mut expected_overlap = vec![0.0; 576];
        let mut actual = vec![0; 576];
        for (frame, (block, mixed)) in [
            (0, false),
            (1, false),
            (2, false),
            (2, true),
            (3, true),
            (0, false),
        ]
        .into_iter()
        .enumerate()
        {
            let g = Granule {
                block,
                mixed,
                ..Granule::default()
            };
            let spectrum: std::vec::Vec<i64> = (0..576)
                .map(|i| ((i * 17 + frame * 11) % 37) as i64 * (1 << 24) - (18 << 24))
                .collect();
            assert_eq!(hybrid(&spectrum, &mut overlap, &mut actual, h, g), Ok(()));
            for sb in 0..32 {
                let selected = if mixed && sb < 4 { 0 } else { block };
                let mut time = [0.0; 36];
                if selected == 2 {
                    for w in 0..3 {
                        for i in 0..12 {
                            let sum = (0..6)
                                .map(|k| {
                                    spectrum[sb * 18 + k * 3 + w] as f64 / 2f64.powi(40)
                                        * (std::f64::consts::PI / 6.0
                                            * (i as f64 + 0.5 + 3.0)
                                            * (k as f64 + 0.5))
                                            .cos()
                                })
                                .sum::<f64>();
                            time[6 + 6 * w + i] += sum * window(2, i);
                        }
                    }
                } else {
                    for (i, value) in time.iter_mut().enumerate() {
                        *value = (0..18)
                            .map(|k| {
                                spectrum[sb * 18 + k] as f64 / 2f64.powi(40)
                                    * (std::f64::consts::PI / 18.0
                                        * (i as f64 + 0.5 + 9.0)
                                        * (k as f64 + 0.5))
                                        .cos()
                            })
                            .sum::<f64>()
                            * window(selected, i);
                    }
                }
                for i in 0..18 {
                    let at = sb * 18 + i;
                    let expected = (time[i] + expected_overlap[at])
                        * if sb % 2 == 1 && i % 2 == 1 { -1.0 } else { 1.0 };
                    assert!((actual[at] as f64 / 2f64.powi(40) - expected).abs() < 3e-10);
                    expected_overlap[at] = time[18 + i];
                }
            }
        }
    }
    #[test]
    fn polyphase_shift_register_and_window_match_independent_float_matrix() {
        let mut state = vec![0; 1024];
        let mut expected_state = vec![0.0; 1024];
        let mut pcm = vec![0; 1152];
        for frame in 0..3 {
            let input: std::vec::Vec<i64> = (0..576)
                .map(|i| (((i * 29 + frame * 11) % 31) as i64 - 15) * (1 << 24))
                .collect();
            assert_eq!(
                synth(
                    &input,
                    &mut state,
                    &mut pcm,
                    1,
                    2,
                    crate::Output::Int24,
                    &mut 0
                ),
                Ok(())
            );
            for t in 0..18 {
                expected_state.rotate_right(64);
                for (i, value) in expected_state[..64].iter_mut().enumerate() {
                    *value = (0..32)
                        .map(|k| {
                            input[k * 18 + t] as f64 / 2f64.powi(40)
                                * (((16 + i) * (2 * k + 1)) as f64 * std::f64::consts::PI / 64.0)
                                    .cos()
                        })
                        .sum();
                }
                let mut u = vec![0.0; 512];
                for i in 0..8 {
                    for j in 0..32 {
                        u[i * 64 + j] = expected_state[i * 128 + j];
                        u[i * 64 + 32 + j] = expected_state[i * 128 + 96 + j];
                    }
                }
                for j in 0..32 {
                    let expected = (0..16)
                        .map(|i| u[32 * i + j] * f64::from(SYNTH_D_Q16[32 * i + j]) / 65536.0)
                        .sum::<f64>();
                    assert!(
                        (f64::from(pcm[(32 * t + j) * 2 + 1]) / 8388608.0 - expected).abs()
                            < 1.2e-7
                    );
                    assert_eq!(pcm[(32 * t + j) * 2], 0);
                }
            }
        }
    }
    #[test]
    fn beyond_full_scale_is_clipped_and_counted_or_kept_as_float() {
        // A constant subband-0 input gives a steady output after the window
        // has filled; scale it to about 1.5 times full scale.
        let input: std::vec::Vec<i64> = (0..576)
            .map(|i| if i < 18 { 3i64 << 40 } else { 0 })
            .collect();
        let (mut int_state, mut float_state) = (vec![0; 1024], vec![0; 1024]);
        let (mut int_pcm, mut float_pcm) = (vec![0; 576], vec![0; 576]);
        let (mut clipped, mut none) = (0, 0);
        for _ in 0..3 {
            let int = synth(
                &input,
                &mut int_state,
                &mut int_pcm,
                0,
                1,
                crate::Output::Int24,
                &mut clipped,
            );
            let float = synth(
                &input,
                &mut float_state,
                &mut float_pcm,
                0,
                1,
                crate::Output::Float32,
                &mut none,
            );
            assert_eq!((int, float), (Ok(()), Ok(())));
        }
        assert_eq!(none, 0);
        let floats: std::vec::Vec<f32> = float_pcm
            .iter()
            .map(|&w| f32::from_bits(w as u32))
            .collect();
        let over = floats.iter().filter(|v| v.abs() >= 1.0).count() as u64;
        assert!(over > 0 && clipped >= over);
        for (&f, &i) in floats.iter().zip(&int_pcm) {
            if f.abs() < 1.0 - 1.0 / 8388608.0 {
                assert!((f64::from(f) * 8388608.0 - f64::from(i)).abs() <= 0.5 + 1e-6);
            } else {
                assert_eq!(i, if f > 0.0 { 8388607 } else { -8388608 });
            }
        }
    }
}
