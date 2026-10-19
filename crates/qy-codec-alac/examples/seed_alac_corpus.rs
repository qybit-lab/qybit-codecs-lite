//! ALAC test-only seed generator. The first byte selects the chunking seed.
use std::{error::Error, fs, path::PathBuf};
fn main() -> Result<(), Box<dyn Error>> {
    let out = PathBuf::from(
        std::env::args_os()
            .nth(1)
            .ok_or("missing corpus directory")?,
    );
    fs::create_dir_all(&out)?;
    let source = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let path = entry.path();
        if path.extension().is_some_and(|s| s == "m4a") {
            let mut seed = vec![7];
            seed.extend(fs::read(path)?);
            fs::write(out.join(entry.file_name()), seed)?;
        }
    }
    Ok(())
}
