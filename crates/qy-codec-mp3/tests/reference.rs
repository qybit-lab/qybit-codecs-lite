#![allow(clippy::unwrap_used, clippy::expect_used)]
use qy_codec_mp3::{Buffers, FrameDecoder, Mp3Decoder};
use qy_core::Decoder;
use qy_testkit::{Chunking, Ending, decode};
use std::process::Command;
fn leak<T: Default + Clone>(n: usize) -> &'static mut [T] {
    Box::leak(vec![T::default(); n].into_boxed_slice())
}
fn make() -> Mp3Decoder {
    Mp3Decoder::new(
        FrameDecoder::new(Buffers {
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
        .unwrap(),
        2048,
    )
    .unwrap()
}
fn run(args: &[&str]) {
    let r = Command::new("ffmpeg").args(args).output().unwrap();
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
}
#[test]
fn ffmpeg_libshine_unknown_gapless_extension_keeps_audio_and_chunking() {
    if Command::new("ffmpeg").arg("-version").output().is_err() {
        assert!(std::env::var_os("QY_FFMPEG_REQUIRED").is_none());
        return;
    }
    let dir = std::env::temp_dir().join(format!("qy-mp3-shine-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for channels in [1usize, 2] {
        let encoded = dir.join("shine.mp3");
        let reference = dir.join("shine.f32");
        run(&[
            "-v",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=997:sample_rate=44100:duration=0.22",
            "-ac",
            &channels.to_string(),
            "-c:a",
            "libshine",
            "-b:a",
            "128k",
            encoded.to_str().unwrap(),
        ]);
        let source = std::fs::read(&encoded).unwrap();
        let prefix = qy_codec_mp3::tags::id3_length(&source).unwrap() as usize;
        let h = qy_codec_mp3::header::Header::parse(&source[prefix..]).unwrap();
        let tag = prefix + 4 + h.side_bytes + 120;
        assert_eq!(
            &source[tag + 21..tag + 24],
            &[0, 0, 0],
            "encoder metadata must actually be unknown"
        );
        let result = qy_testkit::check(make, &[&source]).unwrap().remove(0);
        assert_eq!(result.ending, Ending::End);
        let mut d = make();
        decode(&mut d, &source, Chunking::Whole).unwrap();
        assert_eq!(d.gapless(), None);
        // Remove only the non-audio Info/Xing frame. Reference decoder then
        // cannot invent trimming from the unknown extension either.
        let raw = dir.join("no-tag.mp3");
        std::fs::write(&raw, &source[prefix + h.frame_bytes..]).unwrap();
        run(&[
            "-v",
            "error",
            "-y",
            "-i",
            raw.to_str().unwrap(),
            "-f",
            "f32le",
            reference.to_str().unwrap(),
        ]);
        let expected: Vec<f64> = std::fs::read(reference)
            .unwrap()
            .chunks_exact(4)
            .map(|b| f32::from_le_bytes(b.try_into().unwrap()) as f64)
            .collect();
        assert_eq!(result.words.len(), expected.len());
        for ch in 0..channels {
            let errors: Vec<_> = result
                .words
                .iter()
                .skip(ch)
                .step_by(channels)
                .zip(expected.iter().skip(ch).step_by(channels))
                .map(|(&a, &b)| f64::from(a) / 8388608.0 - b)
                .collect();
            assert!(
                (errors.iter().map(|e| e * e).sum::<f64>() / errors.len() as f64).sqrt()
                    < 2f64.powi(-15) / 12f64.sqrt()
            );
            assert!(errors.iter().all(|e| e.abs() <= 2f64.powi(-14)));
        }
        let mut damaged = source.clone();
        damaged[tag + 34] ^= 1;
        assert_eq!(
            decode(&mut make(), &damaged, Chunking::Whole)
                .unwrap()
                .ending,
            Ending::Error(qy_core::DecodeError::Malformed)
        );
    }
    std::fs::remove_dir_all(dir).unwrap();
}
#[test]
fn independent_ffmpeg_reference_all_versions_and_rates() {
    if Command::new("ffmpeg").arg("-version").output().is_err() {
        assert!(std::env::var_os("QY_FFMPEG_REQUIRED").is_none());
        return;
    }
    let dir = std::env::temp_dir().join(format!("qy-mp3-reference-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let encoded = dir.join("audio.mp3");
    let reference = dir.join("reference.f32");
    for rate in [44100, 48000, 32000, 24000, 22050, 16000, 12000, 11025, 8000] {
        for channels in [1, 2] {
            run(&[
                "-v",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                &format!("sine=frequency=997:sample_rate={rate}:duration=0.2"),
                "-ac",
                &channels.to_string(),
                "-ar",
                &rate.to_string(),
                "-c:a",
                "libmp3lame",
                "-b:a",
                if rate >= 32000 { "128k" } else { "32k" },
                "-write_xing",
                "0",
                "-id3v2_version",
                "0",
                encoded.to_str().unwrap(),
            ]);
            run(&[
                "-v",
                "error",
                "-y",
                "-i",
                encoded.to_str().unwrap(),
                "-f",
                "f32le",
                reference.to_str().unwrap(),
            ]);
            let source = std::fs::read(&encoded).unwrap();
            let mut decoder = make();
            let actual = decode(&mut decoder, &source, Chunking::Whole).unwrap();
            assert_eq!(
                actual.ending,
                Ending::End,
                "rate={rate} channels={channels} detail={:?}",
                decoder.last_detail()
            );
            assert_eq!(decoder.format().unwrap().sample_rate(), rate);
            let reference: Vec<f64> = std::fs::read(&reference)
                .unwrap()
                .chunks_exact(4)
                .map(|b| f32::from_le_bytes(b.try_into().unwrap()) as f64)
                .collect();
            assert_eq!(actual.words.len(), reference.len());
            for ch in 0..channels {
                let errors: Vec<f64> = actual
                    .words
                    .iter()
                    .skip(ch)
                    .step_by(channels)
                    .zip(reference.iter().skip(ch).step_by(channels))
                    .map(|(&a, &b)| f64::from(a) / 8388608.0 - b)
                    .collect();
                let rms = (errors.iter().map(|e| e * e).sum::<f64>() / errors.len() as f64).sqrt();
                let peak = errors.iter().fold(0f64, |p, e| p.max(e.abs()));
                eprintln!("MP3 rate={rate} channels={channels} ch={ch} rms={rms:e} peak={peak:e}");
                assert!(rms < 2f64.powi(-15) / 12f64.sqrt() && peak <= 2f64.powi(-14));
            }
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn transient_noise_independent_channels_vbr_gapless_and_chunking() {
    if Command::new("ffmpeg").arg("-version").output().is_err() {
        assert!(std::env::var_os("QY_FFMPEG_REQUIRED").is_none());
        return;
    }
    let dir = std::env::temp_dir().join(format!("qy-mp3-tools-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let input = dir.join("input.raw");
    let encoded = dir.join("encoded.mp3");
    let reference = dir.join("reference.f32");
    for rate in [44100, 48000, 32000, 22050, 8000] {
        for kind in 0..3 {
            let frames = 9001;
            let mut raw = vec![];
            let mut seed = 23u32;
            for i in 0..frames {
                for ch in 0..2 {
                    seed ^= seed << 13;
                    seed ^= seed >> 17;
                    seed ^= seed << 5;
                    let value: i16 = if i < 257 {
                        0
                    } else {
                        match kind {
                            0 => ((seed as i32) >> 18) as i16,
                            1 => {
                                if (1001..1011).contains(&i) {
                                    if ch == 0 { 24000 } else { -17000 }
                                } else {
                                    0
                                }
                            }
                            _ => ((i * (173 + ch * 41)) % 20001 - 10000) as i16,
                        }
                    };
                    raw.extend(value.to_le_bytes());
                }
            }
            std::fs::write(&input, raw).unwrap();
            let mut args = vec!["-v", "error", "-y", "-f", "s16le", "-ar"];
            let rate_string = rate.to_string();
            args.extend([
                &rate_string,
                "-ac",
                "2",
                "-i",
                input.to_str().unwrap(),
                "-c:a",
                "libmp3lame",
            ]);
            if kind == 0 {
                args.extend(["-q:a", "4"]);
            } else {
                args.extend(["-b:a", if rate >= 32000 { "128k" } else { "32k" }]);
            }
            args.extend([
                "-joint_stereo",
                if kind == 2 { "0" } else { "1" },
                "-id3v2_version",
                "4",
                encoded.to_str().unwrap(),
            ]);
            run(&args);
            run(&[
                "-v",
                "error",
                "-y",
                "-i",
                encoded.to_str().unwrap(),
                "-f",
                "f32le",
                reference.to_str().unwrap(),
            ]);
            let source = std::fs::read(&encoded).unwrap();
            let mut d = make();
            let actual = decode(&mut d, &source, Chunking::Whole).unwrap();
            assert_eq!(
                actual.ending,
                Ending::End,
                "rate{rate} kind{kind}: {:?}",
                d.last_detail()
            );
            assert_eq!(
                actual.words.len(),
                frames as usize * 2,
                "gapless duration rate{rate} kind{kind}"
            );
            assert!(d.gapless().is_some());
            assert!(d.skipped_tag_bytes() >= 10);
            let reference: Vec<f64> = std::fs::read(&reference)
                .unwrap()
                .chunks_exact(4)
                .map(|b| f32::from_le_bytes(b.try_into().unwrap()) as f64)
                .collect();
            assert_eq!(actual.words.len(), reference.len());
            for ch in 0..2 {
                let errors: Vec<f64> = actual
                    .words
                    .iter()
                    .skip(ch)
                    .step_by(2)
                    .zip(reference.iter().skip(ch).step_by(2))
                    .map(|(&a, &b)| f64::from(a) / 8388608.0 - b)
                    .collect();
                let rms = (errors.iter().map(|e| e * e).sum::<f64>() / errors.len() as f64).sqrt();
                let peak = errors.iter().fold(0f64, |p, e| p.max(e.abs()));
                eprintln!("MP3 tools rate{rate} kind{kind} ch{ch} RMS={rms:e} peak={peak:e}");
                assert!(rms < 2f64.powi(-15) / 12f64.sqrt() && peak <= 2f64.powi(-14));
            }
            if kind == 1 {
                let checked = qy_testkit::check(make, &[&source]).unwrap();
                assert_eq!(checked[0], actual);
                assert_eq!(
                    qy_testkit::check_seek(make, &source, &[0, 1, 1151, 1152, 9000]),
                    Ok(qy_testkit::SeekSupport::Unsupported)
                );
            }
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
}
#[test]
fn float_output_matches_integer_output_within_half_an_lsb() {
    use qy_codec_mp3::Output;
    use qy_core::SampleEncoding;
    let source = std::fs::read(format!(
        "{}/tests/fixtures/mp3_2ch_44100.mp3",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    let int = decode(&mut make(), &source, Chunking::Whole).unwrap();
    let buffers = Buffers {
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
    };
    let audio = FrameDecoder::new(buffers)
        .unwrap()
        .with_output(Output::Float32);
    let mut float_decoder = Mp3Decoder::new(audio, 2048).unwrap();
    let float = decode(&mut float_decoder, &source, Chunking::Whole).unwrap();
    assert_eq!(float_decoder.audio().clipped_samples(), 0);
    assert_eq!((&int.ending, &float.ending), (&Ending::End, &Ending::End));
    let format = float.format.unwrap();
    assert!(format.is_lossy() && format.encoding() == SampleEncoding::Float32);
    assert_eq!(int.words.len(), float.words.len());
    for (&i, &f) in int.words.iter().zip(&float.words) {
        let f = f64::from(f32::from_bits(f as u32)) * 8_388_608.0;
        assert!((f - f64::from(i)).abs() <= 0.5 + 1e-6, "{i} vs {f}");
    }
}
