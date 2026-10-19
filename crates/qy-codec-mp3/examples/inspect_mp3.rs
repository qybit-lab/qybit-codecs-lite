//! Std-only syntax trace; shares this project's parsers without exposing debug APIs.
#![allow(dead_code)]
#[path = "../src/bits.rs"]
mod bits;
#[path = "../src/header.rs"]
mod header;
#[path = "../src/huffman.rs"]
mod huffman;
#[path = "../src/side.rs"]
mod side;
#[path = "../src/spectral.rs"]
mod spectral;
#[path = "../src/tables.rs"]
mod tables;
fn main() -> Result<(), String> {
    let path = std::env::args_os().nth(1).ok_or("input")?;
    let first: usize = std::env::args()
        .nth(2)
        .ok_or("first granule")?
        .parse()
        .map_err(|_| "granule number")?;
    let data = std::fs::read(path).map_err(|e| e.to_string())?;
    let (mut at, mut number) = (0usize, 0usize);
    let mut main = vec![];
    let mut sf = [[0; 64]; 2];
    let mut limits = [[0; 64]; 2];
    while at + 4 <= data.len() {
        let h = header::Header::parse(&data[at..]).map_err(|e| format!("{at}: {e:?}"))?;
        let Some(frame) = data.get(at..at + h.frame_bytes) else {
            break;
        };
        let mut s = side::Side::parse(frame, h).map_err(|e| format!("{e:?}"))?;
        let mut pos = (main.len() - s.back) * 8;
        main.extend_from_slice(&frame[4 + usize::from(h.crc) * 2 + h.side_bytes..]);
        for gr in 0..h.frames() / 576 {
            for ch in 0..h.channels {
                let g = &mut s.granules[gr * h.channels + ch];
                let end = pos + g.length;
                let mut bits = bits::Bits::range(&main, pos, end).map_err(|e| format!("{e:?}"))?;
                spectral::scalefactors(
                    &mut bits,
                    h,
                    g,
                    gr,
                    s.scfsi[ch],
                    &mut sf[ch],
                    &mut limits[ch],
                    ch == 1,
                )
                .map_err(|e| format!("{e:?}"))?;
                let mut q = vec![0; 576];
                spectral::entropy(&mut bits, h, *g, &mut q).map_err(|e| format!("{e:?}"))?;
                if (first..first + 4).contains(&(number + gr)) {
                    println!(
                        "granule {} ch{ch} header {h:?} side {g:?}\nsf {:?}\nlimits {:?}\nlast {:?}",
                        number + gr,
                        sf[ch],
                        limits[ch],
                        q.iter().rposition(|&v| v != 0)
                    );
                }
                pos = end;
            }
        }
        number += h.frames() / 576;
        at += h.frame_bytes;
    }
    Ok(())
}
