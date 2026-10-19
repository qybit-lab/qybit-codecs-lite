use crate::{
    config::{AdtsHeader, Config},
    huffman,
    tables::*,
};
use qy_codec_mp4::bits::Bits;
use qy_core::DecodeError;
use std::{vec, vec::Vec};
fn config(index: u8, channels: u8) -> Config {
    Config::new(index, channels).unwrap_or_else(|e| panic!("{e:?}"))
}
struct Writer {
    bytes: Vec<u8>,
    bit: usize,
}
#[test]
fn intensity_mask_modes_codebooks_and_grouped_short_packets_follow_iso_phase() {
    use crate::{AacPackets, AdtsDecoder, Buffers};
    fn leak<T: Default + Clone>(n: usize) -> &'static mut [T] {
        std::boxed::Box::leak(vec![T::default(); n].into_boxed_slice())
    }
    fn audio() -> AacPackets {
        AacPackets::new(Buffers {
            pcm: leak(2048),
            quant: leak(2048),
            spectrum: leak(2048),
            overlap: leak(2048),
            time: leak(2048),
            short: leak(256),
            fft: leak(4096),
            books: leak(1024),
            scales: leak(1024),
            filters: leak(16),
            mask: leak(512),
        })
        .unwrap_or_else(|e| panic!("{e:?}"))
    }
    let mut streams = vec![];
    // ISO14496-3:2009 subpart4 §4.6.8.2.3, printed p168:
    // invert_intensity is affected ONLY by an explicit mask (mode1), not mode2.
    // Short grouping covers eight singles, one group, and mixed group lengths.
    for grouping in [None, Some(0u32), Some(127), Some(0b1101001)] {
        let short = grouping.is_some();
        let sequence = if short { 2 } else { 0 };
        let mut lengths = vec![1usize];
        if let Some(bits) = grouping {
            for i in (0..7).rev() {
                if bits & (1 << i) != 0 {
                    *lengths.last_mut().unwrap_or_else(|| panic!("group")) += 1;
                } else {
                    lengths.push(1);
                }
            }
        }
        for book in [14u32, 15] {
            for mode in 0..=2u32 {
                for selected in [false, true] {
                    let mut w = Writer::new();
                    w.put(1, 3);
                    w.put(0, 4);
                    w.put(1, 1); // CPE, tag0, common window
                    w.put(0, 1);
                    w.put(sequence, 2);
                    w.put(0, 1);
                    w.put(1, if short { 4 } else { 6 });
                    w.put(grouping.unwrap_or(0), if short { 7 } else { 1 });
                    w.put(mode, 2);
                    let masks: Vec<_> =
                        (0..lengths.len()).map(|g| selected && g % 2 == 0).collect();
                    if mode == 1 {
                        for &flag in &masks {
                            w.put(u32::from(flag), 1);
                        }
                    }
                    for ch in 0..2 {
                        w.put(136, 8); // q=1 -> spectral amplitude512, comfortably away from clipping
                        for _ in &lengths {
                            w.put(if ch == 0 { 1 } else { book }, 4);
                            w.put(1, if short { 3 } else { 5 });
                        }
                        for _ in &lengths {
                            w.put(0, 1);
                        } // sf delta0; right intensity position0
                        w.put(0, 3); // no pulse, TNS, gain control
                        if ch == 0 {
                            for _ in 0..if short { 8 } else { 1 } {
                                let (code, n) = CODES_1[67];
                                w.put(code, n);
                            }
                        }
                    }
                    w.put(7, 3);
                    while !w.bit.is_multiple_of(8) {
                        w.put(0, 1);
                    }
                    let mut d = audio();
                    d.configure(config(4, 2))
                        .unwrap_or_else(|e| panic!("{e:?}"));
                    assert_eq!(d.decode_packet(&w.bytes), Ok(1024));
                    let mut expected = vec![[0.0; 2]; 1024];
                    let n = if short { 128usize } else { 1024 };
                    let mut window = 0;
                    for (g, &len) in lengths.iter().enumerate() {
                        for _ in 0..len {
                            let sign = if (book == 15) ^ (mode == 1 && masks[g]) {
                                1.0
                            } else {
                                -1.0
                            };
                            let base = if short { 448 + 128 * window } else { 0 };
                            for i in 0..2 * n {
                                let at = base + i;
                                if at >= 1024 {
                                    break;
                                }
                                let imdct = 512.0 / n as f64
                                    * (std::f64::consts::PI / n as f64
                                        * (i as f64 + 0.5 + n as f64 / 2.0)
                                        * 0.5)
                                        .cos();
                                let win = (std::f64::consts::PI * (i as f64 + 0.5)
                                    / (2 * n) as f64)
                                    .sin();
                                expected[at][0] += imdct * win * 256.0;
                                expected[at][1] += sign * imdct * win * 256.0;
                            }
                            window += 1;
                        }
                    }
                    assert!(d.pcm().iter().any(|&v| v != 0));
                    for (actual, expected) in d.pcm().chunks_exact(2).zip(expected) {
                        for ch in 0..2 {
                            assert!(
                                (f64::from(actual[ch]) - expected[ch]).abs() < 1.1,
                                "group={grouping:?} book={book} mode={mode} ch={ch}"
                            );
                        }
                    }
                    let size = w.bytes.len() + 7;
                    let mut adts = vec![
                        255,
                        0xf1,
                        0x50,
                        0x80 | ((size >> 11) as u8),
                        (size >> 3) as u8,
                        ((size & 7) << 5) as u8 | 31,
                        0xfc,
                    ];
                    adts.extend(w.bytes);
                    streams.push(adts);
                }
            }
        }
    }
    let refs: Vec<_> = streams.iter().map(Vec::as_slice).collect();
    qy_testkit::check(
        || AdtsDecoder::new(audio(), 8192).unwrap_or_else(|e| panic!("{e:?}")),
        &refs,
    )
    .unwrap_or_else(|e| panic!("{e:?}"));
}
impl Writer {
    fn new() -> Self {
        Self {
            bytes: vec![],
            bit: 0,
        }
    }
    fn put(&mut self, value: u32, count: u8) {
        for i in (0..count).rev() {
            if self.bit.is_multiple_of(8) {
                self.bytes.push(0);
            }
            let n = self.bytes.len() - 1;
            self.bytes[n] |= ((value >> i) as u8 & 1) << (7 - self.bit % 8);
            self.bit += 1;
        }
    }
}
#[test]
fn all_1362_normative_huffman_codewords_and_every_truncated_prefix() {
    let books: [&[(u32, u8)]; 12] = [
        &CODES_0, &CODES_1, &CODES_2, &CODES_3, &CODES_4, &CODES_5, &CODES_6, &CODES_7, &CODES_8,
        &CODES_9, &CODES_10, &CODES_11,
    ];
    let mut total = 0;
    for (book, codes) in books.iter().enumerate() {
        for (index, &(word, n)) in codes.iter().enumerate() {
            let mut w = Writer::new();
            w.put(word, n);
            if book == 0 {
                assert_eq!(
                    huffman::scalefactor(&mut Bits::new(&w.bytes)),
                    Ok(index as i16 - 60)
                );
            } else {
                let (count, radix, offset, signed) = match book {
                    1 | 2 => (4, 3, 1, true),
                    3 | 4 => (4, 3, 0, false),
                    5 | 6 => (2, 9, 4, true),
                    7 | 8 => (2, 8, 0, false),
                    9 | 10 => (2, 13, 0, false),
                    11 => (2, 17, 0, false),
                    _ => unreachable!(),
                };
                let mut expected = [0i16; 4];
                let mut i = index as i16;
                for value in expected[..count].iter_mut().rev() {
                    *value = i % radix - offset;
                    i /= radix;
                }
                if !signed {
                    for (i, value) in expected[..count].iter_mut().enumerate() {
                        if *value != 0 {
                            w.put((i % 2) as u32, 1);
                            if i % 2 != 0 {
                                *value = -*value;
                            }
                        }
                    }
                }
                if book == 11 {
                    for x in expected[..count].iter() {
                        if x.abs() == 16 {
                            w.put(0, 5);
                        }
                    }
                }
                assert_eq!(
                    huffman::spectrum(&mut Bits::new(&w.bytes), book as u8),
                    Ok((expected, count))
                );
            }
            for prefix in 0..n {
                let mut w = Writer::new();
                let pad = (8 - prefix % 8) % 8;
                w.put(0, pad);
                w.put(word >> (n - prefix), prefix);
                let mut bits = Bits::new(&w.bytes);
                assert_eq!(bits.skip(pad as usize), Ok(()));
                if book == 0 {
                    assert_eq!(huffman::scalefactor(&mut bits), Err(DecodeError::Truncated));
                } else {
                    assert_eq!(
                        huffman::spectrum(&mut bits, book as u8),
                        Err(DecodeError::Truncated)
                    );
                }
            }
            total += 1;
        }
    }
    assert_eq!(total, 1362);
}
#[test]
fn independent_known_huffman_words_and_escape_limit() {
    assert_eq!(huffman::scalefactor(&mut Bits::new(&[0])), Ok(0));
    assert_eq!(huffman::spectrum(&mut Bits::new(&[0]), 1), Ok(([0; 4], 4)));
    // Codebook 11: table index 288=(16,16), code 00100; signs 0,1.
    let mut w = Writer::new();
    w.put(4, 5);
    w.put(1, 2);
    // 8191: eight prefix ones, zero separator, twelve one bits.
    w.put(0xff, 8);
    w.put(0, 1);
    w.put(4095, 12);
    w.put(0, 5); // 16: no prefix ones, 0 separator and 0000 remainder
    assert_eq!(
        huffman::spectrum(&mut Bits::new(&w.bytes), 11),
        Ok(([8191, -16, 0, 0], 2))
    );
    let mut bad = Writer::new();
    bad.put(4, 5);
    bad.put(0, 2);
    bad.put(0x1ff, 9);
    assert_eq!(
        huffman::spectrum(&mut Bits::new(&bad.bytes), 11),
        Err(DecodeError::Malformed)
    );
}
#[test]
fn asc_and_adts_validate_profiles_layouts_extents_and_truncation() {
    assert_eq!(Config::parse_asc(&[0x12, 0x10]), Ok(config(4, 2)));
    assert_eq!(Config::parse_asc(&[0x11, 0x88]), Ok(config(3, 1)));
    assert_eq!(
        Config::parse_asc(&[0x12, 0x14]),
        Err(DecodeError::Unsupported)
    );
    assert_eq!(
        Config::parse_asc(&[0x0a, 0x10]),
        Err(DecodeError::Unsupported)
    );
    assert_eq!(
        Config::parse_asc(&[0x12, 0x00]),
        Err(DecodeError::Truncated) // channel_configuration=0 requires its PCE
    );
    for n in 0..2 {
        assert_eq!(
            Config::parse_asc(&[0x12, 0x10][..n]),
            Err(DecodeError::Truncated)
        );
    }
    let header = [0xff, 0xf1, 0x50, 0x80, 0, 0xff, 0xfc];
    let got = AdtsHeader::parse(&header).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(got.frame_bytes, 7);
    assert_eq!(got.config, config(4, 2));
    for n in 0..7 {
        assert_eq!(AdtsHeader::parse(&header[..n]), Err(DecodeError::Truncated));
    }
    let mut bad = header;
    bad[1] &= !1;
    assert_eq!(AdtsHeader::parse(&bad), Err(DecodeError::Unsupported));
    bad = header;
    bad[1] |= 8;
    assert_eq!(AdtsHeader::parse(&bad), Err(DecodeError::Unsupported));
    bad = header;
    bad[6] |= 1;
    assert_eq!(AdtsHeader::parse(&bad), Err(DecodeError::Unsupported));
    bad = header;
    bad[5] &= 31;
    assert_eq!(AdtsHeader::parse(&bad), Err(DecodeError::Malformed));
}

