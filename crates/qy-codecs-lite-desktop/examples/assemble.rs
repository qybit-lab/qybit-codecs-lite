//! Construct the same format set as the CLI/GUI, without opening a device.
use qy_codecs_lite_desktop::LiteFormats;
use qy_player::Formats;
fn main() -> Result<(), String> {
    let (_decoder, window) = LiteFormats.decoder()?;
    println!("Lite assembled via X1; input window {window} bytes; no device opened");
    Ok(())
}
