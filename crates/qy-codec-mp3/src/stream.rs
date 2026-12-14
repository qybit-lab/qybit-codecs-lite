use crate::{
    Detail, FrameDecoder,
    header::Header,
    tags::{self, Gapless, Xing},
};
use qy_core::engine::{CapabilityError, DecoderDemand, Resources, Unit};
use qy_core::{DecodeError, Decoder, Progress, SeekError, SourceFormat, Status};
/// A seek in progress: frames far before the target are only parsed; the
/// last frames before it are decoded to rebuild the bit reservoir and the
/// filter bank state, and their output is discarded.
#[derive(Debug, Clone, Copy)]
struct Seek {
    /// Index of the frame (packet) that holds the target sample.
    target_packet: u64,
    /// Fully decoded frames in a row; two rebuild IMDCT overlap and polyphase.
    streak: u32,
    /// Fallback: decode every frame from the start (exact, slower).
    full: bool,
}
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
    /// Bytes after the audio that were read as zero padding.
    padding_bytes: u64,
    /// Inside a Lyrics3 v2 tag (between LYRICSBEGIN and the LYRICS200 footer).
    lyrics: bool,
    /// Non-audio data (tags or padding) followed the audio: no frame may come.
    after_audio: bool,
    /// The Xing frame count was reached with data left that was not read.
    trailing: bool,
    shortfall: u64,
    /// Input bytes consumed since reset (this decoder's coordinates).
    position: u64,
    /// Position and MPEG byte count of the first audio frame (after Xing).
    pub(crate) audio_start: u64,
    start_mpeg_bytes: u64,
    /// Smallest main-data size seen; sizes the seek preroll.
    min_main: usize,
    seek: Option<Seek>,
    /// Output before this decoded-timeline frame is discarded (seek target).
    discard_to: u64,
    request: Option<u64>,
    /// Tests only: force a preroll length to reach the full-decode fallback.
    #[cfg(test)]
    pub(crate) preroll_override: Option<u64>,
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
            padding_bytes: 0,
            lyrics: false,
            after_audio: false,
            trailing: false,
            shortfall: 0,
            position: 0,
            audio_start: 0,
            start_mpeg_bytes: 0,
            min_main: usize::MAX,
            seek: None,
            discard_to: 0,
            request: None,
            #[cfg(test)]
            preroll_override: None,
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
    /// Output frames the Xing/Info header declares, after the LAME start and
    /// end trim; `None` without a frame count (or before the first frame).
    pub fn declared_frames(&self) -> Option<u64> {
        let per_packet = self.frames_per_packet();
        let packets = u64::from(self.xing?.frames?);
        Some(match self.gapless() {
            Some(g) => (packets * per_packet)
                .saturating_sub(u64::from(g.encoder_delay) + u64::from(g.encoder_padding)),
            None => packets * per_packet,
        })
    }
    /// The Xing/Info frame count was decoded in full and further data
    /// followed (tags or padding); it was not read. Samples are unaffected.
    pub fn trailing_data(&self) -> bool {
        self.trailing
    }
    /// Zero bytes after the audio (no Xing frame count), skipped.
    pub fn padding_bytes(&self) -> u64 {
        self.padding_bytes
    }
    /// Samples the LAME end declares beyond the last decodable one (encoder
    /// padding below the 529-sample decoder delay); the track ends that much
    /// earlier than declared.
    pub fn tail_shortfall(&self) -> u64 {
        self.shortfall
    }
    fn declared_count_reached(&self) -> bool {
        self.xing
            .and_then(|x| x.frames)
            .is_some_and(|n| self.packets == u64::from(n))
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
        if let Some(g) = self.gapless() {
            let declared = (u64::from(g.audio_frames) * self.frames_per_packet() + 529)
                .saturating_sub(u64::from(g.encoder_padding));
            self.shortfall = declared.saturating_sub(self.decoded_frames);
        }
        self.ended = true;
        Ok(Progress {
            consumed: 0,
            status: Status::End,
        })
    }
    fn frames_per_packet(&self) -> u64 {
        self.header.map_or(0, |h| h.frames() as u64)
    }
    /// Skip one trailing tag (APEv2 with header, Lyrics3 v2 fields) or zero
    /// padding after the audio. `None`: not such data at this position.
    fn trailer(&mut self, input: &[u8], eof: bool) -> Option<Result<Progress, DecodeError>> {
        let skip = |me: &mut Self, n: usize| -> Result<Progress, DecodeError> {
            me.after_audio = true;
            me.tag_bytes = me
                .tag_bytes
                .checked_add(n as u64)
                .ok_or(DecodeError::Malformed)?;
            Ok(Progress {
                consumed: n,
                status: Status::NeedInput,
            })
        };
        if self.lyrics {
            // Lyrics3 v2: fields of ID (3 letters) + size (5 digits) + data,
            // closed by the tag size (6 digits) + "LYRICS200".
            let digits = |b: &[u8]| b.iter().all(u8::is_ascii_digit);
            if input.len() >= 15 && digits(&input[..6]) && &input[6..15] == b"LYRICS200" {
                self.lyrics = false;
                return Some(skip(self, 15));
            }
            if input.len() < 15 {
                return Some(self.need(eof));
            }
            if input[..3].iter().all(u8::is_ascii_uppercase) && digits(&input[3..8]) {
                let size = input[3..8]
                    .iter()
                    .fold(0u32, |n, &d| n * 10 + u32::from(d - b'0'));
                self.tag_left = 8 + size;
                self.after_audio = true;
                return Some(self.step(input, eof));
            }
            self.detail = Some(Detail::Tag);
            return Some(Err(DecodeError::Malformed));
        }
        // A signature cut by the input boundary: wait for the rest.
        if [b"LYRICSBEGIN".as_slice(), b"APETAGEX"]
            .iter()
            .any(|sig| input.len() < sig.len() && sig.starts_with(input))
            && !input.is_empty()
        {
            return Some(self.need(eof));
        }
        if input.starts_with(b"LYRICSBEGIN") {
            self.lyrics = true;
            return Some(skip(self, 11));
        }
        if input.starts_with(b"APETAGEX") {
            // APEv2 header (flags bit 29 set): size covers items and footer.
            if input.len() < 32 {
                return Some(self.need(eof));
            }
            let le = |at: usize| {
                u32::from_le_bytes([input[at], input[at + 1], input[at + 2], input[at + 3]])
            };
            if le(20) & (1 << 29) == 0 {
                self.detail = Some(Detail::Tag);
                return Some(Err(DecodeError::Malformed));
            }
            let Some(total) = le(12).checked_add(32) else {
                self.detail = Some(Detail::Tag);
                return Some(Err(DecodeError::Malformed));
            };
            self.tag_left = total;
            self.after_audio = true;
            return Some(self.step(input, eof));
        }
        if input.first() == Some(&0) {
            let n = input.iter().take_while(|&&b| b == 0).count();
            self.after_audio = true;
            self.padding_bytes = self
                .padding_bytes
                .checked_add(n as u64)
                .ok_or(DecodeError::Malformed)
                .ok()?;
            return Some(Ok(Progress {
                consumed: n,
                status: Status::NeedInput,
            }));
        }
        None
    }
    fn inner(&mut self, input: &[u8], eof: bool) -> Result<Progress, DecodeError> {
        let mut consumed = 0;
        loop {
            let p = self.step(&input[consumed..], eof)?;
            consumed += p.consumed;
            self.position += p.consumed as u64;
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
        if self.declared_count_reached() && !self.after_audio {
            // All frames the Xing/Info header counts are decoded. Data that is
            // not a further frame of this stream is not audio: end here
            // without reading it. A further frame means the count is wrong.
            if input.len() < 4 && !eof {
                return self.need(eof);
            }
            let more = Header::parse(input)
                .is_ok_and(|h| self.header.is_some_and(|old| h.same_format(old)));
            if !more {
                self.trailing = true;
                return self.finish();
            }
        }
        if self.first
            && !self.tail
            && let Some(result) = self.trailer(input, eof)
        {
            return result;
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
        if self.after_audio {
            // No frame may follow tags or padding: that would be resync.
            self.detail = Some(Detail::Tag);
            return Err(DecodeError::Malformed);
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
            self.audio_start = self.position;
            self.start_mpeg_bytes = self.mpeg_bytes - h.frame_bytes as u64;
            if self.xing.is_some() {
                self.audio_start += h.frame_bytes as u64;
                self.start_mpeg_bytes = self.mpeg_bytes;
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
        let main = h
            .frame_bytes
            .saturating_sub(4 + usize::from(h.crc) * 2 + h.side_bytes);
        self.min_main = self.min_main.min(main);
        let mut decoded = true;
        if let Some(mut seek) = self.seek {
            // Up to 511 reservoir bytes reach back over earlier frames, plus
            // two complete frames for the IMDCT overlap and polyphase history.
            let preroll = 511 / self.min_main.max(1) as u64 + 3;
            #[cfg(test)]
            let preroll = self.preroll_override.unwrap_or(preroll);
            if !seek.full && self.packets + preroll < seek.target_packet {
                self.packets += 1;
                self.decoded_frames = self
                    .decoded_frames
                    .checked_add(h.frames() as u64)
                    .ok_or(DecodeError::Malformed)?;
                return Ok(Progress {
                    consumed: h.frame_bytes,
                    status: Status::NeedInput,
                });
            }
            if self.packets >= seek.target_packet {
                if !seek.full && seek.streak < 2 {
                    // The state may not have converged: start over from the
                    // first audio frame and decode everything.
                    return Ok(self.restart_full());
                }
                self.seek = None;
                self.audio.decode_frame(frame)?;
            } else {
                match self.audio.preroll_frame(frame)? {
                    Some(_) => seek.streak += 1,
                    None => {
                        seek.streak = 0;
                        decoded = false;
                    }
                }
                self.seek = Some(seek);
            }
        } else {
            self.audio.decode_frame(frame)?;
        }
        let frames = h.frames();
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
        let produced = if decoded {
            let (first, last) = match self.gapless() {
                Some(g) => (
                    u64::from(g.encoder_delay) + 529,
                    (u64::from(g.audio_frames) * h.frames() as u64 + 529)
                        .saturating_sub(u64::from(g.encoder_padding)),
                ),
                None => (0, u64::MAX),
            };
            let a = start.max(first).max(self.discard_to).min(end);
            let b = end.min(last).max(a);
            self.audio.release((a - start) as usize);
            self.audio.truncate((b - a) as usize);
            (b - a) as usize
        } else {
            0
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
    /// Seek fallback: request a jump back to the first audio frame and decode
    /// every frame up to the target.
    fn restart_full(&mut self) -> Progress {
        self.audio.restart();
        self.packets = 0;
        self.decoded_frames = 0;
        self.mpeg_bytes = self.start_mpeg_bytes;
        if let Some(seek) = &mut self.seek {
            seek.full = true;
            seek.streak = 0;
        }
        self.request = Some(self.audio_start);
        self.position = self.audio_start;
        Progress {
            consumed: 0,
            status: Status::NeedInput,
        }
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
        self.padding_bytes = 0;
        self.lyrics = false;
        self.after_audio = false;
        self.trailing = false;
        self.shortfall = 0;
        self.position = 0;
        self.audio_start = 0;
        self.start_mpeg_bytes = 0;
        self.min_main = usize::MAX;
        self.seek = None;
        self.discard_to = 0;
        self.request = None;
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
    /// Exact seek. Returns the first audio frame's position: frames are then
    /// counted by their headers only, the last frames before the target are
    /// decoded to rebuild the decoder state, and output starts at `frame`.
    /// If too few of them could be decoded, the whole stream is decoded from
    /// the first frame instead (`seek_request`). The result always equals a
    /// decode from the start.
    fn seek(&mut self, frame: u64) -> Result<u64, SeekError> {
        let Some(h) = self.header else {
            return Err(SeekError::Unsupported);
        };
        if !self.first || self.failure.is_some() {
            return Err(SeekError::Unsupported);
        }
        let first = self
            .gapless()
            .map_or(0, |g| u64::from(g.encoder_delay) + 529);
        let target = first.checked_add(frame).ok_or(SeekError::PastEnd)?;
        if let Some(g) = self.gapless()
            && frame
                >= (u64::from(g.audio_frames) * h.frames() as u64 + 529)
                    .saturating_sub(u64::from(g.encoder_padding))
                    .saturating_sub(first)
        {
            return Err(SeekError::PastEnd);
        }
        self.audio.restart();
        self.packets = 0;
        self.decoded_frames = 0;
        self.mpeg_bytes = self.start_mpeg_bytes;
        self.ended = false;
        self.tail = false;
        self.after_audio = false;
        self.lyrics = false;
        self.tag_left = 0;
        self.trailing = false;
        self.shortfall = 0;
        self.padding_bytes = 0;
        self.request = None;
        self.discard_to = target;
        self.seek = Some(Seek {
            target_packet: target / h.frames() as u64,
            streak: 0,
            full: false,
        });
        self.position = self.audio_start;
        Ok(self.audio_start)
    }
    fn seek_request(&mut self) -> Option<u64> {
        self.request.take()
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
