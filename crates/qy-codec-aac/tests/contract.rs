#![allow(clippy::unwrap_used, clippy::expect_used)]
use qy_codec_aac::{AacPackets, AdtsDecoder, Buffers, config::Config};
use qy_core::engine::Resources;
use qy_core::{DecodeError, Decoder, Progress, Status};
use qy_testkit::{Ending, check};
fn leak<T: Default + Clone>(n: usize) -> &'static mut [T] {
    Box::leak(vec![T::default(); n].into_boxed_slice())
}
fn buffers() -> Buffers {
    Buffers {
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
    }
}
fn make() -> AdtsDecoder {
    AdtsDecoder::new(AacPackets::new(buffers()).unwrap(), 8192).unwrap()
}
fn silent_frame() -> Vec<u8> {
    let mut data = Vec::new();
    let mut bit = 0;
    // SCE tag0, gain100, ONLY_LONG sine, max_sfb0, no predictor/pulse/TNS/gain, END.
    for (v, n) in [
        (0u32, 3),
        (0, 4),
        (100, 8),
        (0, 1),
        (0, 2),
        (0, 1),
        (0, 6),
        (0, 1),
        (0, 3),
        (7, 3),
    ] {
        for i in (0..n).rev() {
            if bit % 8 == 0 {
                data.push(0);
            }
            let last = data.len() - 1;
            data[last] |= ((v >> i) as u8 & 1) << (7 - bit % 8);
            bit += 1;
        }
    }
    let size = data.len() + 7;
    let mut frame = vec![
        0xff,
        0xf1,
        0x50,
        0x40 | (size >> 11) as u8,
        (size >> 3) as u8,
        ((size & 7) << 5) as u8 | 31,
        0xfc,
    ];
    frame.extend(data);
    frame
}
#[test]
fn streaming_backpressure_release_eof_sticky_error_and_reset() {
    let source = silent_frame();
    let mut d = make();
    assert_eq!(
        d.decode(&source, true),
        Ok(Progress {
            consumed: source.len(),
            status: Status::Frames(1024)
        })
    );
    assert_eq!(d.pcm(), &[0; 1024]);
    assert_eq!(d.demand().unwrap().decode_unit.codec, "AAC-LC (lossy)");
    assert_eq!(
        d.decode(&[0], true),
        Ok(Progress {
            consumed: 0,
            status: Status::NeedOutput
        })
    );
    d.release(17);
    assert_eq!(d.pcm().len(), 1007);
    d.release(usize::MAX);
    assert!(d.pcm().is_empty());
    assert_eq!(d.decode(&[], true).unwrap().status, Status::End);
    d.reset();
    assert_eq!(d.format(), None);
    let bad = [0xff, 0xf0, 0x50, 0x40, 0, 0xff, 0xfc];
    assert_eq!(d.decode(&bad, true), Err(DecodeError::Unsupported));
    let detail = d.last_detail();
    assert_eq!(d.decode(&source, true), Err(DecodeError::Unsupported));
    assert_eq!(d.last_detail(), detail);
    assert!(d.pcm().is_empty());
    d.reset();
    assert_eq!(
        d.decode(&source, true).unwrap().status,
        Status::Frames(1024)
    );
    let sources: Vec<_> = (0..=source.len()).map(|n| &source[..n]).collect();
    let all = check(make, &sources).unwrap();
    assert!(
        all[..source.len()]
            .iter()
            .all(|t| matches!(t.ending, Ending::Error(_)))
    );
    assert_eq!(all[source.len()].ending, Ending::End);
}
#[test]
fn every_host_workspace_is_checked_before_publishing_pcm() {
    for field in 0..8 {
        let mut b = buffers();
        match field {
            0 => b.pcm = leak(2047),
            1 => b.quant = leak(2047),
            2 => b.spectrum = leak(2047),
            3 => b.overlap = leak(2047),
            4 => b.books = leak(1023),
            5 => b.scales = leak(1023),
            6 => b.filters = leak(15),
            _ => b.mask = leak(511),
        }
        let mut d = AacPackets::new(b).unwrap();
        assert_eq!(
            d.configure(Config::new(4, 2).unwrap()),
            Err(DecodeError::CapacityExceeded)
        );
        assert!(d.capacity_rejection().is_some());
        assert!(d.pcm().is_empty());
    }
    for field in 0..3 {
        let mut b = buffers();
        match field {
            0 => b.time = leak(2047),
            1 => b.short = leak(255),
            _ => b.fft = leak(4095),
        }
        assert!(matches!(
            AacPackets::new(b),
            Err(DecodeError::CapacityExceeded)
        ));
    }
    let source = silent_frame();
    let mut d = AdtsDecoder::new(AacPackets::new(buffers()).unwrap(), 7).unwrap();
    assert_eq!(d.decode(&source, true), Err(DecodeError::CapacityExceeded));
    assert!(d.capacity_rejection().is_some());
}

#[test]
fn original_front_tail_m4a_contract_identification_and_sequential_seek() {
    let make = || {
        qy_codec_aac::AacDecoder::new(AacPackets::new(buffers()).unwrap(), leak(65536), 65536)
            .unwrap()
    };
    let recognizer = make();
    let mut decoder = make();
    for stem in ["aac_1ch_44100", "aac_2ch_48000"] {
        let read = |tail: &str| {
            std::fs::read(format!(
                "{}/tests/fixtures/{stem}{tail}.m4a",
                env!("CARGO_MANIFEST_DIR")
            ))
            .unwrap()
        };
        let front = read("");
        let tail = read("_tail");
        let got = check(make, &[&front, &tail]).unwrap();
        assert_eq!(got[0].words, got[1].words);
        assert_eq!(got[0].ending, Ending::End);
        assert_eq!(got[1].ending, Ending::End);
        for b in [&front, &tail] {
            qy_testkit::check_identify(
                |h, eof| recognizer.identify(h, eof),
                &mut decoder,
                |d| d.last_detail(),
                b,
            )
            .unwrap();
            assert_eq!(
                qy_testkit::check_seek(make, b, &[0, 1, 1023, 1024, 2048]),
                Ok(qy_testkit::SeekSupport::Unsupported)
            );
        }
    }
}
