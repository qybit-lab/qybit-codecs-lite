use crate::{Result, arg, checked, fail, json, md5, measure, option, root, sha};
use serde_json::json;
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};
const BASE: &str = "https://standards.iso.org/iso-iec/14496/-26/ed-2/en/";
const MANIFEST: &str = "mpeg4audio-conformance2ndEd_20230125.md5";
const SHA: &str = "865521883bbc19db177c71c00fcb57bd3619a8ae73a05a21532c3fc22cc13e92";
fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .try_proxy_from_env(true)
        .timeout(Duration::from_secs(60))
        .build()
}
struct Response {
    status: u16,
    range: Option<String>,
    bytes: Vec<u8>,
}
fn request(client: &ureq::Agent, url: &str, range: Option<&str>, limit: u64) -> Result<Response> {
    if std::env::var_os("QY_HTTP_TRACE").is_some() {
        eprintln!("HTTP {url}, {}", range.unwrap_or("manifest"));
    }
    let mut req = client.get(url).set("Accept-Encoding", "identity");
    if let Some(value) = range {
        req = req.set("Range", value);
    }
    let response = req.call()?;
    let (status, content_range) = (
        response.status(),
        response.header("Content-Range").map(str::to_string),
    );
    let mut bytes = vec![];
    response
        .into_reader()
        .take(limit + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(fail("oversized HTTP response"));
    }
    Ok(Response {
        status,
        range: content_range,
        bytes,
    })
}
fn manifest(root: &Path, download: bool) -> Result<BTreeMap<String, String>> {
    let path = root.join(MANIFEST);
    if download && !path.exists() {
        let bytes = request(
            &agent(),
            &format!("{BASE}{MANIFEST}"),
            None,
            8 * 1024 * 1024,
        )?
        .bytes;
        if sha(&bytes) != SHA {
            return Err(fail(
                "downloaded ISO checksum manifest does not match pinned SHA256",
            ));
        }
        fs::create_dir_all(root)?;
        fs::write(&path, bytes)?;
    }
    let bytes = fs::read(path)?;
    if sha(&bytes) != SHA {
        return Err(fail("unexpected ISO checksum manifest"));
    }
    let mut entries = BTreeMap::new();
    for line in std::str::from_utf8(&bytes)?.lines() {
        let (digest, name) = line
            .split_once(char::is_whitespace)
            .ok_or_else(|| fail("invalid MD5 manifest line"))?;
        entries.insert(
            name.trim().trim_start_matches("./").to_string(),
            digest.to_string(),
        );
    }
    Ok(entries)
}
struct Remote {
    agent: ureq::Agent,
    url: String,
    size: u64,
    position: u64,
    cache_at: u64,
    cache: Vec<u8>,
    transferred: u64,
}
impl Read for Remote {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        let mut n = output.len().min((self.size - self.position) as usize);
        if n == 0 {
            return Ok(0);
        }
        if n > 8 * 1024 * 1024 {
            return Err(io::Error::other("oversized HTTP range refused"));
        }
        if self.position >= self.cache_at && self.position < self.cache_at + self.cache.len() as u64
        {
            // Read may return a partial buffer. Reuse bytes through the cache
            // boundary instead of redownloading overlapping ranges.
            n = n.min((self.cache_at + self.cache.len() as u64 - self.position) as usize);
        } else {
            let payload = n >= 8192;
            let a = if payload {
                self.position
            } else {
                self.position / 65536 * 65536
            };
            let ahead = if payload { 262144 } else { 65536 };
            let b = self.size.min((a + ahead).max(self.position + n as u64));
            let expected = format!("bytes {a}-{}/{size}", b - 1, size = self.size);
            let response = request(
                &self.agent,
                &self.url,
                Some(&format!("bytes={a}-{}", b - 1)),
                b - a,
            )
            .map_err(|e| io::Error::other(e.to_string()))?;
            if response.status != 206 || response.range.as_deref() != Some(expected.as_str()) {
                return Err(io::Error::other(
                    "server did not honor exact HTTP range; whole archive refused",
                ));
            }
            let bytes = response.bytes;
            if bytes.len() as u64 != b - a {
                return Err(io::Error::other("wrong HTTP range size"));
            }
            self.transferred += bytes.len() as u64;
            self.cache_at = a;
            self.cache = bytes;
        }
        let start = (self.position - self.cache_at) as usize;
        output[..n].copy_from_slice(&self.cache[start..start + n]);
        self.position += n as u64;
        Ok(n)
    }
}
impl Seek for Remote {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        let p = match position {
            SeekFrom::Start(v) => i128::from(v),
            SeekFrom::End(v) => i128::from(self.size) + i128::from(v),
            SeekFrom::Current(v) => i128::from(self.position) + i128::from(v),
        };
        if p < 0 || p > i128::from(self.size) {
            return Err(io::Error::other("invalid archive seek"));
        }
        self.position = p as u64;
        Ok(self.position)
    }
}
pub fn fetch(args: &[String]) -> Result<()> {
    let category = arg(args, 0)?;
    let size = match category {
        "referencesWav" => 9849662301,
        "compressedMp4" => 1207540409,
        "compressedMpeg12" => 2106076,
        _ => return Err(fail("unknown ISO archive")),
    };
    let root = option(args, "--root")
        .map(PathBuf::from)
        .unwrap_or_else(|| root().join("docs/specs/local/iso-vectors"));
    let hashes = manifest(&root, true)?;
    let names: Vec<_> = args
        .iter()
        .skip(1)
        .take_while(|s| !s.starts_with("--"))
        .collect();
    if names.is_empty() {
        return Err(fail("supply ISO member basenames"));
    }
    let url = format!("{BASE}{category}.zip");
    let mut remote = Remote {
        agent: agent(),
        url: url.clone(),
        size,
        position: 0,
        cache_at: 0,
        cache: vec![],
        transferred: 0,
    };
    let out = root.join("members").join(category);
    fs::create_dir_all(&out)?;
    let mut archive = zip::ZipArchive::new(&mut remote)?;
    let mut records = vec![];
    for name in names {
        if Path::new(name).file_name().and_then(|s| s.to_str()) != Some(name.as_str())
            || name == "."
            || name == ".."
        {
            return Err(fail("supply basenames only"));
        }
        let key = format!(
            "{category}/{}{name}",
            if category == "compressedMpeg12" {
                "add-opt/"
            } else {
                ""
            }
        );
        let expected = hashes
            .get(&key)
            .ok_or_else(|| fail("member missing from official manifest"))?;
        let target = out.join(name);
        if target.exists() && md5(&fs::read(&target)?) == *expected {
            println!("verified cached {name}");
            continue;
        }
        // Search central-directory metadata only. Opening every member would
        // issue remote reads across the entire multi-GB reference archive.
        let found: Vec<String> = archive
            .file_names()
            .filter(|member| {
                Path::new(member).file_name().and_then(|s| s.to_str()) == Some(name.as_str())
            })
            .map(str::to_string)
            .collect();
        if found.len() != 1 {
            return Err(fail("ambiguous/missing member in archive"));
        }
        let mut file = archive.by_name(&found[0])?;
        let declared = file.size();
        let member = file.name().to_string();
        if declared > 50 * 1024 * 1024 {
            return Err(fail("oversized member refused"));
        }
        let mut bytes = vec![];
        file.by_ref()
            .take(50 * 1024 * 1024 + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 != declared || md5(&bytes) != *expected {
            return Err(fail(format!("official checksum mismatch {name}")));
        }
        fs::write(target, &bytes)?;
        records.push(json!({"file":name,"member":member,"source":url,"bytes":bytes.len(),"md5":expected,"sha256":sha(&bytes)}));
        println!("verified {name}: {} bytes", bytes.len());
    }
    drop(archive);
    if !records.is_empty() {
        let log = out.join("sources.json");
        let previous: Vec<serde_json::Value> = if log.exists() {
            serde_json::from_slice(&fs::read(&log)?)?
        } else {
            vec![]
        };
        let mut merged = BTreeMap::new();
        for record in previous.into_iter().chain(records) {
            let key = record["file"]
                .as_str()
                .ok_or_else(|| fail("invalid source log"))?
                .to_string();
            merged.insert(key, record);
        }
        json(&log, &json!(merged.into_values().collect::<Vec<_>>()))?;
    }
    println!(
        "HTTP bytes transferred: {}; archive bytes: {size}",
        remote.transferred
    );
    Ok(())
}
fn cargo() -> Command {
    let mut c = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    c.current_dir(root());
    c
}
pub fn verify(args: &[String]) -> Result<()> {
    let codec = arg(args, 0)?;
    if !["aac", "mp3"].contains(&codec) {
        return Err(fail("verify-iso requires aac/mp3"));
    }
    let vectors = option(args, "--vectors")
        .map(PathBuf::from)
        .unwrap_or_else(|| root().join("docs/specs/local/iso-vectors"));
    let output = option(args, "--output")
        .map(PathBuf::from)
        .unwrap_or_else(|| root().join(format!("docs/specs/local/{codec}-verification")));
    let hashes = manifest(&vectors, false)?;
    fs::create_dir_all(&output)?;
    let package = format!("qy-codec-{codec}");
    let example = if codec == "aac" {
        "decode"
    } else {
        "decode_mp3"
    };
    checked(cargo().args([
        "build",
        "--offline",
        "--locked",
        "--release",
        "-p",
        &package,
        "--example",
        example,
    ]))?;
    let cases = if codec == "aac" {
        vec![
            ("al00_44", "rms", 2048, 0, None),
            ("al01_44", "rms", 2048, 0, None),
            ("al02_44", "rms", 2048, 0, None),
            ("al18_44", "pns1", 0, 0, None),
            ("al19_44", "pns23", 0, 0, None),
        ]
    } else {
        vec![
            ("l3_10101", "rms", 0, 1152, None),
            ("l3_10206", "rms", 0, 0, Some(41472)),
            ("l3_20248", "rms", 0, 0, None),
            ("l3_25204", "rms", 0, 0, None),
        ]
    };
    let mut reports = vec![];
    for (stem, mode, delay, tail, truncated) in cases {
        let category = if codec == "aac" {
            "compressedMp4"
        } else {
            "compressedMpeg12"
        };
        let ext = if codec == "aac" { "mp4" } else { "mpg" };
        let source = vectors.join(format!("members/{category}/{stem}.{ext}"));
        let reference = vectors.join(format!("members/referencesWav/{stem}.wav"));
        for (path, key) in [
            (
                &source,
                format!(
                    "{category}/{}{stem}.{ext}",
                    if codec == "mp3" { "add-opt/" } else { "" }
                ),
            ),
            (&reference, format!("referencesWav/{stem}.wav")),
        ] {
            if hashes.get(&key) != Some(&md5(&fs::read(path)?)) {
                return Err(fail(format!("official checksum mismatch {key}")));
            }
        }
        let actual = output.join(format!("{stem}.s32le"));
        let result = cargo()
            .args([
                "run",
                "--offline",
                "--locked",
                "--release",
                "-p",
                &package,
                "--example",
                example,
                "--",
            ])
            .arg(&source)
            .arg(&actual)
            .output()?;
        if let Some(offset) = truncated {
            if result.status.code() != Some(1)
                || !String::from_utf8_lossy(&result.stderr)
                    .contains(&format!("offset {offset}: Truncated; Some(Truncated)"))
            {
                return Err(fail("expected the original vector's truncated final frame"));
            }
        } else if !result.status.success() {
            return Err(fail(String::from_utf8_lossy(&result.stderr)));
        }
        let mut report = measure::check(&actual, &reference, mode, delay, tail)?;
        if report["passed"] != true {
            return Err(fail(format!("ISO numerical check failed {stem}: {report}")));
        }
        report["vector"] = json!(stem);
        report["expected_terminal"] = json!(if truncated.is_some() {
            "Truncated"
        } else {
            "End"
        });
        json(&output.join(format!("{stem}.json")), &report)?;
        println!("{stem}: passed");
        reports.push(report);
    }
    json(&output.join("selected-iso-results.json"), &json!(reports))?;
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn remote_reads_reuse_the_cache_boundary_and_bound_seeks() -> Result<()> {
        let mut remote = Remote {
            agent: agent(),
            url: String::new(),
            size: 16,
            position: 10,
            cache_at: 8,
            cache: vec![8, 9, 10, 11],
            transferred: 0,
        };
        let mut output = [0; 8];
        assert_eq!(remote.read(&mut output)?, 2);
        assert_eq!(&output[..2], &[10, 11]);
        assert_eq!(remote.seek(SeekFrom::Current(-3))?, 9);
        assert_eq!(remote.read(&mut output)?, 3);
        assert_eq!(&output[..3], &[9, 10, 11]);
        assert_eq!(remote.seek(SeekFrom::End(0))?, 16);
        assert_eq!(remote.read(&mut output)?, 0);
        assert!(remote.seek(SeekFrom::End(1)).is_err());
        assert!(remote.seek(SeekFrom::Current(-17)).is_err());
        assert_eq!(remote.transferred, 0);
        Ok(())
    }
}
