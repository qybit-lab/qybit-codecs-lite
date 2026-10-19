//! Offline verification host for the actual portable Decoder.
use qy_codec_mp3::{Buffers, FrameDecoder, Mp3Decoder};
use qy_core::{Decoder, Status};
use std::io::{BufWriter, Write};
fn leak<T: Default + Clone>(n: usize) -> &'static mut [T] {
    Box::leak(vec![T::default(); n].into_boxed_slice())
}
fn main() -> Result<(), String> {
    let input = std::env::args_os().nth(1).ok_or("input required")?;
    let output = std::env::args_os().nth(2).ok_or("output required")?;
    let bytes = std::fs::read(input).map_err(|e| e.to_string())?;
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
    .map_err(|e| format!("{e:?}"))?;
    let mut d = Mp3Decoder::new(audio, 2048).map_err(|e| format!("{e:?}"))?;
    let mut out = BufWriter::new(std::fs::File::create(output).map_err(|e| e.to_string())?);
    let (mut at, mut frames) = (0, 0);
    loop {
        let p = d
            .decode(&bytes[at..], true)
            .map_err(|e| format!("offset {at}: {e:?}; {:?}", d.last_detail()))?;
        at += p.consumed;
        match p.status {
            Status::Frames(n) => {
                for word in d.pcm() {
                    out.write_all(&word.to_le_bytes())
                        .map_err(|e| e.to_string())?;
                }
                frames += n;
                d.release(n);
            }
            Status::End => break,
            _ if p.consumed != 0 => {}
            status => return Err(format!("unexpected complete-input status {status:?}")),
        }
    }
    out.flush().map_err(|e| e.to_string())?;
    let f = d.format().ok_or("no format")?;
    println!(
        "{{\"rate\":{},\"channels\":{},\"bits\":24,\"frames\":{frames}}}",
        f.sample_rate(),
        f.channels()
    );
    Ok(())
}
