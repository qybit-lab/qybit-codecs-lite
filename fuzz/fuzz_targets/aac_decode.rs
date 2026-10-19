#![no_main]
use libfuzzer_sys::fuzz_target;
use qy_codec_aac::{AacDecoder, AacPackets, AdtsDecoder, Buffers, config::Config};
use qy_testkit::{Chunking, decode};
use std::sync::{Mutex, OnceLock};
fn leak<T: Default + Clone>(n: usize) -> &'static mut [T] {
    Box::leak(vec![T::default(); n].into_boxed_slice())
}
fn packets() -> AacPackets {
    AacPackets::new(Buffers {
        pcm: leak(2048),
        quant: leak(2048),
        spectrum: leak(2048),
        overlap: leak(2048),
        time: leak(2048),
        short: leak(256),
        fft: leak(4096),
        books: leak(1024),
        scales: leak(1024),
        filters: leak(16),
        mask: leak(512),
    })
    .unwrap()
}
fuzz_target!(|bytes: &[u8]| {
    let Some((&mode, bytes)) = bytes.split_first() else {
        return;
    };
    static STATE: OnceLock<Mutex<(AacDecoder, AdtsDecoder, AacPackets)>> = OnceLock::new();
    let mut state = STATE
        .get_or_init(|| {
            Mutex::new((
                AacDecoder::new(packets(), leak(65536), 65536).unwrap(),
                AdtsDecoder::new(packets(), 8192).unwrap(),
                packets(),
            ))
        })
        .lock()
        .unwrap();
    let random = Chunking::Random {
        seed: u64::from(mode) + 1,
        max: 97,
    };
    match mode % 3 {
        0 => {
            let d = &mut state.0;
            let whole = decode(d, bytes, Chunking::Whole).unwrap();
            let details = (d.last_detail(), d.audio().last_detail());
            assert_eq!(whole, decode(d, bytes, random).unwrap());
            assert_eq!(details, (d.last_detail(), d.audio().last_detail()));
        }
        1 => {
            let d = &mut state.1;
            let whole = decode(d, bytes, Chunking::Whole).unwrap();
            let details = (d.last_detail(), d.audio().last_detail());
            assert_eq!(whole, decode(d, bytes, random).unwrap());
            assert_eq!(details, (d.last_detail(), d.audio().last_detail()));
        }
        _ => {
            let d = &mut state.2;
            let config = Config::new((mode / 3) % 13, 1 + mode % 2).unwrap();
            d.configure(config).unwrap();
            let result = d.decode_packet(bytes);
            let words = d.pcm().to_vec();
            let detail = d.last_detail();
            d.configure(config).unwrap();
            assert_eq!(result, d.decode_packet(bytes));
            assert_eq!(words, d.pcm());
            assert_eq!(detail, d.last_detail());
        }
    }
});
