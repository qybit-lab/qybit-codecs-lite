#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

pub fn chunk(tag: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut out = tag.to_vec();
    out.extend_from_slice(&(body.len() as u32).to_be_bytes());
    out.extend_from_slice(body);
    if !body.len().is_multiple_of(2) {
        out.push(0);
    }
    out
}

pub fn form(chunks: &[Vec<u8>]) -> Vec<u8> {
    let mut body = b"AIFC".to_vec();
    for c in chunks {
        body.extend_from_slice(c);
    }
    chunk(b"FORM", &body)
}

pub fn comm(tag: &[u8; 4], bits: u16, channels: u16, frames: u32, name: &[u8]) -> Vec<u8> {
    let mut body = channels.to_be_bytes().to_vec();
    body.extend_from_slice(&frames.to_be_bytes());
    body.extend_from_slice(&bits.to_be_bytes());
    body.extend_from_slice(&[0x40, 0x0E, 0xAC, 0x44, 0, 0, 0, 0, 0, 0]); // 44100
    body.extend_from_slice(tag);
    body.push(name.len() as u8);
    body.extend_from_slice(name);
    if !(name.len() + 1).is_multiple_of(2) {
        body.push(0);
    }
    chunk(b"COMM", &body)
}

pub fn fver() -> Vec<u8> {
    chunk(b"FVER", &0xA280_5140u32.to_be_bytes())
}

pub fn sound(payload: &[u8], offset: u32, tail: usize) -> Vec<u8> {
    let mut body = offset.to_be_bytes().to_vec();
    body.extend_from_slice(&17u32.to_be_bytes()); // alignment hint is not a sample count
    body.extend(std::iter::repeat_n(0x91, offset as usize));
    body.extend_from_slice(payload);
    body.extend(std::iter::repeat_n(0x61, tail));
    chunk(b"SSND", &body)
}

pub fn fixture(tag: &[u8; 4], channels: u16) -> (Vec<u8>, Vec<i32>) {
    // Expected words are derived directly from independently chosen signed
    // integers / IEEE encodings. No production conversion functions are used.
    let mut payload = Vec::new();
    let mut expected = Vec::new();
    let bits = match tag {
        b"fl32" => 32,
        b"fl64" => 64,
        _ => 16,
    };
    for frame in 0..19 {
        for channel in 0..channels {
            let i = (frame + channel as usize) % 9;
            match tag {
                b"fl32" => {
                    let word = [
                        0, 0x80000000, 0x3f800000, 0xbf800000, 1, 0x7f800000, 0xff800000,
                        0x7fc12345, 0x7f812345,
                    ][i];
                    payload.extend_from_slice(&u32::to_be_bytes(word));
                    expected.push(word as i32);
                }
                b"fl64" => {
                    let word = [
                        0,
                        0x8000000000000000,
                        0x3ff0000000000000,
                        0xbff0000000000000,
                        1,
                        0x7ff0000000000000,
                        0xfff0000000000000,
                        0x7ff8123456789abc,
                        0x7ff0123456789abc,
                    ][i];
                    payload.extend_from_slice(&u64::to_be_bytes(word));
                    expected.extend([word as u32 as i32, (word >> 32) as u32 as i32]);
                }
                _ => {
                    let sample = [i16::MIN, i16::MAX, 0, -1, 1, -256, 256, -10001, 10001][i];
                    payload.extend_from_slice(&if tag == b"sowt" {
                        sample.to_le_bytes()
                    } else {
                        sample.to_be_bytes()
                    });
                    expected.push(i32::from(sample));
                }
            }
        }
    }
    (
        form(&[
            fver(),
            comm(tag, bits, channels, 19, b"PCM extension"),
            chunk(b"ANNO", &[0x22; 513]),
            sound(&payload, 5, 7),
            chunk(b"NAME", b"tail"),
        ]),
        expected,
    )
}
