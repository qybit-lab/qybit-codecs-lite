//! ISO/IEC 11172-3 §2.4.2 and Sieler/Sperschneider Issue1.2 §4.2.2.
use qy_core::{ChannelLayout, DecodeError, SourceFormat};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Header {
    pub version: u8,
    pub rate: u32,
    pub channels: usize,
    pub frame_bytes: usize,
    pub side_bytes: usize,
    pub crc: bool,
    pub mode: u8,
    pub extension: u8,
}
impl Header {
    pub(crate) fn check_crc(self, frame: &[u8]) -> Result<(), DecodeError> {
        if self.crc {
            let code = frame.get(4..6).ok_or(DecodeError::Truncated)?;
            let header = frame.get(2..4).ok_or(DecodeError::Truncated)?;
            let side = frame
                .get(6..6 + self.side_bytes)
                .ok_or(DecodeError::Truncated)?;
            if crc16(crc16(0xffff, header), side) != u16::from_be_bytes([code[0], code[1]]) {
                return Err(DecodeError::Malformed);
            }
        }
        Ok(())
    }
    pub fn parse(bytes: &[u8]) -> Result<Self, DecodeError> {
        let b = bytes.get(..4).ok_or(DecodeError::Truncated)?;
        if b[0] != 255 || b[1] & 0xe0 != 0xe0 {
            return Err(DecodeError::Malformed);
        }
        let version = (b[1] >> 3) & 3;
        if version == 1 {
            return Err(DecodeError::Malformed);
        }
        if (b[1] >> 1) & 3 != 1 {
            return Err(DecodeError::Unsupported);
        }
        let index = b[2] >> 4;
        let frequency = (b[2] >> 2) & 3;
        if index == 15 || frequency == 3 || b[3] & 3 == 2 {
            return Err(DecodeError::Malformed);
        }
        if index == 0 || b[3] & 3 != 0 {
            return Err(DecodeError::Unsupported);
        }
        let rates = [44100, 48000, 32000];
        let rate = rates[frequency as usize]
            >> match version {
                3 => 0,
                2 => 1,
                _ => 2,
            };
        let bitrates = if version == 3 {
            [
                0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 0,
            ]
        } else {
            [
                0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160, 0,
            ]
        };
        let frame_bytes = ((if version == 3 { 144000 } else { 72000 }) * bitrates[index as usize]
            / rate
            + u32::from((b[2] >> 1) & 1)) as usize;
        let mode = b[3] >> 6;
        let channels = if mode == 3 { 1 } else { 2 };
        let side_bytes = match (version == 3, channels) {
            (true, 1) => 17,
            (true, _) => 32,
            (false, 1) => 9,
            _ => 17,
        };
        let crc = b[1] & 1 == 0;
        if frame_bytes < 4 + usize::from(crc) * 2 + side_bytes {
            return Err(DecodeError::Malformed);
        }
        Ok(Self {
            version,
            rate,
            channels,
            frame_bytes,
            side_bytes,
            crc,
            mode,
            extension: if mode == 1 { (b[3] >> 4) & 3 } else { 0 },
        })
    }
    pub fn frames(self) -> usize {
        if self.version == 3 { 1152 } else { 576 }
    }
    pub fn format(self) -> Result<SourceFormat, DecodeError> {
        SourceFormat::with_layout(
            self.rate,
            if self.channels == 1 {
                ChannelLayout::MONO
            } else {
                ChannelLayout::STEREO
            },
            24,
        )
        .map(SourceFormat::lossy)
        .map_err(|_| DecodeError::Unsupported)
    }
    pub fn same_format(self, other: Self) -> bool {
        self.version == other.version && self.rate == other.rate && self.channels == other.channels
    }
}
pub(crate) fn crc16(mut crc: u16, bytes: &[u8]) -> u16 {
    for &byte in bytes {
        for bit in (0..8).rev() {
            let feedback = ((crc >> 15) as u8) ^ ((byte >> bit) & 1);
            crc <<= 1;
            if feedback != 0 {
                crc ^= 0x8005;
            }
        }
    }
    crc
}
