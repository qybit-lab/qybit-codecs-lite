//! Xing/Info + LAME metadata. ReplayGain is never applied.
use crate::header::Header;
use qy_core::DecodeError;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Gapless {
    pub encoder_delay: u16,
    pub encoder_padding: u16,
    pub audio_frames: u32,
}
#[derive(Debug, Clone, Copy)]
pub(crate) struct Xing {
    pub frames: Option<u32>,
    pub bytes: Option<u32>,
    pub gapless: Option<Gapless>,
}
pub fn id3_length(bytes: &[u8]) -> Result<u32, DecodeError> {
    let h = bytes.get(..10).ok_or(DecodeError::Truncated)?;
    if h.get(..3) != Some(b"ID3")
        || h[3] == 255
        || h[4] == 255
        || h[6..10].iter().any(|b| b & 128 != 0)
    {
        return Err(DecodeError::Malformed);
    }
    let mut n = 0;
    for &b in &h[6..10] {
        n = (n << 7) | u32::from(b);
    }
    Ok(n + 10 + if h[3] == 4 && h[5] & 16 != 0 { 10 } else { 0 })
}
fn word(bytes: &[u8], at: usize) -> Result<u32, DecodeError> {
    let b = bytes.get(at..at + 4).ok_or(DecodeError::Malformed)?;
    Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}
fn crc_byte(mut crc: u16, byte: u8) -> u16 {
    crc ^= u16::from(byte);
    for _ in 0..8 {
        crc = (crc >> 1) ^ if crc & 1 != 0 { 0xa001 } else { 0 };
    }
    crc
}
pub(crate) fn xing(frame: &[u8], h: Header) -> Result<Option<Xing>, DecodeError> {
    // The original encoder's tag offset excludes the optional MPEG CRC bytes.
    let at = 4 + h.side_bytes;
    if !matches!(frame.get(at..at + 4), Some(b"Xing" | b"Info")) {
        return Ok(None);
    }
    let side_start = 4 + usize::from(h.crc) * 2;
    if frame
        .get(side_start..at)
        .ok_or(DecodeError::Malformed)?
        .iter()
        .any(|&b| b != 0)
    {
        return Err(DecodeError::Malformed);
    }
    let flags = word(frame, at + 4)?;
    if flags & !15 != 0 {
        return Err(DecodeError::Unsupported);
    }
    let mut pos = at + 8;
    let mut frames = None;
    let mut bytes = None;
    if flags & 1 != 0 {
        frames = Some(word(frame, pos)?);
        pos += 4;
    }
    if flags & 2 != 0 {
        bytes = Some(word(frame, pos)?);
        pos += 4;
    }
    if flags & 4 != 0 {
        pos += 100;
    }
    if flags & 8 != 0 {
        pos += 4;
    }
    if pos > frame.len()
        || frames == Some(0)
        || bytes.is_some_and(|n| u64::from(n) < frame.len() as u64)
    {
        return Err(DecodeError::Malformed);
    }
    let mut gapless = None;
    let maker = frame.get(pos..pos + 4);
    if matches!(maker, Some(b"LAME" | b"Lavc" | b"Lavf")) {
        let tag = frame.get(pos..pos + 36).ok_or(DecodeError::Malformed)?;
        if tag[9] >> 4 != 0 {
            return Err(DecodeError::Unsupported);
        }
        let expected = u16::from_be_bytes([tag[34], tag[35]]);
        let mut crc = 0;
        for &b in &frame[..pos + 34] {
            crc = crc_byte(crc, b);
        }
        if crc != expected {
            // FFmpeg 6.1's muxer uses a fixed 190-byte CRC span even in mono.
            // Encoder source: mp3enc.c:465, a zero-filled temporary tag field.
            // This explicit variant is accepted only for its Lavc/Lavf marker.
            if !matches!(maker, Some(b"Lavc" | b"Lavf")) {
                return Err(DecodeError::Malformed);
            }
            crc = 0;
            for i in 0..190 {
                let byte = if (pos + 34..pos + 36).contains(&i) {
                    0
                } else {
                    frame.get(i).copied().unwrap_or(0)
                };
                crc = crc_byte(crc, byte);
            }
            if crc != expected {
                return Err(DecodeError::Malformed);
            }
        }
        let delay = (u16::from(tag[21]) << 4) | u16::from(tag[22] >> 4);
        let padding = (u16::from(tag[22] & 15) << 8) | u16::from(tag[23]);
        // Muxers can reserve a LAME-shaped extension for other encoders, e.g.
        // libshine, without knowing their delay. An all-zero pair is unknown,
        // not a request to apply our 529-sample decoder compensation.
        if delay == 0 && padding == 0 {
            return Ok(Some(Xing {
                frames,
                bytes,
                gapless: None,
            }));
        }
        let count = frames.ok_or(DecodeError::Unsupported)?;
        // padding < 529 (e.g. 0 after an FFmpeg stream copy): the declared end
        // lies after the last decodable sample. The stream decodes up to that
        // sample and reports the shortfall; no tail is synthesized.
        if u64::from(count) * (h.frames() as u64) < u64::from(delay) + u64::from(padding) {
            return Err(DecodeError::Malformed);
        }
        gapless = Some(Gapless {
            encoder_delay: delay,
            encoder_padding: padding,
            audio_frames: count,
        });
    }
    Ok(Some(Xing {
        frames,
        bytes,
        gapless,
    }))
}
