use crate::{Result, checked, fail, json, root, sha};
use serde_json::json;
use std::{fs, path::Path, process::Command};
fn ffmpeg(args: &[String]) -> Result<()> {
    checked(
        Command::new("ffmpeg")
            .args(["-v", "error", "-y"])
            .args(args),
    )?;
    Ok(())
}
pub fn seed_base(destination: Option<&Path>) -> Result<()> {
    let out = destination
        .map(Path::to_path_buf)
        .unwrap_or_else(|| root().join("fuzz/corpus/lite_decode"));
    fs::create_dir_all(&out)?;
    let mut count = 0;
    for (directory, label) in [
        ("qy-codec-wav", "wav"),
        ("qy-codec-wav/float", "wav-float"),
        ("qy-codec-aiff", "aiff"),
        ("qy-codec-flac", "flac"),
    ] {
        for entry in fs::read_dir(root().join("tests/fixtures/base").join(directory))? {
            let entry = entry?;
            let path = entry.path();
            if !matches!(
                path.extension().and_then(|s| s.to_str()),
                Some("wav" | "aiff" | "aifc" | "flac")
            ) || entry.metadata()?.len() > 65535
            {
                continue;
            }
            let mut bytes = vec![71];
            bytes.extend(fs::read(path)?);
            fs::write(
                out.join(format!("{label}-{}", entry.file_name().to_string_lossy())),
                bytes,
            )?;
            count += 1;
        }
    }
    println!(
        "seeded {count} upstream basic-format files into {}",
        out.display()
    );
    Ok(())
}
pub fn generate(codec: &str, destination: Option<&Path>) -> Result<()> {
    if !["alac", "aac", "mp3"].contains(&codec) {
        return Err(fail("unknown fixture codec"));
    }
    let out = destination
        .map(Path::to_path_buf)
        .unwrap_or_else(|| root().join(format!("crates/qy-codec-{codec}/tests/fixtures")));
    fs::create_dir_all(&out)?;
    let temp = std::env::temp_dir().join(format!("qy-{codec}-fixtures-{}", std::process::id()));
    fs::create_dir_all(&temp)?;
    let raw = temp.join("input.raw");
    let reference = temp.join("reference.raw");
    let version = String::from_utf8(checked(Command::new("ffmpeg").arg("-version"))?.stdout)?
        .lines()
        .next()
        .unwrap_or("")
        .to_string();
    let mut rows = vec![];
    if codec == "alac" {
        for depth in [16u32, 24] {
            for channels in [1u32, 2] {
                for rate in [44100u32, 192000] {
                    let stem = format!("alac{depth}_{channels}ch_{rate}");
                    let mut samples = vec![];
                    let mut expected = vec![];
                    let mut rng = 0x31415926u32;
                    for i in 0..4607 {
                        for ch in 0..channels {
                            rng ^= rng << 13;
                            rng ^= rng >> 17;
                            rng ^= rng << 5;
                            let v = if i < 4096 {
                                ((f64::from(i) * 0.041 + f64::from(ch) * 0.2).sin()
                                    * f64::from((1i32 << (depth - 1)) - 1)
                                    * 0.81) as i32
                            } else {
                                (rng & ((1 << depth) - 1)) as i32 - (1 << (depth - 1))
                            };
                            samples.extend_from_slice(&v.to_le_bytes()[..depth as usize / 8]);
                            expected.extend(v.to_le_bytes());
                        }
                    }
                    fs::write(&raw, samples)?;
                    fs::write(out.join(format!("{stem}.s32le")), &expected)?;
                    for fast in [true, false] {
                        let name = format!("{stem}{}.m4a", if fast { "" } else { "_tail" });
                        let mut args = vec![
                            "-f".into(),
                            format!("s{depth}le"),
                            "-ar".into(),
                            rate.to_string(),
                            "-ac".into(),
                            channels.to_string(),
                            "-i".into(),
                            raw.display().to_string(),
                            "-c:a".into(),
                            "alac".into(),
                        ];
                        if fast {
                            args.extend(["-movflags".into(), "+faststart".into()]);
                        }
                        args.push(out.join(&name).display().to_string());
                        ffmpeg(&args)?;
                        rows.push(json!({"file":name,"reference":format!("{stem}.s32le"),"channels":channels,"bits":depth,"rate":rate,"frames":4607,"moov_first":fast,"sha256":sha(&fs::read(out.join(name))?),"reference_sha256":sha(&expected)}));
                    }
                }
            }
        }
    } else {
        let configs = if codec == "aac" {
            vec![(44100u32, 1usize), (48000, 2)]
        } else {
            vec![(44100, 2), (22050, 1), (8000, 2)]
        };
        for (rate, channels) in configs {
            let mut source = vec![];
            for i in 0..4097 {
                for ch in 0..channels {
                    let v = if i == 1001 {
                        24000 - ch as i32 * 11000
                    } else if i < 257 {
                        0
                    } else {
                        ((i * (173 + ch * 41)) % 20001) as i32 - 10000
                    };
                    source.extend((v as i16).to_le_bytes());
                }
            }
            fs::write(&raw, source)?;
            for gapless in if codec == "mp3" {
                vec![false, true]
            } else {
                vec![false]
            } {
                let stem = format!(
                    "{codec}_{channels}ch_{rate}{}",
                    if gapless { "_gapless" } else { "" }
                );
                let encoded = out.join(format!(
                    "{stem}.{}",
                    if codec == "aac" { "aac" } else { "mp3" }
                ));
                let mut args = vec![
                    "-f".into(),
                    "s16le".into(),
                    "-ar".into(),
                    rate.to_string(),
                    "-ac".into(),
                    channels.to_string(),
                    "-i".into(),
                    raw.display().to_string(),
                    "-c:a".into(),
                ];
                if codec == "aac" {
                    args.extend(
                        [
                            "aac",
                            "-profile:a",
                            "aac_low",
                            "-aac_pns",
                            "0",
                            "-f",
                            "adts",
                        ]
                        .map(str::to_string),
                    );
                } else {
                    args.extend(
                        [
                            "libmp3lame",
                            "-b:a",
                            if rate >= 32000 { "128k" } else { "32k" },
                            "-write_xing",
                            if gapless { "1" } else { "0" },
                            "-id3v2_version",
                            if gapless { "4" } else { "0" },
                        ]
                        .map(str::to_string),
                    );
                }
                args.push(encoded.display().to_string());
                ffmpeg(&args)?;
                if codec == "aac" {
                    for fast in [true, false] {
                        let mut args = vec![
                            "-i".into(),
                            encoded.display().to_string(),
                            "-c:a".into(),
                            "copy".into(),
                            "-movie_timescale".into(),
                            rate.to_string(),
                        ];
                        if fast {
                            args.extend(["-movflags".into(), "+faststart".into()]);
                        }
                        args.push(
                            out.join(format!("{stem}{}.m4a", if fast { "" } else { "_tail" }))
                                .display()
                                .to_string(),
                        );
                        ffmpeg(&args)?;
                    }
                }
                ffmpeg(&[
                    "-i".into(),
                    encoded.display().to_string(),
                    "-f".into(),
                    "s32le".into(),
                    reference.display().to_string(),
                ])?;
                let pcm: Vec<u8> = fs::read(&reference)?
                    .chunks_exact(4)
                    .flat_map(|b| (i32::from_le_bytes([b[0], b[1], b[2], b[3]]) >> 8).to_le_bytes())
                    .collect();
                fs::write(out.join(format!("{stem}.s32le")), pcm)?;
            }
        }
    }
    let mut files = serde_json::Map::new();
    for entry in fs::read_dir(&out)? {
        let entry = entry?;
        let path = entry.path();
        if path.extension().is_some_and(|s| s == "json") || !path.is_file() {
            continue;
        }
        let bytes = fs::read(&path)?;
        files.insert(
            entry.file_name().to_string_lossy().into_owned(),
            json!({"bytes":bytes.len(),"sha256":sha(&bytes)}),
        );
    }
    let value = if codec == "alac" {
        json!({"generator":"cargo xtask gen-fixtures alac","encoder":version,"files":rows})
    } else {
        json!({"generator":format!("cargo xtask gen-fixtures {codec}"),"reference":version,"source_frames":4097,"source_leading_silence_frames":257,"representation":"right-aligned signed24 in little-endian i32","files":files})
    };
    json(&out.join("manifest.json"), &value)?;
    fs::remove_dir_all(temp)?;
    println!("generated {codec} fixtures: {}", out.display());
    Ok(())
}
