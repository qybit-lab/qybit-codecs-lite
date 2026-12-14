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
            assert_eq!(d.declared_frames(), Some(frames as u64));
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
                    Ok(qy_testkit::SeekSupport::Supported)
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
/// Encode one second of a tone with FFmpeg; `None` if FFmpeg is unavailable.
fn tone(dir: &std::path::Path, name: &str, extra: &[&str]) -> Option<Vec<u8>> {
    if Command::new("ffmpeg").arg("-version").output().is_err() {
        assert!(std::env::var_os("QY_FFMPEG_REQUIRED").is_none());
        return None;
    }
    let path = dir.join(name);
    let path_text = path.to_str().unwrap();
    let mut args = vec![
        "-nostdin",
        "-v",
        "error",
        "-y",
        "-f",
        "lavfi",
        "-i",
        "sine=f=440:d=1",
        "-ac",
        "2",
        "-c:a",
        "libmp3lame",
    ];
    args.extend_from_slice(extra);
    args.push(path_text);
    run(&args);
    Some(std::fs::read(path).unwrap())
}
fn ape_with_header() -> Vec<u8> {
    let item = b"\x05\0\0\0\0\0\0\0Title\0hello";
    let size = (item.len() + 32) as u32;
    let field = |flags: u32| {
        let mut b = b"APETAGEX".to_vec();
        b.extend(2000u32.to_le_bytes());
        b.extend(size.to_le_bytes());
        b.extend(1u32.to_le_bytes());
        b.extend(flags.to_le_bytes());
        b.extend([0; 8]);
        b
    };
    // Header has bit 29 ("this is the header") and bit 31 ("contains header").
    [field(0xa000_0000), item.to_vec(), field(0x8000_0000)].concat()
}
fn lyrics3() -> Vec<u8> {
    let fields = b"IND00002\x31\x31LYR00012[00:00]hello";
    let size = 11 + fields.len();
    [
        b"LYRICSBEGIN".as_slice(),
        fields,
        format!("{size:06}LYRICS200").as_bytes(),
    ]
    .concat()
}
fn id3v1() -> Vec<u8> {
    let mut tag = b"TAG".to_vec();
    tag.resize(128, b' ');
    tag
}
fn all_chunkings(source: &[u8]) -> Vec<qy_testkit::Decoded> {
    [
        Chunking::Whole,
        Chunking::Random { seed: 7, max: 300 },
        Chunking::Random { seed: 11, max: 9 },
    ]
    .into_iter()
    .map(|c| decode(&mut make(), source, c).unwrap())
    .collect()
}
#[test]
fn trailing_tags_and_padding_end_the_track_without_reading_further() {
    let dir = std::env::temp_dir().join(format!("qy-mp3-tail-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let Some(xing) = tone(&dir, "xing.mp3", &[]) else {
        return;
    };
    let bare = tone(&dir, "bare.mp3", &["-write_xing", "0"]).unwrap();
    let expected = decode(&mut make(), &xing, Chunking::Whole).unwrap();
    assert_eq!(expected.ending, Ending::End);
    let mut plain = make();
    let bare_expected = decode(&mut plain, &bare, Chunking::Whole).unwrap();
    // FFmpeg writes an ID3v2 tag in front; trailing tags add to its count.
    let leading_tags = plain.skipped_tag_bytes();
    assert_eq!(bare_expected.ending, Ending::End);
    // Footer-only APEv2 (no header) is only recognizable through the Xing count.
    let mut footer_only = ape_with_header()[32..].to_vec();
    footer_only[20..24].copy_from_slice(&0u32.to_le_bytes());
    let trailers = [
        ape_with_header(),
        footer_only,
        [lyrics3(), id3v1()].concat(),
        [ape_with_header(), id3v1()].concat(),
        vec![0; 700],
    ];
    for trailer in &trailers {
        let file = [xing.as_slice(), trailer].concat();
        for d in all_chunkings(&file) {
            assert_eq!(d.ending, Ending::End);
            assert!(d.words == expected.words);
        }
        let mut decoder = make();
        decode(&mut decoder, &file, Chunking::Whole).unwrap();
        assert!(decoder.trailing_data());
    }
    // Without a Xing count: tags with a header, Lyrics3 v2 and zero padding.
    for (trailer, tag_bytes, padding) in [
        (ape_with_header(), ape_with_header().len(), 0),
        ([lyrics3(), id3v1()].concat(), lyrics3().len(), 0),
        (
            [ape_with_header(), id3v1()].concat(),
            ape_with_header().len(),
            0,
        ),
        (vec![0; 700], 0, 700),
    ] {
        let file = [bare.as_slice(), &trailer].concat();
        for d in all_chunkings(&file) {
            assert_eq!(d.ending, Ending::End);
            assert!(d.words == bare_expected.words);
        }
        let mut decoder = make();
        decode(&mut decoder, &file, Chunking::Whole).unwrap();
        assert_eq!(decoder.padding_bytes(), padding);
        assert_eq!(decoder.skipped_tag_bytes(), leading_tags + tag_bytes as u64);
    }
    // No resync: a frame after padding or a tag is an error, as is garbage.
    let id3 = qy_codec_mp3::tags::id3_length(&bare).unwrap() as usize;
    let frame_len = qy_codec_mp3::header::Header::parse(&bare[id3..])
        .unwrap()
        .frame_bytes;
    let frame = bare[id3..id3 + frame_len].to_vec();
    for trailer in [
        [vec![0; 10], frame.clone()].concat(),
        [ape_with_header(), frame.clone()].concat(),
        b"\x12\x34garbage".to_vec(),
    ] {
        let file = [bare.as_slice(), &trailer].concat();
        let d = decode(&mut make(), &file, Chunking::Whole).unwrap();
        assert_eq!(d.ending, Ending::Error(qy_core::DecodeError::Malformed));
    }
    // A Xing count smaller than the frames present is still an error.
    let extra_frame = [xing.as_slice(), &frame].concat();
    let d = decode(&mut make(), &extra_frame, Chunking::Whole).unwrap();
    assert!(matches!(d.ending, Ending::Error(_)));
    std::fs::remove_dir_all(dir).unwrap();
}
#[test]
fn ffmpeg_stream_copy_with_zero_padding_decodes_and_reports_the_short_end() {
    let dir = std::env::temp_dir().join(format!("qy-mp3-copy-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let Some(original) = tone(&dir, "original.mp3", &[]) else {
        return;
    };
    let source = dir.join("original.mp3");
    let copy = dir.join("copy.mp3");
    run(&[
        "-nostdin",
        "-v",
        "error",
        "-y",
        "-i",
        source.to_str().unwrap(),
        // Cutting with a stream copy makes FFmpeg write encoder padding 0.
        "-t",
        "0.5",
        "-c",
        "copy",
        copy.to_str().unwrap(),
    ]);
    let copied = std::fs::read(&copy).unwrap();
    let mut decoder = make();
    let d = decode(&mut decoder, &copied, Chunking::Whole).unwrap();
    assert_eq!(d.ending, Ending::End);
    let g = decoder.gapless().unwrap();
    assert!(g.encoder_padding < 529);
    assert_eq!(decoder.tail_shortfall(), 529 - u64::from(g.encoder_padding));
    // Audio up to the last decodable sample equals the original's.
    let reference = decode(&mut make(), &original, Chunking::Whole).unwrap();
    let n = d.words.len().min(reference.words.len());
    assert!(n > 20_000 * 2);
    assert_eq!(d.words[..n], reference.words[..n]);
    for d in all_chunkings(&copied) {
        assert_eq!(d.ending, Ending::End);
    }
    std::fs::remove_dir_all(dir).unwrap();
}
#[test]
fn seek_is_exact_across_versions_bitrates_and_targets() {
    let dir = std::env::temp_dir().join(format!("qy-mp3-seek-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let cases: [(&str, u32, &[&str]); 6] = [
        ("cbr44", 44_100, &["-b:a", "128k"]),
        ("vbr44", 44_100, &["-q:a", "9"]),
        ("low48", 48_000, &["-b:a", "32k"]),
        ("lsf22", 22_050, &["-b:a", "32k"]),
        ("lsf16", 16_000, &["-b:a", "8k"]),
        ("v25_8", 8_000, &["-b:a", "8k"]),
    ];
    for (name, rate, extra) in cases {
        if Command::new("ffmpeg").arg("-version").output().is_err() {
            assert!(std::env::var_os("QY_FFMPEG_REQUIRED").is_none());
            return;
        }
        let path = dir.join(format!("{name}.mp3"));
        let input = format!("anoisesrc=c=pink:r={rate}:a=0.4:d=4");
        let mut args = vec!["-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i", &input];
        args.extend_from_slice(&["-ac", "2", "-c:a", "libmp3lame"]);
        args.extend_from_slice(extra);
        args.push(path.to_str().unwrap());
        run(&args);
        let source = std::fs::read(&path).unwrap();
        let total = decode(&mut make(), &source, Chunking::Whole)
            .unwrap()
            .frames() as u64;
        let targets = [
            0,
            1,
            575,
            576,
            577,
            1151,
            1152,
            1153,
            total / 3,
            total / 2 + 7,
            total - 1,
        ];
        assert_eq!(
            qy_testkit::check_seek(make, &source, &targets),
            Ok(qy_testkit::SeekSupport::Supported),
            "{name}"
        );
    }
    std::fs::remove_dir_all(dir).unwrap();
}
