#![allow(clippy::unwrap_used, clippy::expect_used)]
use qy_codec_aac::{
    AacDecoder, AacPackets, AdtsDecoder, Buffers, config::AdtsHeader, noiseless::BAND_WORK,
};
use qy_testkit::{Ending, SeekSupport, check, check_seek};
use std::process::Command;
fn leak<T: Default + Clone>(n: usize) -> &'static mut [T] {
    Box::leak(vec![T::default(); n].into_boxed_slice())
}
fn decoder() -> AacPackets {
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
    .unwrap()
}
fn run(args: &[&str]) {
    let out = Command::new("ffmpeg").args(args).output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}
#[test]
fn independent_ffmpeg_reference_aac_without_random_noise_substitution() {
    if Command::new("ffmpeg").arg("-version").output().is_err() {
        assert!(std::env::var_os("QY_FFMPEG_REQUIRED").is_none());
        return;
    }
    let dir = std::env::temp_dir().join(format!("qy-aac-reference-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for channels in [1, 2] {
        for kind in [0, 1, 2] {
            let mut raw = vec![];
            let mut rng = 17u32;
            for i in 0..4096 {
                for ch in 0..channels {
                    rng ^= rng << 13;
                    rng ^= rng >> 17;
                    rng ^= rng << 5;
                    let value = match kind {
                        0 => (15000.0 * (i as f64 * 0.13 + ch as f64).sin()) as i16,
                        1 => (rng as i32 >> 18) as i16,
                        _ => {
                            if (900..940).contains(&i) {
                                if ch == 0 { 24000i16 } else { -17000i16 }
                            } else {
                                0
                            }
                        }
                    };
                    raw.extend(value.to_le_bytes());
                }
            }
            let input = dir.join("in.raw");
            let encoded = dir.join("encoded.aac");
            let reference = dir.join("decoded.raw");
            std::fs::write(&input, raw).unwrap();
            run(&[
                "-v",
                "error",
                "-y",
                "-f",
                "s16le",
                "-ar",
                "44100",
                "-ac",
                &channels.to_string(),
                "-i",
                input.to_str().unwrap(),
                "-c:a",
                "aac",
                "-profile:a",
                "aac_low",
                "-b:a",
                if channels == 1 { "64k" } else { "128k" },
                "-aac_pns",
                "0",
                "-f",
                "adts",
                encoded.to_str().unwrap(),
            ]);
            run(&[
                "-v",
                "error",
                "-y",
                "-i",
                encoded.to_str().unwrap(),
                "-f",
                "s32le",
                reference.to_str().unwrap(),
            ]);
            let source = std::fs::read(encoded).unwrap();
            let reference: Vec<i32> = std::fs::read(reference)
                .unwrap()
                .chunks_exact(4)
                .map(|b| i32::from_le_bytes(b.try_into().unwrap()) >> 8)
                .collect();
            let mut d = decoder();
            let mut words = vec![];
            let mut at = 0;
            let mut config = None;
            while at < source.len() {
                let h = AdtsHeader::parse(&source[at..]).unwrap();
                if config.is_none() {
                    d.configure(h.config).unwrap();
                    config = Some(h.config);
                } else {
                    assert_eq!(config, Some(h.config));
                }
                assert_eq!(
                    d.decode_packet(&source[at + 7..at + h.frame_bytes]),
                    Ok(1024),
                    "channels={channels} kind={kind} at={at} detail={:?}",
                    d.last_detail()
                );
                words.extend_from_slice(d.pcm());
                d.release(1024);
                at += h.frame_bytes;
            }
            assert_eq!(words.len(), reference.len());
            let streamed =
                check(|| AdtsDecoder::new(decoder(), 8192).unwrap(), &[&source]).unwrap();
            assert_eq!(streamed[0].ending, Ending::End);
            assert_eq!(streamed[0].words, words);
            let m4a = dir.join("remux.m4a");
            run(&[
                "-v",
                "error",
                "-y",
                "-i",
                dir.join("encoded.aac").to_str().unwrap(),
                "-c:a",
                "copy",
                "-movflags",
                "+faststart",
                m4a.to_str().unwrap(),
            ]);
            let container = std::fs::read(m4a).unwrap();
            let make = || AacDecoder::new(decoder(), leak(65536), 65536).unwrap();
            let checked = check(make, &[&container]).unwrap();
            assert_eq!(checked[0].ending, Ending::End);
            assert_eq!(checked[0].words, words);
            if channels == 1 && kind == 0 {
                assert_eq!(
                    check_seek(make, &container, &[0, 1, 1024, 4096]),
                    Ok(SeekSupport::Unsupported)
                );
            }
            for ch in 0..channels {
                let mut peak = 0f64;
                let mut sum = 0f64;
                for (&actual, &expected) in words
                    .iter()
                    .skip(ch)
                    .step_by(channels)
                    .zip(reference.iter().skip(ch).step_by(channels))
                {
                    let error = f64::from(actual - expected) / 8388608.0;
                    peak = peak.max(error.abs());
                    sum += error * error;
                }
                let rms = (sum / (words.len() / channels) as f64).sqrt();
                eprintln!("AAC ch={channels} input={kind} channel={ch} RMS={rms:e} peak={peak:e}");
                assert!(rms < 2f64.powi(-15) / 12f64.sqrt() && peak <= 2f64.powi(-14));
            }
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn m4a_encoder_priming_and_final_partial_duration_follow_container_timeline() {
    if Command::new("ffmpeg").arg("-version").output().is_err() {
        assert!(std::env::var_os("QY_FFMPEG_REQUIRED").is_none());
        return;
    }
    let dir = std::env::temp_dir().join(format!("qy-aac-gapless-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let input = dir.join("input.raw");
    let m4a = dir.join("encoded.m4a");
    let reference = dir.join("reference.raw");
    for frames in [4096usize, 9001] {
        let raw: Vec<u8> = (0..frames)
            .flat_map(|i| ((15000.0 * (i as f64 * 0.13).sin()) as i16).to_le_bytes())
            .collect();
        std::fs::write(&input, raw).unwrap();
        run(&[
            "-v",
            "error",
            "-y",
            "-f",
            "s16le",
            "-ar",
            "44100",
            "-ac",
            "1",
            "-i",
            input.to_str().unwrap(),
            "-c:a",
            "aac",
            "-aac_pns",
            "0",
            "-movie_timescale",
            "44100",
            "-movflags",
            "+faststart",
            m4a.to_str().unwrap(),
        ]);
        run(&[
            "-v",
            "error",
            "-y",
            "-i",
            m4a.to_str().unwrap(),
            "-f",
            "s32le",
            reference.to_str().unwrap(),
        ]);
        let source = std::fs::read(&m4a).unwrap();
        let make = || AacDecoder::new(decoder(), leak(65536), 65536).unwrap();
        let result = check(make, &[&source]).unwrap();
        assert_eq!(result[0].ending, Ending::End);
        // stts records the final partial packet; elst removes the encoder's
        // 1024-frame priming. FFmpeg may expose padding after the media duration.
        assert_eq!(result[0].words.len(), frames);
        let reference: Vec<i32> = std::fs::read(&reference)
            .unwrap()
            .chunks_exact(4)
            .map(|b| i32::from_le_bytes(b.try_into().unwrap()) >> 8)
            .collect();
        assert!((frames..frames + 1024).contains(&reference.len()));
        let mut sum = 0.0f64;
        let mut peak = 0.0f64;
        for (&actual, &expected) in result[0].words.iter().zip(&reference) {
            let error = f64::from(actual - expected) / 8388608.0;
            sum += error * error;
            peak = peak.max(error.abs());
        }
        assert!((sum / frames as f64).sqrt() < 2f64.powi(-15) / 12f64.sqrt());
        assert!(peak <= 2f64.powi(-14));
        assert_eq!(
            check_seek(make, &source, &[0, 1, 1023, 1024, frames as u64 - 1]),
            Ok(SeekSupport::Unsupported)
        );
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn every_indexed_rate_matches_independent_decoder_without_resampling() {
    if Command::new("ffmpeg").arg("-version").output().is_err() {
        assert!(std::env::var_os("QY_FFMPEG_REQUIRED").is_none());
        return;
    }
    let dir = std::env::temp_dir().join(format!("qy-aac-rates-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for rate in qy_codec_aac::config::RATES {
        let encoded = dir.join("rate.aac");
        let reference = dir.join("reference.raw");
        run(&[
            "-v",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            &format!("sine=frequency=997:sample_rate={rate}:duration=0.06"),
            "-c:a",
            "aac",
            "-profile:a",
            "aac_low",
            "-aac_pns",
            "0",
            "-f",
            "adts",
            encoded.to_str().unwrap(),
        ]);
        run(&[
            "-v",
            "error",
            "-y",
            "-i",
            encoded.to_str().unwrap(),
            "-f",
            "f64le",
            reference.to_str().unwrap(),
        ]);
        let source = std::fs::read(encoded).unwrap();
        let mut d = AdtsDecoder::new(decoder(), 8192).unwrap();
        let got = qy_testkit::decode(&mut d, &source, qy_testkit::Chunking::Whole).unwrap();
        assert_eq!(got.ending, Ending::End, "rate {rate}");
        use qy_core::Decoder;
        assert_eq!(d.format().unwrap().sample_rate(), rate);
        let mut reference: Vec<f64> = std::fs::read(reference)
            .unwrap()
            .chunks_exact(8)
            .map(|b| f64::from_le_bytes(b.try_into().unwrap()))
            .collect();
        // ISO/IEC 14496-3:2009 4.6.11.3.2 requires identical left/right
        // window shapes for the first raw_data_block. FFmpeg 6.1 initializes
        // the previous shape to sine even when that first block is KBD.
        // Correct this known reference initial-state discrepancy using the
        // independent normative window equation, preserving every sample.
        if first_mono_window_is_kbd(&source) {
            let n = 1024;
            let kernel: Vec<f64> = (0..=n)
                .map(|i| {
                    let x = std::f64::consts::PI
                        * 4.0
                        * (1.0 - (2.0 * i as f64 / n as f64 - 1.0).powi(2))
                            .max(0.0)
                            .sqrt();
                    let (mut total, mut term) = (1.0, 1.0);
                    for k in 1..100 {
                        term *= (x / (2 * k) as f64).powi(2);
                        total += term;
                    }
                    total
                })
                .collect();
            let total: f64 = kernel.iter().sum();
            let mut acc = 0.0;
            for i in 0..n {
                acc += kernel[i];
                let kbd = (acc / total).sqrt();
                let sine = (std::f64::consts::PI * (i as f64 + 0.5) / (2 * n) as f64).sin();
                reference[i] *= kbd / sine;
            }
        }
        assert_eq!(got.words.len(), reference.len());
        let errors: Vec<f64> = got
            .words
            .iter()
            .zip(reference)
            .map(|(&a, b)| f64::from(a) / 8388608.0 - b)
            .collect();
        let rms = (errors.iter().map(|e| e * e).sum::<f64>() / errors.len() as f64).sqrt();
        let peak = errors.iter().fold(0f64, |p, e| p.max(e.abs()));
        assert!(
            rms < 2f64.powi(-15) / 12f64.sqrt() && peak <= 2f64.powi(-14),
            "rate={rate} rms={rms} peak={peak}"
        );
    }
    std::fs::remove_dir_all(dir).unwrap();
}

fn first_mono_window_is_kbd(source: &[u8]) -> bool {
    use qy_codec_aac::noiseless::{self, TnsFilter};
    use qy_codec_mp4::bits::Bits;
    let h = AdtsHeader::parse(source).unwrap();
    let mut bits = Bits::new(&source[7..h.frame_bytes]);
    loop {
        match bits.read(3).unwrap() {
            0 => {
                bits.skip(4).unwrap();
                let info = noiseless::parse(
                    &mut bits,
                    h.config,
                    None,
                    &mut vec![0; 1024],
                    &mut vec![0; 512],
                    &mut vec![0; 512],
                    &mut vec![TnsFilter::default(); 8],
                    false,
                )
                .unwrap();
                assert!(matches!(info.ics.sequence(), 0 | 1));
                return info.ics.shape();
            }
            6 => {
                let mut n = bits.read(4).unwrap() as usize;
                if n == 15 {
                    n = 14 + bits.read(8).unwrap() as usize;
                }
                bits.skip(n * 8).unwrap();
            }
            other => panic!("unexpected first mono syntax element {other}"),
        }
    }
}
