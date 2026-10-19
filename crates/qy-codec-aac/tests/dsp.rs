//! Independent floating-point equations are test-only, never production code.
use qy_codec_aac::dsp::{imdct, imdct_fast, inverse_quant, synthesize};
use qy_core::DecodeError;
fn bessel(x: f64) -> f64 {
    let (mut total, mut term) = (1.0, 1.0);
    for k in 1..100 {
        term *= (x / (2 * k) as f64).powi(2);
        total += term;
    }
    total
}
fn windows(n: usize, kbd: bool) -> Vec<f64> {
    if !kbd {
        return (0..n)
            .map(|i| (std::f64::consts::PI * (i as f64 + 0.5) / (2 * n) as f64).sin())
            .collect();
    }
    let alpha = if n == 128 { 6.0 } else { 4.0 };
    let kernel: Vec<_> = (0..=n)
        .map(|i| {
            bessel(
                std::f64::consts::PI
                    * alpha
                    * (1.0 - (2.0 * i as f64 / n as f64 - 1.0).powi(2))
                        .max(0.0)
                        .sqrt(),
            )
        })
        .collect();
    let total: f64 = kernel.iter().sum();
    let mut acc = 0.0;
    kernel[..n]
        .iter()
        .map(|x| {
            acc += x;
            (acc / total).sqrt()
        })
        .collect()
}
fn transform(spectrum: &[i128]) -> Vec<f64> {
    let n = spectrum.len();
    let active: Vec<_> = spectrum
        .iter()
        .enumerate()
        .filter(|(_, v)| **v != 0)
        .collect();
    (0..2 * n)
        .map(|i| {
            active
                .iter()
                .map(|&(k, &v)| {
                    v as f64 / 65536.0
                        * (std::f64::consts::PI / n as f64
                            * (i as f64 + 0.5 + n as f64 / 2.0)
                            * (k as f64 + 0.5))
                            .cos()
                })
                .sum::<f64>()
                / n as f64
        })
        .collect()
}
#[test]
fn inverse_quant_matches_independent_power_equation_over_the_sf_range() {
    for sf in 0..=255 {
        for q in [-8191, -1000, -16, -1, 0, 1, 16, 1000, 8191] {
            let got = inverse_quant(q, sf).unwrap_or_else(|e| panic!("{e:?}")) as f64 / 65536.0;
            let expected = f64::from(q).signum()
                * f64::from(q).abs().powf(4.0 / 3.0)
                * 2f64.powf((f64::from(sf) - 100.0) / 4.0);
            assert!(
                (got - expected).abs() <= expected.abs() * 2e-10 + 1.0 / 65536.0,
                "q={q} sf={sf}: {got} vs {expected}"
            );
        }
    }
    assert_eq!(inverse_quant(8192, 100), Err(DecodeError::Malformed));
    assert_eq!(inverse_quant(0, 256), Err(DecodeError::Malformed));
    assert_eq!(inverse_quant(0, 257), Err(DecodeError::Malformed));
}
#[test]
fn long_and_short_imdct_match_independent_cosine_sum() {
    for n in [128, 1024] {
        let mut spectrum = vec![0; n];
        for (bin, value) in [(0, 123456), (1, -50000), (n / 2, 32767), (n - 1, -32123)] {
            spectrum[bin] = value * 65536;
        }
        let expected = transform(&spectrum);
        let mut time = vec![0; 2 * n];
        assert_eq!(imdct(&spectrum, &mut time), Ok(()));
        let mut fast = vec![0; 2 * n];
        assert_eq!(
            imdct_fast(&spectrum, &mut fast, &mut vec![0; 4 * n]),
            Ok(())
        );
        for (a, b) in time.iter().zip(&fast) {
            assert!((a - b).abs() <= 8, "n={n}: {a} vs {b}");
        }
        for (actual, expected) in time.iter().zip(expected) {
            assert!((*actual as f64 / 65536.0 - expected).abs() < 0.0001);
        }
    }
}
#[test]
fn both_window_shapes_all_sequences_overlap_reset_and_interleaved_output() {
    let (mut previous, mut overlap, mut reference_overlap) = (None, vec![0; 1024], vec![0.0; 1024]);
    let mut time = vec![0; 2048];
    let mut short = vec![0; 256];
    let mut pcm = vec![7; 2048];
    for (frame, (seq, shape)) in [
        (0, true),
        (1, false),
        (2, true),
        (2, false),
        (3, true),
        (0, false),
    ]
    .into_iter()
    .enumerate()
    {
        let mut spectrum = vec![0i128; 1024];
        let n = if seq == 2 { 128 } else { 1024 };
        for w in 0..1024 / n {
            for (bin, value) in [(0, 100_000i128), (1, -30_000), (n - 1, 12_345)] {
                spectrum[w * n + bin] = (value + frame as i128 * 333 + w as i128 * 101) * 65536;
            }
        }
        let left_shape = previous.unwrap_or(shape);
        let long_left = windows(1024, left_shape);
        let long_right = windows(1024, shape);
        let short_left = windows(128, left_shape);
        let short_right = windows(128, shape);
        let mut want = vec![0.0; 2048];
        if seq == 2 {
            for w in 0..8 {
                let y = transform(&spectrum[w * 128..(w + 1) * 128]);
                for i in 0..256 {
                    let win = if i < 128 {
                        if w == 0 {
                            short_left[i]
                        } else {
                            short_right[i]
                        }
                    } else {
                        short_right[255 - i]
                    };
                    want[448 + w * 128 + i] += y[i] * win;
                }
            }
        } else {
            want = transform(&spectrum);
            for (i, value) in want.iter_mut().enumerate() {
                let win = match (seq, i) {
                    (0 | 1, 0..=1023) => long_left[i],
                    (0 | 3, 1024..=2047) => long_right[2047 - i],
                    (1, 1024..=1471) | (3, 576..=1023) => 1.0,
                    (1, 1472..=1599) => short_right[1599 - i],
                    (3, 448..=575) => short_left[i - 448],
                    _ => 0.0,
                };
                *value *= win;
            }
        }
        assert_eq!(
            synthesize(
                &spectrum,
                &mut overlap,
                &mut time,
                &mut short,
                &mut vec![0; 4096],
                &mut pcm,
                1,
                2,
                seq,
                shape,
                previous
            ),
            Ok(())
        );
        for i in 0..1024 {
            assert_eq!(pcm[2 * i], 7);
            let expected = ((want[i] + reference_overlap[i]) * 256.0)
                .round()
                .clamp(-8_388_608.0, 8_388_607.0) as i32;
            assert!(
                (pcm[2 * i + 1] - expected).abs() <= 1,
                "frame {frame}, sample {i}"
            );
            reference_overlap[i] = want[i + 1024];
        }
        previous = Some(shape);
    }
}
