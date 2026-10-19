//! Independent f64 verification equations; never used by production decoders.
use crate::{Result, fail};
use serde_json::{Value, json};
use std::{fs, path::Path};
fn u16le(b: &[u8], at: usize) -> Result<u16> {
    let x = b.get(at..at + 2).ok_or_else(|| fail("short WAV field"))?;
    Ok(u16::from_le_bytes([x[0], x[1]]))
}
fn u32le(b: &[u8], at: usize) -> Result<u32> {
    let x = b.get(at..at + 4).ok_or_else(|| fail("short WAV field"))?;
    Ok(u32::from_le_bytes([x[0], x[1], x[2], x[3]]))
}
fn wave(path: &Path) -> Result<(Vec<f64>, usize, u32)> {
    let data = fs::read(path)?;
    wave_bytes(&data)
}
fn wave_bytes(data: &[u8]) -> Result<(Vec<f64>, usize, u32)> {
    if data.get(..4) != Some(b"RIFF") || data.get(8..12) != Some(b"WAVE") {
        return Err(fail("expected RIFF WAVE reference"));
    }
    let (mut at, mut fmt, mut pcm) = (12usize, None, None);
    while at + 8 <= data.len() {
        let size = u32le(data, at + 4)? as usize;
        let end = at
            .checked_add(8)
            .and_then(|v| v.checked_add(size))
            .ok_or_else(|| fail("WAV extent overflow"))?;
        let bytes = data
            .get(at + 8..end)
            .ok_or_else(|| fail("truncated WAV chunk"))?;
        match &data[at..at + 4] {
            b"fmt " => fmt = Some(bytes),
            b"data" => pcm = Some(bytes),
            _ => {}
        }
        at = end + size % 2;
    }
    let fmt = fmt.ok_or_else(|| fail("missing WAV fmt"))?;
    let pcm = pcm.ok_or_else(|| fail("missing WAV data"))?;
    let (mut tag, channels, rate, block, bits) = (
        u16le(fmt, 0)?,
        usize::from(u16le(fmt, 2)?),
        u32le(fmt, 4)?,
        u16le(fmt, 12)?,
        u16le(fmt, 14)?,
    );
    let mut valid = bits;
    if tag == 0xfffe {
        if fmt.len() < 40
            || u16le(fmt, 16)? != 22
            || fmt.get(24..40) != Some(&[1, 0, 0, 0, 0, 0, 16, 0, 128, 0, 0, 170, 0, 56, 155, 113])
        {
            return Err(fail("invalid integer extensible WAV reference"));
        }
        valid = u16le(fmt, 18)?;
        tag = u16le(fmt, 24)?;
    }
    if tag != 1
        || ![16, 24, 32].contains(&bits)
        || valid == 0
        || valid > bits
        || channels == 0
        || rate == 0
        || usize::from(block) != channels * usize::from(bits / 8)
        || !pcm.len().is_multiple_of(usize::from(block))
    {
        return Err(fail("unsupported/misaligned integer reference WAV"));
    }
    let samples = pcm
        .chunks_exact(usize::from(bits / 8))
        .map(|b| {
            let v = match bits {
                16 => i32::from(i16::from_le_bytes([b[0], b[1]])),
                24 => (i32::from(b[0]) | i32::from(b[1]) << 8 | i32::from(b[2]) << 16) << 8 >> 8,
                _ => i32::from_le_bytes([b[0], b[1], b[2], b[3]]),
            };
            f64::from(v >> (bits - valid)) / 2f64.powi(i32::from(valid) - 1)
        })
        .collect();
    Ok((samples, channels, rate))
}
fn fft(values: &mut [(f64, f64)]) {
    let n = values.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            values.swap(i, j);
        }
    }
    let mut width = 2;
    while width <= n {
        for base in (0..n).step_by(width) {
            for k in 0..width / 2 {
                let (sin, cos) = (-2.0 * std::f64::consts::PI * k as f64 / width as f64).sin_cos();
                let a = values[base + k];
                let b = values[base + k + width / 2];
                let t = (cos * b.0 - sin * b.1, sin * b.0 + cos * b.1);
                values[base + k] = (a.0 + t.0, a.1 + t.1);
                values[base + k + width / 2] = (a.0 - t.0, a.1 - t.1);
            }
        }
        width *= 2;
    }
}
fn energy(samples: &[f64], channels: usize, n: usize, bands: &[usize]) -> Result<Vec<Vec<f64>>> {
    let frames = samples.len() / channels;
    if frames < n {
        return Err(fail("too few frames for PNS measurement"));
    }
    let mut out = vec![];
    let mut work = vec![(0.0, 0.0); n];
    for first in (0..=frames - n).step_by(n / 2) {
        let mut row = vec![];
        for ch in 0..channels {
            for (i, v) in work.iter_mut().enumerate() {
                *v = (
                    samples[(first + i) * channels + ch]
                        * (0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / n as f64).cos()),
                    0.0,
                );
            }
            fft(&mut work);
            for b in bands.windows(2) {
                row.push(
                    work[b[0]..b[1]]
                        .iter()
                        .map(|&(re, im)| re * re + im * im)
                        .sum(),
                );
            }
        }
        out.push(row);
    }
    Ok(out)
}
fn db(a: f64, b: f64) -> Result<f64> {
    if (a == 0.0) != (b == 0.0) {
        return Err(fail("one-sided zero energy"));
    }
    Ok(if a == 0.0 {
        0.0
    } else {
        10.0 * (a / b).log10()
    })
}
fn shaped(values: Vec<f64>, width: usize) -> Vec<Vec<f64>> {
    values.chunks(width).map(<[f64]>::to_vec).collect()
}
pub fn check(
    actual: &Path,
    reference: &Path,
    mode: &str,
    delay: usize,
    tail: usize,
) -> Result<Value> {
    let (expected, channels, rate) = wave(reference)?;
    let bytes = fs::read(actual)?;
    if !bytes.len().is_multiple_of(4 * channels) {
        return Err(fail("misaligned actual PCM"));
    }
    let actual: Vec<f64> = bytes
        .chunks_exact(4)
        .map(|b| f64::from(i32::from_le_bytes([b[0], b[1], b[2], b[3]])) / 8388608.0)
        .collect();
    let (frames, actual_frames) = (expected.len() / channels, actual.len() / channels);
    if actual_frames
        != frames
            .checked_add(delay)
            .and_then(|v| v.checked_add(tail))
            .ok_or_else(|| fail("frame count overflow"))?
    {
        return Err(fail(format!(
            "frame counts differ: actual={actual_frames}, reference={frames}, delay={delay}, extra-tail={tail}"
        )));
    }
    let actual = &actual[delay * channels..(delay + frames) * channels];
    let mut report = json!({"frames":frames,"compared_frames":frames,"actual_frames":actual_frames,"channels":channels,"rate":rate,"mode":mode,"explicit_test_delay":delay,"explicit_unreferenced_tail":tail});
    let passed = if mode == "rms" {
        let (mut sums, mut peaks) = (vec![0.0; channels], vec![0f64; channels]);
        for (i, (&a, &b)) in actual.iter().zip(&expected).enumerate() {
            let e = a - b;
            sums[i % channels] += e * e;
            peaks[i % channels] = peaks[i % channels].max(e.abs());
        }
        let rms: Vec<_> = sums.iter().map(|v| (v / frames as f64).sqrt()).collect();
        let passed = frames > 0
            && rms.iter().all(|&v| v < 2f64.powi(-15) / 12f64.sqrt())
            && peaks.iter().all(|&v| v <= 2f64.powi(-14));
        report["rms"] = json!(rms);
        report["peak"] = json!(peaks);
        passed
    } else {
        if rate != 44100 || !["pns1", "pns23"].contains(&mode) {
            return Err(fail("PNS profile requires 44.1kHz and pns1/pns23 mode"));
        }
        let long = [
            0, 4, 8, 12, 16, 20, 24, 28, 32, 36, 40, 48, 56, 64, 72, 80, 88, 96, 108, 120, 132,
            144, 160, 176, 196, 216, 240, 264, 292, 320, 352, 384, 416, 448, 480, 512, 544, 576,
            608, 640, 672, 704, 736, 768, 800, 832, 864, 896, 928, 1024,
        ];
        let short = [0, 4, 8, 12, 16, 20, 28, 36, 44, 56, 68, 80, 96, 112, 128];
        let (n, bands) = if mode == "pns1" {
            (2048, &long[..])
        } else {
            (256, &short[..])
        };
        let (a, b) = (
            energy(actual, channels, n, bands)?,
            energy(&expected, channels, n, bands)?,
        );
        let width = channels * (bands.len() - 1);
        let mut mean_db = vec![];
        let mut std_db = vec![];
        for i in 0..width {
            let am = a.iter().map(|v| v[i]).sum::<f64>() / a.len() as f64;
            let bm = b.iter().map(|v| v[i]).sum::<f64>() / b.len() as f64;
            let sd = |rows: &[Vec<f64>], mean: f64| {
                (rows.iter().map(|v| (v[i] - mean).powi(2)).sum::<f64>() / rows.len() as f64).sqrt()
            };
            mean_db.push(db(am, bm)?);
            std_db.push(db(sd(&a, am), sd(&b, bm))?);
        }
        let mut passed =
            mean_db.iter().all(|v| v.abs() <= 0.4) && std_db.iter().all(|v| v.abs() <= 0.8);
        report["mean_energy_db"] = json!(shaped(mean_db, bands.len() - 1));
        report["std_energy_db"] = json!(shaped(std_db, bands.len() - 1));
        if mode == "pns23" {
            let blocks = frames / 64;
            let (mut five, mut ten) = (vec![0usize; channels], vec![0usize; channels]);
            for block in 0..blocks {
                for ch in 0..channels {
                    let ae = (0..64)
                        .map(|i| actual[(block * 64 + i) * channels + ch].powi(2))
                        .sum();
                    let be = (0..64)
                        .map(|i| expected[(block * 64 + i) * channels + ch].powi(2))
                        .sum();
                    let d = db(ae, be)?.abs();
                    five[ch] += usize::from(d <= 5.0);
                    ten[ch] += usize::from(d <= 10.0);
                }
            }
            let five: Vec<_> = five.iter().map(|&v| v as f64 / blocks as f64).collect();
            let ten: Vec<_> = ten.iter().map(|&v| v as f64 / blocks as f64).collect();
            passed &= five.iter().all(|&v| v >= 0.91) && ten.iter().all(|&v| v >= 0.99);
            report["within_5db"] = json!(five);
            report["within_10db"] = json!(ten);
        }
        passed
    };
    report["passed"] = json!(passed);
    Ok(report)
}
#[cfg(test)]
mod tests {
    use super::*;
    fn reference(bits: u16, extensible: bool, pcm: &[u8]) -> Vec<u8> {
        let mut fmt = vec![];
        fmt.extend((if extensible { 0xfffeu16 } else { 1 }).to_le_bytes());
        fmt.extend(1u16.to_le_bytes());
        fmt.extend(44100u32.to_le_bytes());
        fmt.extend((44100u32 * u32::from(bits / 8)).to_le_bytes());
        fmt.extend((bits / 8).to_le_bytes());
        fmt.extend(bits.to_le_bytes());
        if extensible {
            fmt.extend(22u16.to_le_bytes());
            fmt.extend(24u16.to_le_bytes());
            fmt.extend(0u32.to_le_bytes());
            fmt.extend([1, 0, 0, 0, 0, 0, 16, 0, 128, 0, 0, 170, 0, 56, 155, 113]);
        }
        let mut wav = b"RIFF".to_vec();
        wav.extend((20 + fmt.len() as u32 + pcm.len() as u32).to_le_bytes());
        wav.extend(b"WAVEfmt ");
        wav.extend((fmt.len() as u32).to_le_bytes());
        wav.extend(fmt);
        wav.extend(b"data");
        wav.extend((pcm.len() as u32).to_le_bytes());
        wav.extend(pcm);
        wav
    }
    #[test]
    fn reference_integer_widths_sign_and_left_aligned_valid_bits_are_independent() -> Result<()> {
        for (bits, ext) in [(16u16, false), (24, false), (32, false), (32, true)] {
            let mut pcm = vec![];
            for value in [-32768i32, -1234, 0, 2345, 32767] {
                let word = (value << (bits - 16)).to_le_bytes();
                pcm.extend(&word[..usize::from(bits / 8)]);
            }
            let wav = reference(bits, ext, &pcm);
            let (samples, channels, rate) = wave_bytes(&wav)?;
            assert_eq!((channels, rate), (1, 44100));
            assert_eq!(
                samples,
                [-32768., -1234., 0., 2345., 32767.].map(|v| v / 32768.)
            );
            for end in 0..wav.len() {
                assert!(wave_bytes(&wav[..end]).is_err());
            }
            if ext {
                let mut bad = wav;
                bad[44] = 3; // IEEE float GUID cannot be read as integer PCM.
                assert!(wave_bytes(&bad).is_err());
            }
        }
        Ok(())
    }
    #[test]
    fn fixed_alignment_length_and_strict_error_gates_cannot_be_optimized_away() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("qy-pcm-check-{}", std::process::id()));
        fs::create_dir_all(&dir)?;
        let reference_path = dir.join("reference.wav");
        let actual_path = dir.join("actual.s32le");
        let mut pcm = vec![];
        for value in [0i16, 0, 1000, -2000] {
            pcm.extend(value.to_le_bytes());
        }
        fs::write(&reference_path, reference(16, false, &pcm))?;
        let write = |samples: &[i32]| {
            fs::write(
                &actual_path,
                samples
                    .iter()
                    .flat_map(|v| v.to_le_bytes())
                    .collect::<Vec<_>>(),
            )
        };
        write(&[0, 0, 256000, -512000])?;
        assert_eq!(
            check(&actual_path, &reference_path, "rms", 0, 0)?["passed"],
            true
        );
        write(&[0, 0, 0, 256000, -512000, 0])?;
        assert!(check(&actual_path, &reference_path, "rms", 0, 0).is_err());
        assert_eq!(
            check(&actual_path, &reference_path, "rms", 1, 1)?["passed"],
            true
        );
        assert_eq!(
            check(&actual_path, &reference_path, "rms", 0, 2)?["passed"],
            false
        );
        write(&[0, 0, 257024, -512000])?;
        assert_eq!(
            check(&actual_path, &reference_path, "rms", 0, 0)?["passed"],
            false
        );
        fs::remove_dir_all(dir)?;
        Ok(())
    }
    #[test]
    fn independent_fft_matches_direct_dft_for_nontrivial_complex_input() {
        for n in [8usize, 128, 2048] {
            let mut x: Vec<_> = (0..n)
                .map(|i| ((i as f64 * 0.37).sin(), (i as f64 * 0.11).cos()))
                .collect();
            let input = x.clone();
            fft(&mut x);
            for k in [0, 1, n / 3, n / 2, n - 1] {
                let mut v = (0.0, 0.0);
                for (j, &(re, im)) in input.iter().enumerate() {
                    let (s, c) =
                        (-2.0 * std::f64::consts::PI * (j * k) as f64 / n as f64).sin_cos();
                    v.0 += c * re - s * im;
                    v.1 += s * re + c * im;
                }
                assert!((v.0 - x[k].0).abs() < 1e-8 && (v.1 - x[k].1).abs() < 1e-8);
            }
        }
    }
}
