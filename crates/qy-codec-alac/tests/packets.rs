#![allow(clippy::unwrap_used, clippy::expect_used)]
use qy_codec_alac::{AlacPackets, Config};
use qy_codec_mp4::Packets;
use qy_core::DecodeError;
fn decoder(frames: usize, channels: usize) -> AlacPackets {
    AlacPackets::new(
        Box::leak(vec![0; frames * channels].into_boxed_slice()),
        Box::leak(vec![0; frames * channels].into_boxed_slice()),
    )
    .unwrap()
}
fn cookie(frames: u32, ch: u8, bits: u8, rate: u32) -> Vec<u8> {
    let mut b = frames.to_be_bytes().to_vec();
    b.extend([0, bits, 40, 10, 14, ch, 0, 255]);
    b.extend([0; 8]);
    b.extend(rate.to_be_bytes());
    b
}
struct Write {
    b: Vec<u8>,
    at: usize,
}
impl Write {
    fn new() -> Self {
        Self { b: vec![], at: 0 }
    }
    fn put(&mut self, v: u64, n: u32) {
        for i in (0..n).rev() {
            if self.at.is_multiple_of(8) {
                self.b.push(0)
            }
            let last = self.b.len() - 1;
            self.b[last] |= (((v >> i) & 1) as u8) << (7 - self.at % 8);
            self.at += 1;
        }
    }
}
#[test]
fn independent_escape_packets_preserve_20_and_32_bit_extremes() {
    for depth in [16, 20, 24, 32] {
        for channels in [1, 2] {
            let values = [-(1i64 << (depth - 1)), (1i64 << (depth - 1)) - 1, 0, -1, 1];
            let mut w = Write::new();
            w.put(u64::from(channels == 2), 3);
            w.put(0, 4);
            w.put(0, 12);
            w.put(1, 1);
            w.put(0, 2);
            w.put(1, 1);
            w.put(values.len() as u64, 32);
            let mut expected = vec![];
            for v in values {
                for _ in 0..channels {
                    w.put(v as u64, depth);
                    expected.push(v as i32)
                }
            }
            w.put(7, 3);
            let mut d = decoder(8, channels);
            d.configure_cookie(&cookie(8, channels as u8, depth as u8, 192000))
                .unwrap();
            assert_eq!(d.decode_packet(&w.b), Ok(values.len()));
            assert_eq!(d.pcm(), expected);
            d.release(1);
            assert_eq!(d.pcm(), &expected[channels..]);
            d.release(usize::MAX);
            assert!(d.pcm().is_empty());
            for n in 0..w.b.len() {
                assert!(d.decode_packet(&w.b[..n]).is_err());
                assert!(d.pcm().is_empty());
            }
        }
    }
}
#[test]
fn independent_zero_run_packet_and_resource_rejections() {
    let mut w = Write::new();
    w.put(0, 3);
    w.put(0, 4);
    w.put(0, 12);
    w.put(1, 1);
    w.put(0, 2);
    w.put(0, 1);
    w.put(4, 32);
    w.put(0, 8);
    w.put(0, 8);
    w.put(0, 4);
    w.put(9, 4);
    w.put(4, 3);
    w.put(0, 5);
    // First residual=0, history=10; a run of three: k=4, quotient=0,remainder=4.
    w.put(0, 1);
    w.put(0, 1);
    w.put(4, 4);
    w.put(7, 3);
    let mut d = decoder(4, 1);
    d.configure_cookie(&cookie(4, 1, 20, 44100)).unwrap();
    assert_eq!(d.decode_packet(&w.b), Ok(4));
    assert_eq!(d.pcm(), [0; 4]);
    assert_eq!(
        d.configure_cookie(&cookie(5, 1, 20, 44100)),
        Err(DecodeError::CapacityExceeded)
    );
    assert_eq!(
        Config::parse(&cookie(4, 3, 16, 44100)).unwrap_err(),
        DecodeError::Unsupported
    );
}

#[test]
fn optional_channel_layout_cookie_is_validated_not_ignored() {
    for channels in [1, 2] {
        let mut b = cookie(4, channels, 24, 44100);
        b.extend(24u32.to_be_bytes());
        b.extend(b"chan");
        b.extend([0; 4]);
        let tag = ((99 + u32::from(channels)) << 16) | u32::from(channels);
        b.extend(tag.to_be_bytes());
        b.extend([0; 8]);
        assert_eq!(Config::parse(&b).unwrap().channels, channels);
        for n in 24..48 {
            if n != 24 {
                assert!(Config::parse(&b[..n]).is_err(), "length {n}");
            }
        }
        b[39] ^= 1;
        assert_eq!(Config::parse(&b).unwrap_err(), DecodeError::Unsupported);
        b[39] ^= 1;
        b[47] = 1;
        assert_eq!(Config::parse(&b).unwrap_err(), DecodeError::Malformed);
    }
}

