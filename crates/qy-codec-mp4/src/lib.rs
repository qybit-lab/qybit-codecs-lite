//! ISO BMFF audio access units, pure Rust, no I/O or dynamic allocation.
#![no_std]
#![forbid(unsafe_code)]
pub mod bits;
mod container;
pub use container::{Detail, Mp4Decoder, relocate_moov};
use qy_core::engine::Resources;
use qy_core::{DecodeError, SourceFormat};
/// Audio codec at the container boundary; packet buffers belong to the host.
pub trait Packets: Resources {
    /// Parse the same configuration as configure, without acquiring workspace.
    fn identify(&self, entry: &[u8]) -> Result<SourceFormat, DecodeError>;
    fn seekable(&self) -> bool {
        true
    }
    fn valid_duration(&self, frames: usize, duration: usize, _last: bool) -> bool {
        frames == duration
    }
    fn reset(&mut self);
    fn configure(&mut self, entry: &[u8]) -> Result<SourceFormat, DecodeError>;
    fn decode_packet(&mut self, bytes: &[u8]) -> Result<usize, DecodeError>;
    fn pcm(&self) -> &[i32];
    fn release(&mut self, frames: usize);
    fn truncate(&mut self, frames: usize);
}
