use crate::{AacPackets, config::AdtsHeader};
use qy_core::engine::{CapabilityError, DecoderDemand, Resources, Unit};
use qy_core::{DecodeError, Decoder, Progress, SourceFormat, Status};
static FRAME: Unit = Unit {
    codec: "AAC-LC (lossy)",
    name: "ADTS frame",
};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Detail {
    Header,
    Input { required: usize, available: usize },
    ChangedConfiguration,
    Packet,
    Truncated,
}
pub struct AdtsDecoder {
    audio: AacPackets,
    window: usize,
    format: Option<SourceFormat>,
    failure: Option<DecodeError>,
    detail: Option<Detail>,
    ended: bool,
    packets: u64,
    max_packet: usize,
}
impl AdtsDecoder {
    pub fn new(audio: AacPackets, window: usize) -> Result<Self, DecodeError> {
        if window < 7 {
            return Err(DecodeError::CapacityExceeded);
        }
        Ok(Self {
            audio,
            window,
            format: None,
            failure: None,
            detail: None,
            ended: false,
            packets: 0,
            max_packet: 0,
        })
    }
    pub fn audio(&self) -> &AacPackets {
        &self.audio
    }
    pub fn last_detail(&self) -> Option<Detail> {
        self.detail
    }
    pub fn required_window(&self) -> usize {
        self.window
    }
    fn inner(&mut self, input: &[u8], eof: bool) -> Result<Progress, DecodeError> {
        if self.ended {
            return Ok(Progress {
                consumed: 0,
                status: Status::End,
            });
        }
        if !self.audio.pcm().is_empty() {
            return Ok(Progress {
                consumed: 0,
                status: Status::NeedOutput,
            });
        }
        if input.is_empty() && eof && self.packets != 0 {
            self.ended = true;
            return Ok(Progress {
                consumed: 0,
                status: Status::End,
            });
        }
        if input.len() < 7 {
            return if eof {
                self.detail = Some(Detail::Truncated);
                Err(DecodeError::Truncated)
            } else {
                Ok(Progress {
                    consumed: 0,
                    status: Status::NeedInput,
                })
            };
        }
        let header =
            AdtsHeader::parse(input).inspect_err(|_| self.detail = Some(Detail::Header))?;
        if let Some(config) = self.audio.config() {
            if config != header.config {
                self.detail = Some(Detail::ChangedConfiguration);
                return Err(DecodeError::Unsupported);
            }
        } else {
            self.format = Some(self.audio.configure(header.config)?);
        }
        self.max_packet = self.max_packet.max(header.frame_bytes);
        if header.frame_bytes > self.window {
            self.detail = Some(Detail::Input {
                required: header.frame_bytes,
                available: self.window,
            });
            return Err(DecodeError::CapacityExceeded);
        }
        if input.len() < header.frame_bytes {
            return if eof {
                self.detail = Some(Detail::Truncated);
                Err(DecodeError::Truncated)
            } else {
                Ok(Progress {
                    consumed: 0,
                    status: Status::NeedInput,
                })
            };
        }
        let frames = self
            .audio
            .decode_packet(&input[7..header.frame_bytes])
            .inspect_err(|_| self.detail = Some(Detail::Packet))?;
        self.packets = self.packets.checked_add(1).ok_or(DecodeError::Malformed)?;
        Ok(Progress {
            consumed: header.frame_bytes,
            status: Status::Frames(frames),
        })
    }
}
impl Decoder for AdtsDecoder {
    fn reset(&mut self) {
        self.audio.reset();
        self.format = None;
        self.failure = None;
        self.detail = None;
        self.ended = false;
        self.packets = 0;
        self.max_packet = 0;
    }
    fn format(&self) -> Option<SourceFormat> {
        self.format
    }
    fn pcm(&self) -> &[i32] {
        if self.failure.is_some() {
            &[]
        } else {
            self.audio.pcm()
        }
    }
    fn release(&mut self, n: usize) {
        self.audio.release(n);
    }
    fn decode(&mut self, input: &[u8], eof: bool) -> Result<Progress, DecodeError> {
        if let Some(e) = self.failure {
            return Err(e);
        }
        let result = self.inner(input, eof);
        if let Err(e) = result {
            self.failure = Some(e);
        }
        result
    }
}
impl Resources for AdtsDecoder {
    fn demand(&self) -> Option<DecoderDemand> {
        let mut d = self.audio.demand()?;
        d.max_unit_bytes = u32::try_from(self.max_packet).unwrap_or(u32::MAX);
        d.window = u32::try_from(self.window).unwrap_or(u32::MAX);
        d.input_unit = &FRAME;
        Some(d)
    }
    fn capacity_rejection(&self) -> Option<CapabilityError> {
        match self.detail {
            Some(Detail::Input {
                required,
                available,
            }) => Some(CapabilityError::InputUnit {
                bytes: u32::try_from(required).unwrap_or(u32::MAX),
                window: u32::try_from(available).unwrap_or(u32::MAX),
                unit: &FRAME,
            }),
            _ => self.audio.capacity_rejection(),
        }
    }
}