#[test]
fn independent_compressed_packets_cover_shifted_low_bits_matrix_and_integrators() {
    // Escape-coded residuals are legal regardless of adaptive Rice k. Choosing
    // nonzero first residuals avoids zero-run side syntax in these four samples.
    for depth in [16u32, 20, 24, 32] {
        for shift in [0, 8, 16].into_iter().filter(|&s| s < depth) {
            for channels in [1usize, 2] {
                for mode in [0, 1] {
                    for order in [0, 31] {
                        let d = depth - shift;
                        let s = 1i64 << (d - 2);
                        let t = 1i64 << (d - 3);
                        let planes = [[s, -s, s - 1, -s + 1], [t, -t, t + 1, -t - 1]];
                        let width = d + u32::from(channels == 2);
                        let modulus = 1i64 << width;
                        let centered = |x: i64| (x + modulus / 2).rem_euclid(modulus) - modulus / 2;
                        let mut w = Write::new();
                        w.put(u64::from(channels == 2), 3);
                        w.put(0, 4);
                        w.put(0, 12);
                        w.put(1, 1);
                        w.put(u64::from(shift / 8), 2);
                        w.put(0, 1);
                        w.put(4, 32);
                        w.put(1, 8); // stereo matrix denominator 2^1
                        w.put(u64::from(channels == 2), 8);
                        for _ in 0..channels {
                            w.put(mode, 4);
                            w.put(9, 4);
                            w.put(4, 3);
                            w.put(order, 5);
                            for _ in 0..order {
                                w.put(0, 16);
                            }
                        }
                        let low = |i: usize, ch: usize| {
                            ((i * 71 + ch * 29) as u64) & ((1u64 << shift) - 1)
                        };
                        for i in 0..4 {
                            for ch in 0..channels {
                                w.put(low(i, ch), shift);
                            }
                        }
                        for plane in planes.iter().take(channels) {
                            let mut residual = *plane;
                            for _ in 0..(mode + u64::from(order == 31)) {
                                for i in (1..4).rev() {
                                    residual[i] = centered(residual[i] - residual[i - 1]);
                                }
                            }
                            for x in residual {
                                let mapped = if x >= 0 {
                                    2 * x as u64
                                } else {
                                    (-2 * x - 1) as u64
                                };
                                w.put(0x1ff, 9);
                                w.put(mapped, width);
                            }
                        }
                        w.put(7, 3);
                        let mut expected = vec![];
                        for (i, &u) in planes[0].iter().enumerate().take(4) {
                            let v = planes[1][i];
                            let left = if channels == 2 { u + v - (v >> 1) } else { u };
                            expected.push(((left << shift) | low(i, 0) as i64) as i32);
                            if channels == 2 {
                                expected.push((((left - v) << shift) | low(i, 1) as i64) as i32);
                            }
                        }
                        let mut decoder = decoder(4, channels);
                        decoder
                            .configure_cookie(&cookie(4, channels as u8, depth as u8, 96000))
                            .unwrap();
                        assert_eq!(
                            decoder.decode_packet(&w.b),
                            Ok(4),
                            "depth={depth} shift={shift} channels={channels} mode={mode} order={order}"
                        );
                        assert_eq!(
                            decoder.pcm(),
                            expected,
                            "depth={depth} shift={shift} channels={channels} mode={mode} order={order}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn hand_calculated_adaptive_lpc_includes_zero_quantization() {
    for (quant, coefficient, last) in [(0, 1, 1011), (1, 2, 1010)] {
        let mut w = Write::new();
        for (value, width) in [
            (0, 3),
            (0, 4),
            (0, 12),
            (1, 1),
            (0, 2),
            (0, 1),
            (4, 32),
            (0, 8),
            (0, 8),
            (0, 4),
            (quant, 4),
            (4, 3),
            (1, 5),
            (coefficient, 16),
        ] {
            w.put(value, width);
        }
        // r=[1000,10,3,-5]; warm-up gives 1000,1010. At sample 2 the
        // coefficient increases by one; sample 3 therefore distinguishes the
        // adaptive predictor from a fixed-coefficient implementation.
        for mapped in [2000, 20, 6, 9] {
            w.put(0x1ff, 9);
            w.put(mapped, 20);
        }
        w.put(7, 3);
        let mut decoder = decoder(4, 1);
        decoder.configure_cookie(&cookie(4, 1, 20, 44100)).unwrap();
        assert_eq!(decoder.decode_packet(&w.b), Ok(4));
        assert_eq!(decoder.pcm(), [1000, 1010, 1013, last]);
    }
}
