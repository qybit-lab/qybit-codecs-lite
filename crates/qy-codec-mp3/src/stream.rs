use crate::{
    Detail, FrameDecoder,
    header::Header,
    tags::{self, Gapless, Xing},
};
use qy_core::engine::{CapabilityError, DecoderDemand, Resources, Unit};
use qy_core::{DecodeError, Decoder, Progress, SourceFormat, Status};
static FRAME: Unit = Unit {
    codec: "MP3 (lossy)",
    name: "Layer III frame",
};
pub struct Mp3Decoder {
    audio: FrameDecoder,
    window: usize,
    header: Option<Header>,
    failure: Option<DecodeError>,
    detail: Option<Detail>,
    packets: u64,
    ended: bool,
    max_packet: usize,
    tag_left: u32,
    tag_bytes: u64,
    tail: bool,
    first: bool,
    xing: Option<Xing>,
    mpeg_bytes: u64,
    decoded_frames: u64,
}
impl Mp3Decoder {
    pub fn new(audio: FrameDecoder, window: usize) -> Result<Self, DecodeError> {
        if window < 10 {
            return Err(DecodeError::CapacityExceeded);
        }
        Ok(Self {
            audio,
            window,
            header: None,
            failure: None,
            detail: None,
            packets: 0,
            ended: false,
            max_packet: 0,
            tag_left: 0,
            tag_bytes: 0,
            tail: false,
            first: false,
            xing: None,
            mpeg_bytes: 0,
            decoded_frames: 0,
        })
    }
    pub fn audio(&self) -> &FrameDecoder {
        &self.audio
    }
    pub fn last_detail(&self) -> Option<Detail> {
        self.detail.or(self.audio.last_detail())
    }
    pub fn required_window(&self) -> usize {
        self.window
    }
    pub fn skipped_tag_bytes(&self) -> u64 {
        self.tag_bytes
    }
    pub fn gapless(&self) -> Option<Gapless> {
        self.xing.and_then(|x| x.gapless)
    }
    fn finish(&mut self) -> Result<Progress, DecodeError> {
        if let Some(x) = self.xing {
            if let Some(frames) = x.frames
                && self.packets != u64::from(frames)
            {
                self.detail = Some(Detail::Gapless);
                return Err(if self.packets < u64::from(frames) {
                    DecodeError::Truncated
                } else {
                    DecodeError::Malformed
                });
            }
            if let Some(bytes) = x.bytes
                && self.mpeg_bytes != u64::from(bytes)
            {
                self.detail = Some(Detail::Gapless);
                return Err(if self.mpeg_bytes < u64::from(bytes) {
                    DecodeError::Truncated
                } else {
                    DecodeError::Malformed
                });
            }
        }
        self.ended = true;
        Ok(Progress {
            consumed: 0,
            status: Status::End,
        })
    }
    fn inner(&mut self, input: &[u8], eof: bool) -> Result<Progress, DecodeError> {
        let mut consumed = 0;
        loop {
            let p = self.step(&input[consumed..], eof)?;
            consumed += p.consumed;
            if p.status != Status::NeedInput || p.consumed == 0 {
                return Ok(Progress {
                    consumed,
                    status: p.status,
                });
            }
        }
    }
    fn step(&mut self, input: &[u8], eof: bool) -> Result<Progress, DecodeError> {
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
        if self.tag_left != 0 {
            let n = (self.tag_left as usize).min(input.len());
            self.tag_left -= n as u32;
            self.tag_bytes = self
                .tag_bytes
                .checked_add(n as u64)
                .ok_or(DecodeError::Malformed)?;
            if self.tag_left != 0 && eof {
                self.detail = Some(Detail::Tag);
                return Err(DecodeError::Truncated);
            }
            return Ok(Progress {
                consumed: n,
                status: Status::NeedInput,
            });
        }
        if input.is_empty() && eof && self.first {
            return self.finish();
        }
        if self.tail {
            if !input.is_empty() {
                self.detail = Some(Detail::Tag);
                return Err(DecodeError::Malformed);
            }
            return self.need(eof);
        }
        if !self.first && input.starts_with(b"ID3") {
            if input.len() < 10 {
                return self.need(eof);
            }
            self.detail = Some(Detail::Tag);
            self.tag_left = tags::id3_length(input)?;
            self.detail = None;
            return self.step(input, eof);
        }
        if self.first && input.starts_with(b"TAG") {
            if self.window < 128 {
                self.detail = Some(Detail::Input {
                    required: 128,
                    available: self.window,
                });
                return Err(DecodeError::CapacityExceeded);
            }
            if input.len() < 128 {
                return self.need(eof);
            }
            self.tail = true;
            return Ok(Progress {
                consumed: 128,
                status: Status::NeedInput,
            });
        }
        if input.len() < 4 {
            return self.need(eof);
        }
        self.detail = Some(Detail::Header);
        let h = Header::parse(input)?;
        self.detail = None;
        self.audio.configure(h)?;
        self.header = Some(h);
        self.max_packet = self.max_packet.max(h.frame_bytes);
        if h.frame_bytes > self.window {
            self.detail = Some(Detail::Input {
                required: h.frame_bytes,
                available: self.window,
            });
            return Err(DecodeError::CapacityExceeded);
        }
        if input.len() < h.frame_bytes {
            return self.need(eof);
        }
        let frame = &input[..h.frame_bytes];
        self.mpeg_bytes = self
            .mpeg_bytes
            .checked_add(h.frame_bytes as u64)
            .ok_or(DecodeError::Malformed)?;
        if !self.first {
            self.first = true;
            self.detail = Some(Detail::Tag);
            self.xing = tags::xing(frame, h)?;
            self.detail = None;
            if self.xing.is_some() {
                // Xing occupies two side-info bytes when protection is enabled.
                // It is not synthesized, but its physical MPEG CRC still applies.
                self.detail = Some(Detail::Tag);
                h.check_crc(frame)?;
                self.detail = None;
                return Ok(Progress {
                    consumed: h.frame_bytes,
                    status: Status::NeedInput,
                });
            }
            if frame.get(36..40) == Some(b"VBRI") {
                return Err(DecodeError::Unsupported);
            }
        }
        let frames = self.audio.decode_frame(frame)?;
        self.packets = self.packets.checked_add(1).ok_or(DecodeError::Malformed)?;
        if self
            .xing
            .and_then(|x| x.frames)
            .is_some_and(|n| self.packets > u64::from(n))
        {
            self.detail = Some(Detail::Gapless);
            return Err(DecodeError::Malformed);
        }
        let start = self.decoded_frames;
        let end = start
            .checked_add(frames as u64)
            .ok_or(DecodeError::Malformed)?;
        self.decoded_frames = end;
        let produced = if let Some(g) = self.gapless() {
            let first = u64::from(g.encoder_delay) + 529;
            let last = u64::from(g.audio_frames) * h.frames() as u64
                - (u64::from(g.encoder_padding) - 529);
            let a = start.max(first).min(end);
            let b = end.min(last).max(a);
            self.audio.release((a - start) as usize);
            self.audio.truncate((b - a) as usize);
            (b - a) as usize
        } else {
            frames
        };
        Ok(Progress {
            consumed: h.frame_bytes,
            status: if produced == 0 {
                Status::NeedInput
            } else {
                Status::Frames(produced)
            },
        })
    }
    fn need(&mut self, eof: bool) -> Result<Progress, DecodeError> {
        if eof {
            self.detail = Some(Detail::Truncated);
            Err(DecodeError::Truncated)
        } else {
            Ok(Progress {
                consumed: 0,
                status: Status::NeedInput,
            })
        }
    }
}
impl Decoder for Mp3Decoder {
    fn reset(&mut self) {
        self.audio.reset();
        self.header = None;
        self.failure = None;
        self.detail = None;
        self.packets = 0;
        self.ended = false;
        self.max_packet = 0;
        self.tag_left = 0;
        self.tag_bytes = 0;
        self.tail = false;
        self.first = false;
        self.xing = None;
        self.mpeg_bytes = 0;
        self.decoded_frames = 0;
    }
    fn format(&self) -> Option<SourceFormat> {
        self.audio.format()
    }
    fn pcm(&self) -> &[i32] {
        if self.failure.is_some() {
            &[]
        } else {
            self.audio.pcm()
        }
    }
    fn release(&mut self, frames: usize) {
        self.audio.release(frames);
    }
    fn decode(&mut self, input: &[u8], eof: bool) -> Result<Progress, DecodeError> {
        if let Some(error) = self.failure {
            return Err(error);
        }
        let result = self.inner(input, eof);
        if let Err(error) = result {
            self.failure = Some(error);
        }
        result
    }
}
impl Resources for Mp3Decoder {
    fn demand(&self) -> Option<DecoderDemand> {
        let h = self.header?;
        Some(DecoderDemand {
            max_unit_frames: h.frames() as u32,
            unit_frames_capacity: u32::try_from(self.audio.capacity(h)).unwrap_or(u32::MAX),
            max_unit_bytes: u32::try_from(self.max_packet).unwrap_or(u32::MAX),
            window: u32::try_from(self.window).unwrap_or(u32::MAX),
            decode_unit: &FRAME,
            input_unit: &FRAME,
        })
    }
    fn capacity_rejection(&self) -> Option<CapabilityError> {
        match self.last_detail()? {
            Detail::Input {
                required,
                available,
            } => Some(CapabilityError::InputUnit {
                bytes: u32::try_from(required).unwrap_or(u32::MAX),
                window: u32::try_from(available).unwrap_or(u32::MAX),
                unit: &FRAME,
            }),
            Detail::Workspace {
                required,
                available,
            } => Some(CapabilityError::DecodeUnit {
                frames: required as u32,
                max: u32::try_from(available).unwrap_or(u32::MAX),
                unit: &FRAME,
            }),
            _ => None,
        }
    }
}
