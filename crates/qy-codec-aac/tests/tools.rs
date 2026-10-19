use qy_codec_aac::{
    config::Config,
    noiseless::{BAND_WORK, Ics, TnsFilter},
    tools,
};
use qy_codec_mp4::bits::Bits;
fn info() -> Ics {
    let cfg = Config::new(4, 2).unwrap_or_else(|e| panic!("{e:?}"));
    Ics::parse(&mut Bits::new(&[0, 0x40]), cfg).unwrap_or_else(|e| panic!("{e:?}"))
}
#[test]
fn pns_has_declared_energy_repeatable_reset_and_correlated_pair_scaling() {
    let ics = info();
    let mut books = vec![0; 2 * BAND_WORK];
    books[0] = 13;
    books[BAND_WORK] = 13;
    let mut scales = vec![0; 2 * BAND_WORK];
    for gain in [32, 100, 180] {
        scales[0] = gain;
        let mut a = vec![0; 1024];
        let mut b = vec![0; 1024];
        assert_eq!(tools::pns(&mut a, ics, &books, &scales, &mut 17), Ok(()));
        assert_eq!(tools::pns(&mut b, ics, &books, &scales, &mut 17), Ok(()));
        assert_eq!(a, b);
        let energy: f64 = a[..4].iter().map(|&v| (v as f64 / 65536.0).powi(2)).sum();
        let target = 2f64.powf(f64::from(gain) / 2.0);
        assert!((energy / target - 1.0).abs() < 1e-5);
    }
    scales[0] = 100;
    scales[BAND_WORK] = 104;
    let mut pair = vec![0; 2048];
    let mut mask = vec![0; BAND_WORK];
    mask[0] = 1;
    assert_eq!(
        tools::stereo(&mut pair, ics, &books, &scales, &mask, 1, &mut 17),
        Ok(())
    );
    for i in 0..4 {
        assert!((pair[1024 + i] - 2 * pair[i]).abs() <= 2);
    }
    assert!(pair[4..1024].iter().all(|x| *x == 0));
}
#[test]
fn mid_side_and_intensity_phase_follow_the_independent_equations() {
    let mut books = vec![1; 2 * BAND_WORK];
    let mut scales = vec![0; 2 * BAND_WORK];
    let mut mask = vec![0; BAND_WORK];
    mask[0] = 1;
    let mut pair = vec![0; 2048];
    pair[..4].fill(10 * 65536);
    pair[1024..1028].fill(3 * 65536);
    assert_eq!(
        tools::stereo(&mut pair, info(), &books, &scales, &mask, 1, &mut 17),
        Ok(())
    );
    assert_eq!(&pair[..4], &[13 * 65536; 4]);
    assert_eq!(&pair[1024..1028], &[7 * 65536; 4]);
    for book in [14, 15] {
        for mode in [0, 1, 2] {
            books[BAND_WORK] = book;
            scales[BAND_WORK] = 4;
            pair[..4].fill(8 * 65536);
            pair[1024..1028].fill(0);
            assert_eq!(
                tools::stereo(&mut pair, info(), &books, &scales, &mask, mode, &mut 17),
                Ok(())
            );
            let sign = if (book == 15) != (mode == 1) { 1 } else { -1 };
            assert_eq!(&pair[1024..1028], &[sign * 4 * 65536; 4]);
        }
    }
}
#[test]
fn tns_lpc_step_up_and_both_directions_match_independent_float_filter() {
    for reverse in [false, true] {
        let mut spectrum = vec![0; 1024];
        let input = [5000.0, 2500.0, -1234.0, 800.0];
        for (actual, value) in spectrum[..4].iter_mut().zip(input) {
            *actual = (value * 65536.0) as i128;
        }
        let mut expected = input;
        let k1 = (std::f64::consts::PI / 7.0).sin();
        let k2 = (-std::f64::consts::PI / 9.0).sin();
        let a = [0.0, k1 + k2 * k1, k2];
        for n in 0..4 {
            let at = if reverse { 3 - n } else { n };
            for (j, coefficient) in a.iter().enumerate().take(2.min(n) + 1).skip(1) {
                let before = if reverse { at + j } else { at - j };
                expected[at] -= coefficient * expected[before];
            }
        }
        let mut coefficients = [0; 12];
        coefficients[0] = 1;
        coefficients[1] = -1;
        let filter = TnsFilter {
            window: 0,
            start: 0,
            end: 4,
            order: 2,
            reverse,
            resolution: 3,
            coefficients,
        };
        assert_eq!(tools::tns(&mut spectrum, info(), &[filter]), Ok(()));
        for (actual, expected) in spectrum.iter().zip(expected) {
            assert!((*actual as f64 / 65536.0 - expected).abs() < 0.001);
        }
    }
}
