//! Only generated project fixtures; ISO electronic-annex vectors stay private.
use std::{fs, path::Path};
fn main() -> std::io::Result<()> {
    let out = std::env::args_os()
        .nth(1)
        .ok_or_else(|| std::io::Error::other("output directory required"))?;
    let out = Path::new(&out);
    fs::create_dir_all(out)?;
    let input = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    for file in fs::read_dir(input)? {
        let file = file?;
        let mode = match file.path().extension().and_then(|s| s.to_str()) {
            Some("aac") => 1,
            Some("m4a") => 0,
            _ => continue,
        };
        let mut bytes = vec![mode];
        bytes.extend(fs::read(file.path())?);
        fs::write(out.join(file.file_name()), bytes)?;
    }
    Ok(())
}