#[test]
fn scalefactor_256_is_rejected_by_the_normative_255_limit() {
    use crate::noiseless::{TnsFilter, parse};
    // 14496-3:2009 4.6.2: sf is 0..255 inclusive. Gain255 plus delta+1
    // is forbidden even though it fits the integer workspace.
    let mut w = Writer::new();
    for (v, n) in [
        (255, 8),
        (0, 1),
        (0, 2),
        (0, 1),
        (1, 6),
        (0, 1),
        (1, 4),
        (1, 5),
        (10, 4),
    ] {
        w.put(v, n);
    }
    assert!(matches!(
        parse(
            &mut Bits::new(&w.bytes),
            config(4, 1),
            None,
            &mut vec![0; 1024],
            &mut vec![0; 512],
            &mut vec![0; 512],
            &mut vec![TnsFilter::default(); 8],
            false
        ),
        Err(DecodeError::Malformed)
    ));
}

#[test]
fn independent_long_ics_sections_pulse_tns_metadata_and_all_truncations() {
    use crate::noiseless::{BAND_WORK, TnsFilter, parse};
    let mut w = Writer::new();
    for (v, n) in [
        (100, 8),
        (0, 1),
        (0, 2),
        (1, 1),
        (1, 6),
        (0, 1),
        (1, 4),
        (1, 5),
        (0, 1), // book 1, section length 1, sf delta 0
        (1, 1),
        (0, 2),
        (0, 6),
        (0, 5),
        (5, 4), // one pulse at bin 0, amplitude 5
        (1, 1),
        (1, 2),
        (0, 1),
        (49, 6),
        (1, 5),
        (1, 1),
        (1, 1),
        (3, 2),
        (0, 1),
        (0, 1),
    ] {
        w.put(v, n);
    }
    let cfg = config(4, 1);
    let (mut quant, mut books, mut scales) =
        (vec![0; 1024], vec![0; BAND_WORK], vec![0; BAND_WORK]);
    let mut filters = [TnsFilter::default(); 8];
    let mut read = |bytes: &[u8]| {
        parse(
            &mut Bits::new(bytes),
            cfg,
            None,
            &mut quant,
            &mut books,
            &mut scales,
            &mut filters,
            false,
        )
    };
    for n in 0..w.bytes.len() {
        assert!(read(&w.bytes[..n]).is_err(), "prefix {n}");
    }
    let got = read(&w.bytes).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(got.ics.sequence, 0);
    assert!(got.ics.shape);
    assert_eq!(quant[0], -5);
    assert!(quant[1..].iter().all(|x| *x == 0));
    assert_eq!(books[0], 1);
    assert_eq!(scales[0], 100);
    assert_eq!(got.filters, 1);
    assert_eq!(filters[0].coefficients[0], -1);
    assert_eq!(
        (filters[0].start, filters[0].end, filters[0].resolution),
        (0, 4, 3)
    );
    assert!(filters[0].reverse);
}

