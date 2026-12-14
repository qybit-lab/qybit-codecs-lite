//! Integer MPEG-1/2 Layer III and documented MPEG-2.5 extension.
//! All large buffers belong to the host; no allocation or external decoder.
#![no_std]
#![forbid(unsafe_code)]
pub mod bits;
pub mod dsp;
mod frame;
pub mod header;
pub mod huffman;
mod side;
mod spectral;
pub use frame::{Buffers, Detail, FrameDecoder, Output};
mod stream;
pub use stream::Mp3Decoder;
#[allow(dead_code)]
mod tables;
pub mod tags;
#[cfg(test)]
extern crate std;
#[cfg(test)]
mod tests;
