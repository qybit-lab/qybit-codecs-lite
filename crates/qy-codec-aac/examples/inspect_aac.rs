//! Offline mono noiseless-syntax diagnostic; does not replace the decoder.
use qy_codec_aac::{
    config::AdtsHeader,
    noiseless::{self, TnsFilter},
};
use qy_codec_mp4::bits::Bits;
fn main() -> Result<(), String> {
    let path = std::env::args_os().nth(1).ok_or("input")?;
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let mut at = 0;
    while at < bytes.len() {
        let h = AdtsHeader::parse(&bytes[at..]).map_err(|e| format!("{e:?}"))?;
        let data = bytes
            .get(at + 7..at + h.frame_bytes)
            .ok_or("truncated frame")?;
        let mut bits = Bits::new(data);
        loop {
            match bits.read(3).map_err(|e| format!("{e:?}"))? {
                0 => {
                    bits.skip(4).map_err(|e| format!("{e:?}"))?;
                    let mut quant = vec![0; 1024];
                    let mut books = vec![0; 512];
                    let mut scales = vec![0; 512];
                    let mut filters = vec![TnsFilter::default(); 8];
                    let info = noiseless::parse(
                        &mut bits,
                        h.config,
                        None,
                        &mut quant,
                        &mut books,
                        &mut scales,
                        &mut filters,
                        false,
                    )
                    .map_err(|e| format!("{e:?}"))?;
                    println!(
                        "offset {at}: {info:?}; filters {:?}",
                        &filters[..info.filters]
                    );
                }
                6 => {
                    let mut n = bits.read(4).map_err(|e| format!("{e:?}"))? as usize;
                    if n == 15 {
                        n = 14 + bits.read(8).map_err(|e| format!("{e:?}"))? as usize;
                    }
                    bits.skip(n * 8).map_err(|e| format!("{e:?}"))?;
                }
                7 => break,
                other => return Err(format!("diagnostic supports only mono/FIL, got {other}")),
            }
        }
        at += h.frame_bytes;
    }
    Ok(())
}
