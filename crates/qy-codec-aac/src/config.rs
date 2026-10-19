//! ISO/IEC 14496-3:2009 Part 1 tables 1.15/1.18; Part 4 GA config.
use qy_codec_mp4::bits::Bits;
use qy_core::{ChannelLayout, DecodeError, SourceFormat};
pub const RATES: [u32; 13] = [
    96000, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025, 8000, 7350,
];
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Config {
    pub(crate) rate_index: u8,
    pub(crate) channels: u8,
    frequency: u32,
}
impl Config {
    pub fn new(index: u8, channels: u8) -> Result<Self, DecodeError> {
        let frequency = *RATES
            .get(usize::from(index))
            .ok_or(DecodeError::Unsupported)?;
        Self::from_frequency(frequency, channels)
    }
    pub fn from_frequency(frequency: u32, channels: u8) -> Result<Self, DecodeError> {
        if frequency == 0 || frequency > 0xffffff {
            return Err(DecodeError::Malformed);
        }
        if !matches!(channels, 1 | 2) {
            return Err(DecodeError::Unsupported);
        }
        Ok(Self {
            // Table 4.55: select parsing tables, never change the actual clock.
            rate_index: [
                92017, 75132, 55426, 46009, 37566, 27713, 23004, 18783, 13856, 11502, 9391,
            ]
            .iter()
            .position(|&lower| frequency >= lower)
            .unwrap_or(11) as u8,
            channels,
            frequency,
        })
    }
    pub fn sample_rate(self) -> Result<u32, DecodeError> {
        Ok(self.frequency)
    }
    pub fn channels(self) -> u8 {
        self.channels
    }
    pub fn format(self) -> Result<SourceFormat, DecodeError> {
        let layout = match self.channels {
            1 => ChannelLayout::MONO,
            2 => ChannelLayout::STEREO,
            _ => return Err(DecodeError::Unsupported),
        };
        SourceFormat::with_layout(self.sample_rate()?, layout, 24)
            .map(SourceFormat::lossy)
            .map_err(|_| DecodeError::Unsupported)
    }
    pub fn parse_asc(bytes: &[u8]) -> Result<Self, DecodeError> {
        let mut bits = Bits::new(bytes);
        let object_type = bits.read(5)?;
        if object_type != 2 {
            return Err(DecodeError::Unsupported);
        }
        let index = bits.read(4)? as u8;
        let frequency = if index == 15 {
            bits.read(24)? as u32
        } else {
            *RATES
                .get(usize::from(index))
                .ok_or(DecodeError::Unsupported)?
        };
        let mut channels = bits.read(4)? as u8;
        if bits.read(1)? != 0 {
            return Err(DecodeError::Unsupported);
        } // 960 frame
        if bits.read(1)? != 0 {
            return Err(DecodeError::Unsupported);
        } // core coder dependency
        if bits.read(1)? != 0 {
            return Err(DecodeError::Unsupported);
        }
        if channels == 0 {
            channels = pce(&mut bits, frequency)?;
        }
        if bytes
            .len()
            .saturating_mul(8)
            .saturating_sub(bits.position())
            >= 16
        {
            match bits.read(11)? {
                0 => {} // zero padding
                0x2b7 => {
                    if bits.read(5)? != 5 || bits.read(1)? != 0 {
                        return Err(DecodeError::Unsupported); // no SBR/PS base-only fallback
                    }
                }
                _ => return Err(DecodeError::Unsupported),
            }
        }
        while bits.position() / 8 < bytes.len() {
            if bits.read(1)? != 0 {
                return Err(DecodeError::Unsupported);
            }
        }
        Self::from_frequency(frequency, channels)
    }
}
/// Validated front-only mono/stereo PCE (Part 4 table 4.2). Never infer a
/// multichannel speaker layout or apply a transmitted downmix matrix.
pub(crate) fn pce(bits: &mut Bits<'_>, frequency: u32) -> Result<u8, DecodeError> {
    bits.read(4)?;
    if bits.read(2)? != 1 {
        return Err(DecodeError::Unsupported);
    }
    let index = bits.read(4)? as u8;
    if Config::new(index, 1)?.rate_index != Config::from_frequency(frequency, 1)?.rate_index {
        return Err(DecodeError::Malformed);
    }
    let front = bits.read(4)?;
    let side = bits.read(4)?;
    let back = bits.read(4)?;
    let lfe = bits.read(2)?;
    let associated = bits.read(3)? as usize;
    let coupling = bits.read(4)?;
    if front != 1 || side != 0 || back != 0 || lfe != 0 || coupling != 0 {
        return Err(DecodeError::Unsupported);
    }
    if bits.read(1)? != 0 {
        bits.skip(4)?;
    }
    if bits.read(1)? != 0 {
        bits.skip(4)?;
    }
    if bits.read(1)? != 0 {
        bits.skip(3)?;
    }
    let channels = if bits.read(1)? != 0 { 2 } else { 1 };
    bits.skip(4 + associated * 4)?;
    bits.align()?;
    let comment = bits.read(8)? as usize;
    bits.skip(comment * 8)?;
    Ok(channels)
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AdtsHeader {
    pub config: Config,
    pub frame_bytes: usize,
}
impl AdtsHeader {
    pub fn parse(bytes: &[u8]) -> Result<Self, DecodeError> {
        let h = bytes.get(..7).ok_or(DecodeError::Truncated)?;
        if h[0] != 255 || h[1] & 0xf6 != 0xf0 {
            return Err(DecodeError::Malformed);
        }
        if h[1] & 1 == 0 {
            return Err(DecodeError::Unsupported);
        } // CRC not implemented
        if h[1] & 8 != 0 {
            return Err(DecodeError::Unsupported); // MPEG-2 ADTS is outside this task
        }
        if h[2] >> 6 != 1 {
            return Err(DecodeError::Unsupported);
        }
        let config = Config::new((h[2] >> 2) & 15, ((h[2] & 1) << 2) | (h[3] >> 6))?;
        let frame_bytes =
            (usize::from(h[3] & 3) << 11) | (usize::from(h[4]) << 3) | usize::from(h[5] >> 5);
        if frame_bytes < 7 {
            return Err(DecodeError::Malformed);
        }
        if h[6] & 3 != 0 {
            return Err(DecodeError::Unsupported);
        }
        Ok(Self {
            config,
            frame_bytes,
        })
    }
}
