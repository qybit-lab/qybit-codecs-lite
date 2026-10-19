//! ISO AudioSampleEntry + ES/DecoderConfig/DecoderSpecific descriptors.
use qy_core::DecodeError;
fn descriptor<'a>(bytes: &'a [u8], at: &mut usize) -> Result<(u8, &'a [u8]), DecodeError> {
    let tag = *bytes.get(*at).ok_or(DecodeError::Malformed)?;
    *at += 1;
    let mut size = 0usize;
    for i in 0..4 {
        let b = *bytes.get(*at).ok_or(DecodeError::Malformed)?;
        *at += 1;
        size = (size << 7) | usize::from(b & 127);
        if b & 128 == 0 {
            let end = at.checked_add(size).ok_or(DecodeError::Malformed)?;
            let body = bytes.get(*at..end).ok_or(DecodeError::Malformed)?;
            *at = end;
            return Ok((tag, body));
        }
        if i == 3 {
            return Err(DecodeError::Malformed);
        }
    }
    Err(DecodeError::Malformed)
}
fn specific(bytes: &[u8]) -> Result<&[u8], DecodeError> {
    let mut at = 0;
    let (tag, es) = descriptor(bytes, &mut at)?;
    if tag != 3 || at != bytes.len() {
        return Err(DecodeError::Unsupported);
    }
    let flags = *es.get(2).ok_or(DecodeError::Malformed)?;
    let mut at = 3;
    if flags & 128 != 0 {
        at += 2;
    }
    if flags & 64 != 0 {
        at += 1 + usize::from(*es.get(at).ok_or(DecodeError::Malformed)?);
    }
    if flags & 32 != 0 {
        at += 2;
    }
    let mut found = None;
    let mut decoder_config_seen = false;
    while at < es.len() {
        let (tag, config) = descriptor(es, &mut at)?;
        if tag != 4 {
            continue;
        }
        if decoder_config_seen {
            return Err(DecodeError::Malformed);
        }
        decoder_config_seen = true;
        let h = config.get(..13).ok_or(DecodeError::Malformed)?;
        if h[0] != 0x40 || h[1] & 0xfd != 0x15 {
            return Err(DecodeError::Unsupported);
        }
        let mut p = 13;
        while p < config.len() {
            let (tag, body) = descriptor(config, &mut p)?;
            if tag == 5 {
                if found.is_some() {
                    return Err(DecodeError::Malformed);
                }
                found = Some(body);
            }
        }
    }
    found.ok_or(DecodeError::Malformed)
}
fn extent(bytes: &[u8], at: usize) -> Result<(usize, usize), DecodeError> {
    let h = bytes
        .get(at..at.checked_add(8).ok_or(DecodeError::Malformed)?)
        .ok_or(DecodeError::Malformed)?;
    let short = u32::from_be_bytes([h[0], h[1], h[2], h[3]]);
    let (n, header) = if short == 1 {
        let b = bytes.get(at + 8..at + 16).ok_or(DecodeError::Malformed)?;
        (
            u64::from_be_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]),
            16,
        )
    } else if short == 0 {
        ((bytes.len() - at) as u64, 8)
    } else {
        (u64::from(short), 8)
    };
    if n < header as u64 || n > (bytes.len() - at) as u64 {
        return Err(DecodeError::Malformed);
    }
    Ok((n as usize, header))
}
pub fn audio_specific_config(entry: &[u8]) -> Result<&[u8], DecodeError> {
    let (size, header) = extent(entry, 0)?;
    if entry.get(4..8) != Some(b"mp4a") {
        return Err(DecodeError::Unsupported);
    }
    if size != entry.len() || size < header + 28 {
        return Err(DecodeError::Malformed);
    }
    if entry.get(header + 8..header + 10) != Some(&[0, 0]) {
        return Err(DecodeError::Unsupported);
    }
    let mut at = header + 28;
    let mut found = None;
    while at < entry.len() {
        let (n, h) = extent(entry, at)?;
        if entry.get(at + 4..at + 8) == Some(b"esds") {
            if found.is_some() {
                return Err(DecodeError::Malformed);
            }
            let body = entry.get(at + h..at + n).ok_or(DecodeError::Malformed)?;
            if body.get(..4) != Some(&[0; 4]) {
                return Err(DecodeError::Unsupported);
            }
            found = Some(specific(&body[4..])?);
        }
        at += n;
    }
    found.ok_or(DecodeError::Malformed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec;
    #[test]
    fn duplicate_decoder_config_is_invalid_even_when_first_has_no_asc() {
        let mut body = vec![0, 1, 0, 4, 13, 0x40, 0x15];
        body.extend([0; 11]);
        body.extend([4, 17, 0x40, 0x15]);
        body.extend([0; 11]);
        body.extend([5, 2, 0x12, 0x08]);
        let mut es = vec![3, body.len() as u8];
        es.extend(body);
        assert_eq!(specific(&es), Err(DecodeError::Malformed));
    }
}
