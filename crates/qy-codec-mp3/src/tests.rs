use crate::{
    bits::Bits,
    header::{Header, crc16},
    huffman,
    side::Side,
    tables::*,
};
use qy_core::DecodeError;
use std::{vec, vec::Vec};
fn packed(code: u32, n: u8) -> Vec<u8> {
    (0..usize::from(n).div_ceil(8))
        .map(|i| ((u64::from(code) << (32 - n)) >> (24 - 8 * i)) as u8)
        .collect()
}
#[test]
fn every_normative_codeword_and_bit_truncation() {
    let books: [(u8, &[(u32, u8)]); 17] = [
        (1, &CODES_1),
        (2, &CODES_2),
        (3, &CODES_3),
        (5, &CODES_5),
        (6, &CODES_6),
        (7, &CODES_7),
        (8, &CODES_8),
        (9, &CODES_9),
        (10, &CODES_10),
        (11, &CODES_11),
        (12, &CODES_12),
        (13, &CODES_13),
        (15, &CODES_15),
        (16, &CODES_16),
        (24, &CODES_24),
        (32, &CODES_32),
        (33, &CODES_33),
    ];
    let mut count = 0;
    for (book, codes) in books {
        for (index, &(code, n)) in codes.iter().enumerate() {
            let bytes = packed(code, n);
            assert_eq!(huffman::symbol(&mut Bits::new(&bytes), book), Ok(index));
            for prefix in 0..n {
                let mut bits =
                    Bits::range(&bytes, 0, usize::from(prefix)).unwrap_or_else(|e| panic!("{e:?}"));
                assert_eq!(
                    huffman::symbol(&mut bits, book),
                    Err(DecodeError::Truncated)
                );
            }
            count += 1;
        }
    }
    assert_eq!(count, 1410);
}
#[test]
fn independent_magnitudes_linbits_sign_order_and_count1() {
    // Table1: (1,1)=000, signs +,- -> 00001.
    assert_eq!(huffman::pair(&mut Bits::new(&[8]), 1), Ok([1, -1]));
    // Table24: (15,15)=0011; 13-bit linbits8191 then negative sign,
    // and 13-bit zero then positive sign -> (-8206,15).
    let value = (3u32 << 28) | (8191 << 15) | (1 << 14);
    assert_eq!(
        huffman::pair(&mut Bits::new(&value.to_be_bytes()), 31),
        Ok([-8206, 15])
    );
    assert_eq!(
        huffman::quad(&mut Bits::new(&[0b0000_1010]), 33),
        Ok([-1, 1, -1, 1])
    );
    assert_eq!(huffman::pair(&mut Bits::new(&[]), 0), Ok([0, 0]));
    assert_eq!(
        huffman::symbol(&mut Bits::new(&[]), 4),
        Err(DecodeError::Malformed)
    );
}
#[test]
fn all_versions_modes_rates_and_crc_are_checked() {
    assert_eq!(crc16(0xffff, b"123456789"), 0xaee7);
    for version in [0u8, 2, 3] {
        for rate in 0..3 {
            for mode in 0..4 {
                let b = [0xff, 0xe3 | (version << 3), 0x90 | (rate << 2), mode << 6];
                let h = Header::parse(&b).unwrap_or_else(|e| panic!("{e:?}"));
                assert_eq!(h.channels, if mode == 3 { 1 } else { 2 });
                assert_eq!(h.format().map(|f| f.sample_rate()), Ok(h.rate));
                let mut frame = vec![0; h.frame_bytes];
                frame[..4].copy_from_slice(&b);
                let side = Side::parse(&frame, h).unwrap_or_else(|e| panic!("{e:?}"));
                assert_eq!(side.back, 0);
                assert!(side.granules.iter().all(|g| g.length == 0));
                frame[1] &= !1;
                let h = Header::parse(&frame).unwrap_or_else(|e| panic!("{e:?}"));
                let expected = crc16(crc16(0xffff, &frame[2..4]), &frame[6..6 + h.side_bytes]);
                frame[4..6].copy_from_slice(&expected.to_be_bytes());
                assert!(Side::parse(&frame, h).is_ok());
                frame[6] ^= 1;
                assert!(matches!(
                    Side::parse(&frame, h),
                    Err(DecodeError::Malformed)
                ));
            }
        }
    }
    for n in 0..4 {
        assert_eq!(
            Header::parse(&[0xff, 0xfb, 0x90, 0][..n]),
            Err(DecodeError::Truncated)
        );
    }
    assert_eq!(
        Header::parse(&[0xff, 0xfb, 0, 0]),
        Err(DecodeError::Unsupported)
    );
    assert_eq!(
        Header::parse(&[0xff, 0xfb, 0xfc, 0]),
        Err(DecodeError::Malformed)
    );
}
#[test]
fn seek_fallback_to_a_full_decode_is_exact() {
    use crate::{Buffers, FrameDecoder, Mp3Decoder};
    use std::boxed::Box;
    fn leak<T: Default + Clone>(n: usize) -> &'static mut [T] {
        Box::leak(vec![T::default(); n].into_boxed_slice())
    }
    fn make(preroll: Option<u64>) -> Mp3Decoder {
        let audio = FrameDecoder::new(Buffers {
            pcm: leak(2304),
            quant: leak(1152),
            spectrum: leak(1152),
            overlap: leak(1152),
            hybrid: leak(1152),
            work: leak(576),
            polyphase: leak(2048),
            reservoir: leak(2048),
            scalefactors: leak(128),
            intensity_limits: leak(64),
        })
        .unwrap_or_else(|e| panic!("{e:?}"));
        let mut d = Mp3Decoder::new(audio, 2048).unwrap_or_else(|e| panic!("{e:?}"));
        d.preroll_override = preroll;
        d
    }
    let source = include_bytes!("../tests/fixtures/mp3_2ch_44100_gapless.mp3");
    // With no preroll the fallback is actually taken: a jump back to the
    // first audio frame is requested.
    {
        use qy_core::{Decoder, Status};
        let mut d = make(Some(0));
        let mut start = 0;
        let mut requested = None;
        let mut seeked = false;
        loop {
            let p = d
                .decode(&source[start..], true)
                .unwrap_or_else(|e| panic!("{e:?}"));
            start += p.consumed;
            if let Some(to) = d.seek_request() {
                requested = Some(to);
                break;
            }
            match p.status {
                Status::Frames(_) if !seeked => {
                    seeked = true;
                    let to = d.seek(4000).unwrap_or_else(|e| panic!("{e:?}"));
                    assert_eq!(to, d.audio_start);
                    start = to as usize;
                }
                Status::Frames(n) => d.release(n),
                Status::End => break,
                _ => {}
            }
        }
        assert_eq!(requested, Some(d.audio_start));
    }
    // No preroll: the frames before the target are never decoded, so every
    // seek beyond the first frames must take the full-decode fallback.
    for preroll in [Some(0), Some(1), None] {
        assert_eq!(
            qy_testkit::check_seek(|| make(preroll), source, &[0, 1, 1152, 3000, 4000, 9000]),
            Ok(qy_testkit::SeekSupport::Supported),
            "{preroll:?}"
        );
    }
}
