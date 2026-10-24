//! Local release packaging. No publishing or network access.
use crate::{Result, checked, fail, json, root, sha};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{Read, Write},
    path::Path,
    process::Command,
};
use zip::{CompressionMethod, ZipWriter, write::FileOptions};

fn field(bytes: &[u8], at: usize, len: usize) -> Result<&[u8]> {
    bytes
        .get(at..at.checked_add(len).ok_or("binary offset overflow")?)
        .ok_or_else(|| fail("truncated executable"))
}
fn u16le(b: &[u8], at: usize) -> Result<u16> {
    let x = field(b, at, 2)?;
    Ok(u16::from_le_bytes([x[0], x[1]]))
}
fn u32le(b: &[u8], at: usize) -> Result<u32> {
    let x = field(b, at, 4)?;
    Ok(u32::from_le_bytes([x[0], x[1], x[2], x[3]]))
}
fn u64le(b: &[u8], at: usize) -> Result<u64> {
    let x = field(b, at, 8)?;
    Ok(u64::from_le_bytes([
        x[0], x[1], x[2], x[3], x[4], x[5], x[6], x[7],
    ]))
}
fn offset(n: u64) -> Result<usize> {
    Ok(usize::try_from(n)?)
}

fn validate(bytes: &[u8], windows: bool, gui: bool) -> Result<()> {
    if windows {
        if field(bytes, 0, 2)? != b"MZ" {
            return Err(fail("expected Windows PE executable"));
        }
        let pe = usize::try_from(u32le(bytes, 0x3c)?)?;
        if field(bytes, pe, 4)? != b"PE\0\0" || u16le(bytes, pe + 4)? != 0x8664 {
            return Err(fail("expected x86_64 Windows PE"));
        }
        let opt = pe + 24;
        if u16le(bytes, pe + 20)? < 70 || u16le(bytes, opt)? != 0x20b {
            return Err(fail("expected PE32+ optional header"));
        }
        if u16le(bytes, opt + 68)? != if gui { 2 } else { 3 } {
            return Err(fail("wrong Windows GUI/console subsystem"));
        }
    } else {
        if field(bytes, 0, 6)? != b"\x7fELF\x02\x01" || u16le(bytes, 18)? != 62 {
            return Err(fail("expected little-endian x86_64 ELF"));
        }
        let base = offset(u64le(bytes, 32)?)?;
        let stride = usize::from(u16le(bytes, 54)?);
        let count = usize::from(u16le(bytes, 56)?);
        if stride < 56 || count == 0 {
            return Err(fail("invalid ELF program headers"));
        }
        for i in 0..count {
            let at = base
                .checked_add(i.checked_mul(stride).ok_or("ELF overflow")?)
                .ok_or("ELF overflow")?;
            let h = field(bytes, at, stride)?;
            match u32le(h, 0)? {
                3 => {
                    return Err(fail(
                        "Linux release has a dynamic interpreter; build the musl target",
                    ));
                }
                2 => {
                    let start = offset(u64le(h, 8)?)?;
                    let len = offset(u64le(h, 32)?)?;
                    let dynamic = field(bytes, start, len)?;
                    for entry in dynamic.chunks_exact(16) {
                        match u64le(entry, 0)? {
                            0 => break,
                            1 => return Err(fail("Linux release has DT_NEEDED dependencies")),
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }
    }
    Ok(())
}

fn upstream() -> Result<String> {
    let lock = fs::read_to_string(root().join("Cargo.lock"))?;
    let sources: BTreeSet<_> = lock
        .lines()
        .filter_map(|line| {
            line.strip_prefix("source = \"git+https://github.com/qybit-lab/qybit?")
                .and_then(|s| s.strip_suffix('"'))
        })
        .collect();
    if sources.len() != 1 {
        return Err(fail("release must use one locked QyBit Git source"));
    }
    let source = sources.iter().next().ok_or("missing upstream source")?;
    if !source.starts_with("tag=v0.1.0#") {
        return Err(fail("unexpected QyBit interface tag"));
    }
    Ok(format!("https://github.com/qybit-lab/qybit?{source}"))
}

fn instructions(windows: bool) -> String {
    let gui = if windows {
        "qybit-lite-gui.exe"
    } else {
        "./qybit-lite-gui"
    };
    let cli = if windows {
        ".\\qybit-lite.exe"
    } else {
        "./qybit-lite"
    };
    format!(
        "QyBit Lite {}\n\n双击/运行 {gui} 打开图形界面，再添加音乐文件。\n\n命令行：\n  {cli} --help\n  {cli} list-devices\n  {cli} --device \"设备ID或hw设备名\" \"music.m4a\"\n  {cli} decode \"music.m4a\" \"music.wav\"\n\n格式：基础 WAV/FLAC/AIFF，Lite ALAC/M4A、AAC-LC/M4A/ADTS、MP3。\nM4A前置/尾置索引均支持；尾置索引需要可定位存储。\nAAC仅LC，不包含HE-AAC；MP3仅Layer III；详细范围见 SUPPORTED.md。\n\n播放不需要Rust、Python或FFmpeg；FFmpeg仅用于开发参考测试。\n设备不支持源参数时明确拒绝，不重采样或静默降低精度。\n本包只适用于文件名标明的平台和架构；其他系统需从源码构建并适配。\nLinux GUI需要X11（Wayland会话可使用XWayland）及系统字体。\n\nWindows硬件/WASAPI、Linux真实声卡与MCU实物仍需在实际设备上验收。\n帮助文本目前沿用上游的qybit程序名；这里的文件名才是本包启动程序。\n",
        env!("CARGO_PKG_VERSION")
    )
}

pub fn package(args: &[String]) -> Result<()> {
    let target = args.first().ok_or("package requires a target triple")?;
    let (platform, windows) = match target.as_str() {
        "x86_64-pc-windows-gnu" | "x86_64-pc-windows-msvc" => ("windows-x86_64", true),
        "x86_64-unknown-linux-musl" => ("linux-x86_64", false),
        _ => {
            return Err(fail(
                "no release profile for this target (decoder portability is unchanged)",
            ));
        }
    };
    let mut bin = root().join("target").join(target).join("release");
    let mut out = root().join("dist");
    let mut options = args[1..].chunks_exact(2);
    for pair in &mut options {
        match pair[0].as_str() {
            "--bin-dir" => bin = Path::new(&pair[1]).to_path_buf(),
            "--output" => out = Path::new(&pair[1]).to_path_buf(),
            _ => return Err(fail("unknown package option")),
        }
    }
    if !options.remainder().is_empty() {
        return Err(fail("package option requires a value"));
    }
    let extension = if windows { ".exe" } else { "" };
    let mut files = Vec::new();
    for (name, gui) in [("qybit-lite", false), ("qybit-lite-gui", true)] {
        let name = format!("{name}{extension}");
        let bytes = fs::read(bin.join(&name))?;
        validate(&bytes, windows, gui)?;
        files.push((name, bytes, true));
    }
    files.push((
        "开始使用.txt".into(),
        instructions(windows).into_bytes(),
        false,
    ));
    files.push((
        "SUPPORTED.md".into(),
        fs::read(root().join("docs/support-matrix.md"))?,
        false,
    ));
    let revision = checked(
        Command::new("git")
            .current_dir(root())
            .args(["rev-parse", "HEAD"]),
    )
    .ok()
    .and_then(|o| String::from_utf8(o.stdout).ok())
    .map(|s| s.trim().to_string());
    let entries: Vec<_> = files
        .iter()
        .map(|(name, bytes, _)| {
            serde_json::json!({
                "name":name, "bytes":bytes.len(), "sha256":sha(bytes)
            })
        })
        .collect();
    let manifest = serde_json::json!({
        "product":"QyBit Lite", "version":env!("CARGO_PKG_VERSION"), "target":target,
        "source_revision":revision, "upstream":upstream()?, "files":entries,
        "validation_scope":"See delivery report; build, compatibility-layer and hardware validation are distinct."
    });
    files.push((
        "manifest.json".into(),
        format!("{}\n", serde_json::to_string_pretty(&manifest)?).into_bytes(),
        false,
    ));
    let sums = files
        .iter()
        .map(|(name, b, _)| format!("{}  {name}\n", sha(b)))
        .collect::<String>();
    files.push(("SHA256SUMS".into(), sums.into_bytes(), false));
    fs::create_dir_all(&out)?;
    let path = out.join(format!(
        "qybit-lite-{}-{platform}.zip",
        env!("CARGO_PKG_VERSION")
    ));
    let mut zip = ZipWriter::new(fs::File::create(&path)?);
    for (name, bytes, executable) in files {
        zip.start_file(
            name,
            FileOptions::default()
                .compression_method(CompressionMethod::Deflated)
                .unix_permissions(if executable { 0o755 } else { 0o644 }),
        )?;
        zip.write_all(&bytes)?;
    }
    zip.finish()?;
    json(&out.join(format!("{platform}-manifest.json")), &manifest)?;
    println!("{}\nSHA256 {}", path.display(), sha(&fs::read(&path)?));
    Ok(())
}

pub fn verify(path: &Path) -> Result<()> {
    let mut archive = zip::ZipArchive::new(fs::File::open(path)?)?;
    let mut files = BTreeMap::new();
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        let name = entry.name().to_string();
        if entry.size() > 64 * 1024 * 1024
            || name.contains(['/', '\\'])
            || files.contains_key(&name)
        {
            return Err(fail("invalid or duplicate release entry"));
        }
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes)?;
        files.insert(name, bytes);
    }
    let manifest: serde_json::Value =
        serde_json::from_slice(files.get("manifest.json").ok_or("missing manifest")?)?;
    let target = manifest["target"].as_str().ok_or("missing target")?;
    let windows = match target {
        "x86_64-pc-windows-msvc" | "x86_64-pc-windows-gnu" => true,
        "x86_64-unknown-linux-musl" => false,
        _ => return Err(fail("unknown release target")),
    };
    let mut declared = BTreeSet::new();
    for item in manifest["files"].as_array().ok_or("missing file list")? {
        let name = item["name"].as_str().ok_or("missing file name")?;
        if !declared.insert(name.to_string()) {
            return Err(fail("duplicate manifest entry"));
        }
        let bytes = files.get(name).ok_or("manifest file absent")?;
        if item["bytes"].as_u64() != Some(bytes.len() as u64)
            || item["sha256"].as_str() != Some(sha(bytes).as_str())
        {
            return Err(fail("manifest digest/length mismatch"));
        }
    }
    if declared.len() != 4 || files.len() != 6 {
        return Err(fail("incomplete or unexpected release content"));
    }
    let ext = if windows { ".exe" } else { "" };
    for (base, gui) in [("qybit-lite", false), ("qybit-lite-gui", true)] {
        validate(
            files
                .get(&format!("{base}{ext}"))
                .ok_or("release executable absent")?,
            windows,
            gui,
        )?;
    }
    for name in ["开始使用.txt", "SUPPORTED.md"] {
        if !declared.contains(name) {
            return Err(fail("release instructions absent"));
        }
    }
    let sums = String::from_utf8(files.get("SHA256SUMS").ok_or("missing checksums")?.clone())?;
    let mut listed = BTreeSet::new();
    for line in sums.lines() {
        let (digest, name) = line.split_once("  ").ok_or("bad checksum line")?;
        if !listed.insert(name)
            || name == "SHA256SUMS"
            || sha(files.get(name).ok_or("checksum file absent")?) != digest
        {
            return Err(fail("release checksum mismatch"));
        }
    }
    if listed.len() != files.len() - 1 {
        return Err(fail("incomplete checksum coverage"));
    }
    println!(
        "verified {}: {target}, {} files",
        path.display(),
        files.len()
    );
    Ok(())
}

/// Run the actual native release CLI against fixed independent PCM references.
/// Works on both Windows runners and Linux; no reference executable is invoked.
pub fn smoke(args: &[String]) -> Result<()> {
    let executable = fs::canonicalize(args.first().ok_or("smoke requires a CLI executable")?)?;
    let out = crate::option(args, "--output")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| root().join("dist/smoke"));
    fs::create_dir_all(&out)?;
    let help = checked(Command::new(&executable).arg("--help"))?;
    let text = String::from_utf8(help.stdout)?;
    if !text.contains("ALAC / AAC-LC / MP3") {
        return Err(fail("release help omits Lite formats"));
    }
    let mut cases = Vec::new();
    for bits in [16, 24] {
        for ch in [1, 2] {
            for rate in [44100, 192000] {
                let stem = format!("alac{bits}_{ch}ch_{rate}");
                for suffix in ["", "_tail"] {
                    cases.push(("alac", stem.clone(), suffix, "m4a", bits, ch));
                }
            }
        }
    }
    for (stem, ch) in [("aac_1ch_44100", 1), ("aac_2ch_48000", 2)] {
        for (suffix, ext) in [("", "aac"), ("", "m4a"), ("_tail", "m4a")] {
            cases.push(("aac", stem.to_string(), suffix, ext, 24, ch));
        }
    }
    for (stem, ch) in [
        ("mp3_1ch_22050", 1),
        ("mp3_2ch_44100", 2),
        ("mp3_2ch_8000", 2),
    ] {
        for suffix in ["", "_gapless"] {
            cases.push(("mp3", stem.to_string(), suffix, "mp3", 24, ch));
        }
    }
    let mut results = Vec::new();
    for (codec, stem, suffix, ext, bits, channels) in cases {
        let fixtures = root().join(format!("crates/qy-codec-{codec}/tests/fixtures"));
        let name = format!("{stem}{suffix}.{ext}");
        let input = fixtures.join(&name);
        let output = out.join(format!("{name}.wav"));
        let result = checked(
            Command::new(&executable)
                .arg("decode")
                .arg(&input)
                .arg(&output),
        )?;
        if codec != "alac" && !String::from_utf8(result.stdout)?.contains("有损") {
            return Err(fail(format!("{name}: release report omits lossy marking")));
        }
        let reference = fs::read(fixtures.join(format!(
            "{stem}{}.s32le",
            if codec == "mp3" { suffix } else { "" }
        )))?;
        let expected: Vec<i32> = reference
            .chunks_exact(4)
            .map(|b| i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
            .collect();
        let rate: u32 = stem
            .rsplit('_')
            .next()
            .ok_or("missing fixture rate")?
            .parse()?;
        let actual = wav_samples(&fs::read(&output)?, bits, channels, rate)?;
        if actual.len() != expected.len() || actual.is_empty() {
            return Err(fail(format!("{name}: wrong release sample count")));
        }
        let mut rms = vec![0.0; channels];
        let mut peak = vec![0.0f64; channels];
        for (i, (&a, &b)) in actual.iter().zip(&expected).enumerate() {
            if codec == "alac" && a != b {
                return Err(fail(format!("{name}: lossless sample mismatch at {i}")));
            }
            let e = (f64::from(a) - f64::from(b)) / 8388608.0;
            rms[i % channels] += e * e;
            peak[i % channels] = peak[i % channels].max(e.abs());
        }
        for ch in 0..channels {
            rms[ch] = (rms[ch] / (actual.len() / channels) as f64).sqrt();
            if codec != "alac"
                && (rms[ch] >= 2f64.powi(-15) / 12f64.sqrt() || peak[ch] > 2f64.powi(-14))
            {
                return Err(fail(format!(
                    "{name}: channel {ch} exceeds original RMS/peak limits"
                )));
            }
        }
        results.push(
            serde_json::json!({"file":name,"frames":actual.len()/channels,
            "reference_sha256":sha(&reference),"rms":rms,"peak":peak,"passed":true}),
        );
    }
    // A malformed file must fail, rather than succeeding or producing invented PCM.
    let bad = out.join("malformed.m4a");
    fs::write(&bad, b"\0\0\0\x08ftyp")?;
    if Command::new(&executable)
        .arg("decode")
        .arg(&bad)
        .arg(out.join("bad.wav"))
        .output()?
        .status
        .success()
    {
        return Err(fail("release CLI accepted a malformed M4A"));
    }
    json(
        &out.join("result.json"),
        &serde_json::json!({"executable_sha256":sha(&fs::read(&executable)?),
        "passed":true,"cases":results,"malformed_rejected":true}),
    )?;
    println!(
        "release CLI: {} independent-reference cases passed; malformed input rejected",
        results.len()
    );
    Ok(())
}

fn wav_samples(bytes: &[u8], bits: usize, channels: usize, rate: u32) -> Result<Vec<i32>> {
    if field(bytes, 0, 4)? != b"RIFF" || field(bytes, 8, 4)? != b"WAVE" {
        return Err(fail("CLI did not emit RIFF/WAVE"));
    }
    let mut at = 12usize;
    let mut fmt = false;
    while at.checked_add(8).is_some_and(|end| end <= bytes.len()) {
        let n = usize::try_from(u32le(bytes, at + 4)?)?;
        let b = field(bytes, at + 8, n)?;
        match field(bytes, at, 4)? {
            b"fmt " => {
                let tag = u16le(b, 0)?;
                let pcm = tag == 1
                    || (tag == 0xfffe
                        && u16le(b, 16)? >= 22
                        && usize::from(u16le(b, 18)?) == bits
                        && field(b, 24, 16)? == b"\x01\0\0\0\0\0\x10\0\x80\0\0\xaa\0\x38\x9b\x71");
                if !pcm
                    || usize::from(u16le(b, 2)?) != channels
                    || usize::from(u16le(b, 14)?) != bits
                    || u32le(b, 4)? != rate
                {
                    return Err(fail("unexpected release WAV representation"));
                }
                fmt = true;
            }
            b"data" => {
                if !fmt || b.len() % (bits / 8 * channels) != 0 {
                    return Err(fail("invalid release WAV data"));
                }
                return Ok(b
                    .chunks_exact(bits / 8)
                    .map(|w| {
                        if bits == 16 {
                            i32::from(i16::from_le_bytes([w[0], w[1]]))
                        } else {
                            i32::from_le_bytes([
                                w[0],
                                w[1],
                                w[2],
                                if w[2] & 128 != 0 { 255 } else { 0 },
                            ])
                        }
                    })
                    .collect());
            }
            _ => {}
        }
        at = at
            .checked_add(8)
            .and_then(|a| a.checked_add(n))
            .and_then(|a| a.checked_add(n & 1))
            .ok_or("WAV overflow")?;
    }
    Err(fail("release WAV has no data"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_missing_truncated_or_wrong_platform_executables() {
        for bytes in [b"".as_slice(), b"MZ", b"\x7fELF\x02\x01"] {
            assert!(validate(bytes, true, false).is_err());
            assert!(validate(bytes, false, false).is_err());
        }
    }
    #[test]
    fn windows_console_and_gui_subsystems_cannot_be_swapped() {
        let mut b = vec![0; 160];
        b[..2].copy_from_slice(b"MZ");
        b[0x3c..0x40].copy_from_slice(&64u32.to_le_bytes());
        b[64..68].copy_from_slice(b"PE\0\0");
        b[68..70].copy_from_slice(&0x8664u16.to_le_bytes());
        b[84..86].copy_from_slice(&70u16.to_le_bytes());
        b[88..90].copy_from_slice(&0x20bu16.to_le_bytes());
        b[156..158].copy_from_slice(&3u16.to_le_bytes());
        assert!(validate(&b, true, false).is_ok());
        assert!(validate(&b, true, true).is_err());
        b[156..158].copy_from_slice(&2u16.to_le_bytes());
        assert!(validate(&b, true, true).is_ok());
        assert!(validate(&b, true, false).is_err());
    }
    #[test]
    fn linux_dynamic_interpreter_is_rejected() {
        let mut b = vec![0; 120];
        b[..6].copy_from_slice(b"\x7fELF\x02\x01");
        b[18..20].copy_from_slice(&62u16.to_le_bytes());
        b[32..40].copy_from_slice(&64u64.to_le_bytes());
        b[54..56].copy_from_slice(&56u16.to_le_bytes());
        b[56..58].copy_from_slice(&1u16.to_le_bytes());
        b[64..68].copy_from_slice(&3u32.to_le_bytes());
        assert!(validate(&b, false, false).is_err());
        b[64..68].copy_from_slice(&1u32.to_le_bytes());
        assert!(validate(&b, false, false).is_ok());
    }
}
