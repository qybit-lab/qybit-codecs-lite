//! Offline verification host; emits interleaved, right-aligned 24-bit PCM in i32.
use qy_codec_aac::{AacDecoder, AacPackets, AdtsDecoder, Buffers, noiseless::BAND_WORK};
use qy_core::{Decoder, Status};
use std::io::{BufWriter, Write};
fn leak<T: Default + Clone>(n: usize) -> &'static mut [T] {
    Box::leak(vec![T::default(); n].into_boxed_slice())
}
fn packets() -> Result<AacPackets, String> {
    AacPackets::new(Buffers {
        pcm: leak(2048),
        quant: leak(2048),
        spectrum: leak(2048),
        overlap: leak(2048),
        time: leak(2048),
        short: leak(256),
        fft: leak(4096),
        books: leak(2 * BAND_WORK),
        scales: leak(2 * BAND_WORK),
        filters: leak(16),
        mask: leak(BAND_WORK),
    })
    .map_err(|e| format!("workspace: {e:?}"))
}
fn emit<D: Decoder>(decoder: &mut D, input: &[u8], output: &std::path::Path) -> Result<(), String> {
    let mut out = BufWriter::new(std::fs::File::create(output).map_err(|e| e.to_string())?);
    let (mut at, mut frames) = (0usize, 0usize);
    loop {
        let p = decoder
            .decode(&input[at..], true)
            .map_err(|e| format!("offset {at}: {e:?}"))?;
        at += p.consumed;
        match p.status {
            Status::Frames(n) => {
                for word in decoder.pcm() {
                    out.write_all(&word.to_le_bytes())
                        .map_err(|e| e.to_string())?;
                }
                decoder.release(n);
                frames += n;
            }
            Status::End => break,
            status => return Err(format!("unexpected complete-input status {status:?}")),
        }
    }
    out.flush().map_err(|e| e.to_string())?;
    let f = decoder.format().ok_or("no format")?;
    println!(
        "{{\"rate\":{},\"channels\":{},\"bits\":24,\"frames\":{frames}}}",
        f.sample_rate(),
        f.channels()
    );
    Ok(())
}
fn main() -> Result<(), String> {
    let input = std::env::args_os().nth(1).ok_or("missing source")?;
    let output = std::env::args_os().nth(2).ok_or("missing output")?;
    let input = std::fs::read(input).map_err(|e| e.to_string())?;
    let output = std::path::Path::new(&output);
    if input.first() == Some(&255) {
        let mut decoder = AdtsDecoder::new(packets()?, 8192).map_err(|e| format!("{e:?}"))?;
        emit(&mut decoder, &input, output).map_err(|e| {
            format!(
                "{e}; ADTS={:?}; packet={:?}",
                decoder.last_detail(),
                decoder.audio().last_detail()
            )
        })
    } else {
        let mut decoder =
            AacDecoder::new(packets()?, leak(65536), 65536).map_err(|e| format!("{e:?}"))?;
        emit(&mut decoder, &input, output).map_err(|e| {
            format!(
                "{e}; M4A={:?}; packet={:?}",
                decoder.last_detail(),
                decoder.audio().last_detail()
            )
        })
    }
}
