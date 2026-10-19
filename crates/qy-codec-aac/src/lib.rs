//! Fixed-point AAC-LC: raw packets, MPEG-4 ADTS and ISO BMFF integration.
//! Supported tools, workspace requirements and explicit exclusions: L3 task card.
#![no_std]
#![forbid(unsafe_code)]
pub mod config;
pub mod dsp;
pub mod huffman;
pub mod noiseless;
mod packet;
#[allow(dead_code)]
mod tables;
pub mod tools;
pub use packet::{AacPackets, Buffers, Detail};
mod adts;
pub use adts::AdtsDecoder;
pub mod esds;
pub type AacDecoder = qy_codec_mp4::Mp4Decoder<AacPackets>;
#[cfg(test)]
extern crate std;
#[cfg(test)]
mod tests;
