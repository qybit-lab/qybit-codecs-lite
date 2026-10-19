use qy_codec_aac::config::Config;
use qy_core::DecodeError;
#[test]
fn explicit_frequency_preserves_the_clock_and_disabled_sbr_trailer_is_accepted() {
    assert_eq!(
        Config::parse_asc(&[0x12, 0, 5, 4, 0, 0, 0, 0]),
        Config::new(4, 1)
    );
    let normal = Config::new(4, 2).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(Config::parse_asc(&[0x12, 0x10, 0x56, 0xe5, 0]), Ok(normal));
    assert_eq!(
        Config::parse_asc(&[0x12, 0x10, 0x56, 0xe5, 0x80]),
        Err(DecodeError::Unsupported)
    );
    for frequency in [1u32, 7350, 9390, 9391, 33217, 192000, 0xffffff] {
        // ASC fields 2:5, 15:4, frequency:24, stereo:4, GA flags:3.
        let packed = (2u64 << 35) | (15u64 << 31) | (u64::from(frequency) << 7) | (2u64 << 3);
        let all = packed.to_be_bytes();
        let parsed = Config::parse_asc(&all[3..]).unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(parsed.sample_rate(), Ok(frequency));
        assert_eq!(parsed.format().map(|f| f.sample_rate()), Ok(frequency));
    }
    let low = Config::new(12, 1).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(low.sample_rate(), Ok(7350));
}
