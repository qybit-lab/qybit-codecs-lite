//! Lite format plugins. Re-exports only implemented decoders; no runtime loading.
//! ALAC/M4A, AAC-LC/M4A/ADTS and MP3, composed with the official base formats.
#![no_std]
#![forbid(unsafe_code)]

#[cfg(feature = "base")]
pub use qy_codec_auto::AutoDecoder as BaseDecoder;

#[cfg(feature = "base")]
mod compose;
#[cfg(feature = "base")]
pub use compose::{Active, LiteDecoder, RoutingDetail};
#[cfg(any(feature = "base", feature = "wav", feature = "flac", feature = "aiff"))]
pub use qy_codec_auto::AutoDecoder;

#[cfg(any(feature = "alac", feature = "aac"))]
mod mp4;
#[cfg(any(feature = "alac", feature = "aac"))]
pub use mp4::{LiteMp4Decoder, Mp4Codec, Mp4Packets};
#[cfg(feature = "alac")]
pub use qy_codec_alac::{AlacDecoder, AlacPackets};

#[cfg(feature = "aac")]
pub use qy_codec_aac::{AacDecoder, AacPackets, AdtsDecoder};

#[cfg(feature = "mp3")]
pub use qy_codec_mp3::{Buffers as Mp3Buffers, FrameDecoder as Mp3Frames, Mp3Decoder};
