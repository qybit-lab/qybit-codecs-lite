//! std verification host. No Python or production decoder implementation.
#![forbid(unsafe_code)]
mod fixtures;
mod iso;
mod measure;
mod release;
mod tables;
use sha2::{Digest, Sha256};
use std::{
    error::Error,
    fs,
    path::{Path, PathBuf},
    process::Command,
};
type Result<T> = std::result::Result<T, Box<dyn Error>>;
fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap_or_else(|_| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."))
}
fn fail(message: impl Into<String>) -> Box<dyn Error> {
    std::io::Error::other(message.into()).into()
}
fn sha(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
fn md5(bytes: &[u8]) -> String {
    format!("{:x}", md5::Md5::digest(bytes))
}
fn json(path: &Path, value: &serde_json::Value) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, format!("{}\n", serde_json::to_string_pretty(value)?))?;
    Ok(())
}
fn checked(command: &mut Command) -> Result<std::process::Output> {
    let output = command.output()?;
    if !output.status.success() {
        return Err(fail(format!(
            "command failed {command:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        )));
    }
    Ok(output)
}
fn arg(args: &[String], at: usize) -> Result<&str> {
    args.get(at)
        .map(String::as_str)
        .ok_or_else(|| fail("missing argument; run cargo xtask help"))
}
fn option(args: &[String], name: &str) -> Option<String> {
    args.windows(2).find(|a| a[0] == name).map(|a| a[1].clone())
}
fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str).unwrap_or("help") {
        "verify-package" => release::verify(Path::new(arg(&args, 1)?)),
        "smoke" => release::smoke(&args[1..]),
        "package" => release::package(&args[1..]),
        "check-rom" => tables::compare(arg(&args, 1)?, Path::new(arg(&args, 2)?)),
        "gen-aac-tables" => tables::aac(Path::new(arg(&args, 1)?), Path::new(arg(&args, 2)?)),
        "gen-mp3-tables" => tables::mp3(
            Path::new(arg(&args, 1)?),
            Path::new(arg(&args, 2)?),
            Path::new(arg(&args, 3)?),
        ),
        "gen-fixtures" => fixtures::generate(arg(&args, 1)?, args.get(2).map(Path::new)),
        "seed-base" => fixtures::seed_base(args.get(1).map(Path::new)),
        "fetch-iso" => iso::fetch(&args[1..]),
        "verify-iso" => iso::verify(&args[1..]),
        "check-pcm" => {
            let mode = arg(&args, 1)?;
            let actual = Path::new(arg(&args, 2)?);
            let reference = Path::new(arg(&args, 3)?);
            let delay = option(&args, "--delay")
                .unwrap_or_else(|| "0".into())
                .parse()?;
            let tail = option(&args, "--extra-tail")
                .unwrap_or_else(|| "0".into())
                .parse()?;
            let report = measure::check(actual, reference, mode, delay, tail)?;
            if let Some(path) = option(&args, "--report") {
                json(Path::new(&path), &report)?;
            }
            println!("{}", serde_json::to_string_pretty(&report)?);
            if report["passed"] != true {
                return Err(fail("PCM measurement failed"));
            }
            Ok(())
        }
        "help" => {
            println!("cargo xtask verify-package <release.zip>");
            println!("cargo xtask smoke <cli-executable> [--output dir]");
            println!("cargo xtask package <target-triple> [--bin-dir dir] [--output dir]");
            println!("cargo xtask check-rom <aac|mp3> <generated.rs>");
            println!("cargo xtask seed-base [fuzz/corpus/lite_decode]");
            println!(
                "cargo xtask gen-fixtures <alac|aac|mp3> [output]\ncargo xtask gen-aac-tables <pinned.pdf> <output.rs>\ncargo xtask gen-mp3-tables <authors.pdf> <cd.pdf> <output.rs>\ncargo xtask fetch-iso <compressedMp4|compressedMpeg12|referencesWav> <names...> [--root dir]\ncargo xtask verify-iso <aac|mp3> [--vectors dir] [--output dir]\ncargo xtask check-pcm <rms|pns1|pns23> <actual.s32le> <reference.wav> [--delay n] [--extra-tail n] [--report json]"
            );
            Ok(())
        }
        _ => Err(fail("unknown command; run cargo xtask help")),
    }
}
