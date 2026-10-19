//! Static packet codec selection; the container parses moov only once.
use qy_codec_mp4::Packets;
use qy_core::engine::{CapabilityError, DecoderDemand, Resources};
use qy_core::{DecodeError, SourceFormat};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mp4Codec {
    #[cfg(feature = "alac")]
    Alac,
    #[cfg(feature = "aac")]
    Aac,
}
#[derive(Default)]
pub struct Mp4Packets {
    #[cfg(feature = "alac")]
    alac: Option<qy_codec_alac::AlacPackets>,
    #[cfg(feature = "aac")]
    aac: Option<qy_codec_aac::AacPackets>,
    active: Option<Mp4Codec>,
}
// Expands to ordinary matches: no trait objects or runtime plugin loader.
macro_rules! selected {
    ($this:expr, $access:ident, $method:ident($($arg:expr),*), $none:expr) => {
        match $this.active {
            #[cfg(feature = "alac")]
            Some(Mp4Codec::Alac) => match $this.alac.$access() {
                Some(codec) => codec.$method($($arg),*), None => $none,
            },
            #[cfg(feature = "aac")]
            Some(Mp4Codec::Aac) => match $this.aac.$access() {
                Some(codec) => codec.$method($($arg),*), None => $none,
            },
            None => $none,
        }
    };
}
impl Mp4Packets {
    pub fn new() -> Self {
        Self::default()
    }
    #[cfg(feature = "alac")]
    pub fn with_alac(mut self, codec: qy_codec_alac::AlacPackets) -> Self {
        self.alac = Some(codec);
        self
    }
    #[cfg(feature = "aac")]
    pub fn with_aac(mut self, codec: qy_codec_aac::AacPackets) -> Self {
        self.aac = Some(codec);
        self
    }
    pub fn active(&self) -> Option<Mp4Codec> {
        self.active
    }
    #[cfg(feature = "alac")]
    pub fn alac(&self) -> Option<&qy_codec_alac::AlacPackets> {
        if self.active == Some(Mp4Codec::Alac) {
            self.alac.as_ref()
        } else {
            None
        }
    }
    #[cfg(feature = "aac")]
    pub fn aac(&self) -> Option<&qy_codec_aac::AacPackets> {
        if self.active == Some(Mp4Codec::Aac) {
            self.aac.as_ref()
        } else {
            None
        }
    }
}
impl Packets for Mp4Packets {
    fn identify(&self, entry: &[u8]) -> Result<SourceFormat, DecodeError> {
        match entry.get(4..8) {
            #[cfg(feature = "alac")]
            Some(b"alac") => self
                .alac
                .as_ref()
                .ok_or(DecodeError::Unsupported)?
                .identify(entry),
            #[cfg(feature = "aac")]
            Some(b"mp4a") => self
                .aac
                .as_ref()
                .ok_or(DecodeError::Unsupported)?
                .identify(entry),
            _ => Err(DecodeError::Unsupported),
        }
    }
    fn reset(&mut self) {
        #[cfg(feature = "alac")]
        if let Some(a) = &mut self.alac {
            a.reset();
        }
        #[cfg(feature = "aac")]
        if let Some(a) = &mut self.aac {
            a.reset();
        }
        self.active = None;
    }
    fn configure(&mut self, entry: &[u8]) -> Result<SourceFormat, DecodeError> {
        self.reset();
        self.active = match entry.get(4..8) {
            #[cfg(feature = "alac")]
            Some(b"alac") => Some(Mp4Codec::Alac),
            #[cfg(feature = "aac")]
            Some(b"mp4a") => Some(Mp4Codec::Aac),
            _ => return Err(DecodeError::Unsupported),
        };
        match self.active {
            #[cfg(feature = "alac")]
            Some(Mp4Codec::Alac) => {
                Packets::configure(self.alac.as_mut().ok_or(DecodeError::Unsupported)?, entry)
            }
            #[cfg(feature = "aac")]
            Some(Mp4Codec::Aac) => {
                Packets::configure(self.aac.as_mut().ok_or(DecodeError::Unsupported)?, entry)
            }
            None => Err(DecodeError::Unsupported),
        }
    }
    fn decode_packet(&mut self, b: &[u8]) -> Result<usize, DecodeError> {
        selected!(
            self,
            as_mut,
            decode_packet(b),
            Err(DecodeError::Unsupported)
        )
    }
    fn pcm(&self) -> &[i32] {
        selected!(self, as_ref, pcm(), &[])
    }
    fn release(&mut self, n: usize) {
        selected!(self, as_mut, release(n), ())
    }
    fn truncate(&mut self, n: usize) {
        selected!(self, as_mut, truncate(n), ())
    }
    fn seekable(&self) -> bool {
        selected!(self, as_ref, seekable(), false)
    }
    fn valid_duration(&self, frames: usize, duration: usize, last: bool) -> bool {
        selected!(self, as_ref, valid_duration(frames, duration, last), false)
    }
}
impl Resources for Mp4Packets {
    fn capacity_rejection(&self) -> Option<CapabilityError> {
        selected!(self, as_ref, capacity_rejection(), None)
    }
    fn demand(&self) -> Option<DecoderDemand> {
        selected!(self, as_ref, demand(), None)
    }
}
pub type LiteMp4Decoder = qy_codec_mp4::Mp4Decoder<Mp4Packets>;
