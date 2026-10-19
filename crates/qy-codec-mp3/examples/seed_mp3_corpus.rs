use std::{fs, path::Path};
fn main() -> std::io::Result<()> {
    let output = std::env::args_os()
        .nth(1)
        .ok_or_else(|| std::io::Error::other("output directory"))?;
    let output = Path::new(&output);
    fs::create_dir_all(output)?;
    for file in fs::read_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures"))? {
        let file = file?;
        if file.path().extension().and_then(|s| s.to_str()) != Some("mp3") {
            continue;
        }
        let mut bytes = vec![37];
        bytes.extend(fs::read(file.path())?);
        fs::write(output.join(file.file_name()), bytes)?;
    }
    for (i, header) in [
        [0xff, 0xfa, 0x90, 0],
        [0xff, 0xf2, 0x40, 0xc0],
        [0xff, 0xe2, 0x40, 0],
    ]
    .into_iter()
    .enumerate()
    {
        let h = qy_codec_mp3::header::Header::parse(&header)
            .map_err(|_| std::io::Error::other("seed header"))?;
        let mut source = vec![0; h.frame_bytes * 2];
        source[..4].copy_from_slice(&header);
        source[h.frame_bytes..h.frame_bytes + 4].copy_from_slice(&header);
        source[4 + h.side_bytes..8 + h.side_bytes].copy_from_slice(b"Xing");
        for at in [0, h.frame_bytes] {
            let mut crc = 0xffffu16;
            for &byte in source[at + 2..at + 4]
                .iter()
                .chain(source[at + 6..at + 6 + h.side_bytes].iter())
            {
                for bit in (0..8).rev() {
                    let top = crc & 0x8000 != 0;
                    crc <<= 1;
                    if top ^ (byte & (1 << bit) != 0) {
                        crc ^= 0x8005;
                    }
                }
            }
            source[at + 4..at + 6].copy_from_slice(&crc.to_be_bytes());
        }
        let mut seed = vec![37];
        seed.extend(source);
        fs::write(output.join(format!("crc-xing-{i}")), &seed)?;
        seed[5] ^= 1;
        fs::write(output.join(format!("crc-xing-{i}-bad")), &seed)?;
    }
    let header = [0xff, 0xfb, 0x90, 0];
    let h = qy_codec_mp3::header::Header::parse(&header)
        .map_err(|_| std::io::Error::other("seed header"))?;
    let mut zero = vec![0; h.frame_bytes];
    zero[..4].copy_from_slice(&header);
    let mut broken = zero.clone();
    for bit in 20..32 {
        broken[4 + bit / 8] |= 1 << (7 - bit % 8);
    }
    for (name, data) in [
        ("complete-frame-bad-bit-budget", broken),
        ("physical-truncated-frame", zero[..zero.len() - 1].to_vec()),
    ] {
        let mut seed = vec![53];
        seed.extend(data);
        fs::write(output.join(name), seed)?;
    }
    // An Info frame with a valid LAME-shaped extension but unknown trimming.
    let at = 4 + h.side_bytes;
    let mut tag = zero.clone();
    tag[at..at + 4].copy_from_slice(b"Info");
    tag[at + 4..at + 8].copy_from_slice(&1u32.to_be_bytes());
    tag[at + 8..at + 12].copy_from_slice(&1u32.to_be_bytes());
    let pos = at + 12;
    tag[pos..pos + 4].copy_from_slice(b"LAME");
    let mut crc = 0u16;
    for &byte in &tag[..pos + 34] {
        for bit in 0..8 {
            let mix = (crc ^ u16::from(byte >> bit)) & 1;
            crc >>= 1;
            if mix != 0 {
                crc ^= 0xa001;
            }
        }
    }
    tag[pos + 34..pos + 36].copy_from_slice(&crc.to_be_bytes());
    let mut seed = vec![53];
    seed.extend(tag);
    seed.extend(zero);
    fs::write(output.join("unknown-zero-gapless"), seed)?;
    Ok(())
}