#[test]
fn grouped_short_spectra_deinterleave_by_band_then_window() {
    use crate::noiseless::{BAND_WORK, TnsFilter, parse};
    let mut w = Writer::new();
    for (v, n) in [(100, 8), (0, 1), (2, 2), (0, 1), (2, 4), (0b1011010, 7)] {
        w.put(v, n);
    }
    for _ in 0..4 {
        w.put(1, 4);
        w.put(2, 3);
    }
    for _ in 0..8 {
        w.put(0, 1);
    }
    w.put(0, 3); // pulse/tns/gain-control absent
    let mut expected = vec![0i16; 1024];
    let mut first = 0;
    for length in [2, 3, 2, 1] {
        for band in 0..2 {
            for window in first..first + length {
                let positive = (window + band) % 2 != 0;
                let (word, n) = CODES_1[if positive { 80 } else { 0 }];
                w.put(word, n);
                expected[window * 128 + band * 4..window * 128 + band * 4 + 4].fill(if positive {
                    1
                } else {
                    -1
                });
            }
        }
        first += length;
    }
    let (mut quant, mut books, mut scales) =
        (vec![0; 1024], vec![0; BAND_WORK], vec![0; BAND_WORK]);
    let got = parse(
        &mut Bits::new(&w.bytes),
        config(4, 1),
        None,
        &mut quant,
        &mut books,
        &mut scales,
        &mut [TnsFilter::default(); 8],
        false,
    )
    .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(got.ics.groups, 4);
    assert_eq!(got.ics.lengths, [2, 3, 2, 1, 0, 0, 0, 0]);
    assert_eq!(quant, expected);
}

#[test]
fn zero_length_section_and_reserved_codebook_are_rejected() {
    use crate::noiseless::{BAND_WORK, TnsFilter, parse};
    for (book, len) in [(1, 0), (12, 1)] {
        let mut w = Writer::new();
        for (v, n) in [
            (100, 8),
            (0, 1),
            (0, 2),
            (0, 1),
            (1, 6),
            (0, 1),
            (book, 4),
            (len, 5),
        ] {
            w.put(v, n);
        }
        assert!(matches!(
            parse(
                &mut Bits::new(&w.bytes),
                config(4, 1),
                None,
                &mut vec![0; 1024],
                &mut vec![0; BAND_WORK],
                &mut vec![0; BAND_WORK],
                &mut [TnsFilter::default(); 8],
                false
            ),
            Err(DecodeError::Malformed)
        ));
    }
}
