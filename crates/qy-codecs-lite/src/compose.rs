//! Lite owns only compressed-codec routing; base PCM routing is maintained upstream.
use crate::AutoDecoder;
use qy_core::engine::{CapabilityError, DecoderDemand, Repair, Resources};
use qy_core::{DecodeError, Decoder, Progress, SeekError, SourceFormat, Status};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Active {
    Builtin,
    #[cfg(feature = "mp3")]
    Mp3,
    #[cfg(feature = "aac")]
    Adts,
    #[cfg(any(feature = "alac", feature = "aac"))]
    Mp4,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoutingDetail {
    Structure,
    Truncated,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Selected {
    Base,
    #[cfg(feature = "mp3")]
    Mp3,
    #[cfg(feature = "aac")]
    Adts,
    #[cfg(any(feature = "alac", feature = "aac"))]
    Mp4,
}
pub struct LiteDecoder {
    base: AutoDecoder,
    selected: Option<Selected>,
    failure: Option<DecodeError>,
    detail: Option<RoutingDetail>,
    #[cfg(feature = "mp3")]
    mp3: Option<crate::Mp3Decoder>,
    #[cfg(feature = "mp3")]
    tag_left: u32,
    #[cfg(feature = "mp3")]
    tag_seen: bool,
    #[cfg(feature = "aac")]
    adts: Option<crate::AdtsDecoder>,
    #[cfg(any(feature = "alac", feature = "aac"))]
    mp4: Option<crate::LiteMp4Decoder>,
}
impl LiteDecoder {
    /// Official AutoDecoder owns every basic format, including F4/F5. No
    /// additional AIFF-C PCM storage or COMM-prefix buffer is required.
    pub fn new(base: AutoDecoder) -> Self {
        Self::from_base(base)
    }
    pub fn from_base(base: AutoDecoder) -> Self {
        Self {
            base,
            selected: None,
            failure: None,
            detail: None,
            #[cfg(feature = "mp3")]
            mp3: None,
            #[cfg(feature = "mp3")]
            tag_left: 0,
            #[cfg(feature = "mp3")]
            tag_seen: false,
            #[cfg(feature = "aac")]
            adts: None,
            #[cfg(any(feature = "alac", feature = "aac"))]
            mp4: None,
        }
    }
    pub fn base(&self) -> &AutoDecoder {
        &self.base
    }
    pub fn active(&self) -> Option<Active> {
        Some(match self.selected? {
            Selected::Base => Active::Builtin,
            #[cfg(feature = "mp3")]
            Selected::Mp3 => Active::Mp3,
            #[cfg(feature = "aac")]
            Selected::Adts => Active::Adts,
            #[cfg(any(feature = "alac", feature = "aac"))]
            Selected::Mp4 => Active::Mp4,
        })
    }
    pub fn builtin(&self) -> Option<&AutoDecoder> {
        if self.selected == Some(Selected::Base) {
            Some(&self.base)
        } else {
            None
        }
    }
    pub fn routing_detail(&self) -> Option<RoutingDetail> {
        self.detail
    }
    pub fn skipped_tag_bytes(&self) -> u64 {
        let n = self.base.skipped_tag_bytes();
        #[cfg(feature = "mp3")]
        if let Some(d) = self.mp3() {
            return n.saturating_add(d.skipped_tag_bytes());
        }
        n
    }
    pub fn required_window(&self) -> usize {
        let window = self.base.required_window();
        #[cfg(feature = "mp3")]
        let window = self
            .mp3
            .as_ref()
            .map_or(window, |d| window.max(d.required_window()));
        #[cfg(feature = "aac")]
        let window = self
            .adts
            .as_ref()
            .map_or(window, |d| window.max(d.required_window()));
        #[cfg(any(feature = "alac", feature = "aac"))]
        let window = self
            .mp4
            .as_ref()
            .map_or(window, |d| window.max(d.required_window()));
        window
    }
    #[cfg(feature = "mp3")]
    pub fn with_mp3(mut self, d: crate::Mp3Decoder) -> Self {
        self.mp3 = Some(d);
        self
    }
    #[cfg(feature = "mp3")]
    pub fn mp3(&self) -> Option<&crate::Mp3Decoder> {
        if self.selected == Some(Selected::Mp3) {
            self.mp3.as_ref()
        } else {
            None
        }
    }
    #[cfg(feature = "aac")]
    pub fn with_adts(mut self, d: crate::AdtsDecoder) -> Self {
        self.adts = Some(d);
        self
    }
    #[cfg(feature = "aac")]
    pub fn adts(&self) -> Option<&crate::AdtsDecoder> {
        if self.selected == Some(Selected::Adts) {
            self.adts.as_ref()
        } else {
            None
        }
    }
    #[cfg(any(feature = "alac", feature = "aac"))]
    pub fn with_mp4(mut self, d: crate::LiteMp4Decoder) -> Self {
        self.mp4 = Some(d);
        self
    }
    #[cfg(any(feature = "alac", feature = "aac"))]
    pub fn mp4(&self) -> Option<&crate::LiteMp4Decoder> {
        if self.selected == Some(Selected::Mp4) {
            self.mp4.as_ref()
        } else {
            None
        }
    }
    #[cfg(feature = "mp3")]
    fn malformed(&mut self) -> DecodeError {
        self.detail = Some(RoutingDetail::Structure);
        DecodeError::Malformed
    }
    #[cfg(feature = "mp3")]
    fn probe_tags(
        &mut self,
        input: &[u8],
        eof: bool,
    ) -> Result<(usize, Option<Status>), DecodeError> {
        let mut used = 0usize;
        loop {
            if self.tag_left != 0 {
                let n = (self.tag_left as usize).min(input.len() - used);
                self.tag_left -= n as u32;
                // Forward only known tag bytes to the existing base scanner.
                // It retains the original byte offset for built-in seeks.
                let truncated = eof && self.tag_left != 0;
                if truncated {
                    self.selected = Some(Selected::Base);
                }
                let p = self.base.decode(&input[used..used + n], truncated)?;
                used += p.consumed;
                if p.consumed != n || p.status != Status::NeedInput {
                    return Err(self.malformed());
                }
                if self.tag_left != 0 {
                    return Ok((used, Some(Status::NeedInput)));
                }
            }
            let rest = &input[used..];
            let tag = rest.starts_with(b"ID3") || (rest.len() < 3 && b"ID3".starts_with(rest));
            if tag {
                if rest.len() < 10 {
                    if eof {
                        self.selected = Some(Selected::Base);
                        let p = self.base.decode(rest, true)?;
                        return Ok((used + p.consumed, Some(p.status)));
                    }
                    return Ok((used, Some(Status::NeedInput)));
                }
                let length = match qy_codec_mp3::tags::id3_length(rest) {
                    Ok(n) => n,
                    Err(_) => {
                        self.selected = Some(Selected::Base);
                        let p = self.base.decode(rest, eof)?;
                        return Ok((used + p.consumed, Some(p.status)));
                    }
                };
                let p = self.base.decode(&rest[..10], false)?;
                if p.consumed != 10 || p.status != Status::NeedInput {
                    return Err(self.malformed());
                }
                used += 10;
                self.tag_left = length - 10;
                self.tag_seen = true;
                continue;
            }
            if self.tag_seen {
                if rest.len() < 4 && !eof {
                    return Ok((used, Some(Status::NeedInput)));
                }
                if rest.first() == Some(&255) && rest.get(1).is_some_and(|b| b & 0xe6 == 0xe2) {
                    self.selected = Some(Selected::Mp3);
                }
            }
            return Ok((used, None));
        }
    }

    fn inner(&mut self, input: &[u8], eof: bool) -> Result<Progress, DecodeError> {
        #[cfg(not(feature = "mp3"))]
        let used = 0;
        #[cfg(feature = "mp3")]
        let used = if self.selected.is_none() && self.mp3.is_some() {
            let (n, status) = self.probe_tags(input, eof)?;
            if let Some(status) = status {
                return Ok(Progress {
                    consumed: n,
                    status,
                });
            }
            n
        } else {
            0
        };
        let rest = &input[used..];
        if self.selected.is_none() {
            if rest.len() < 12 && !eof {
                return Ok(Progress {
                    consumed: used,
                    status: Status::NeedInput,
                });
            }
            self.selected = Some(Selected::Base);
            #[cfg(any(feature = "alac", feature = "aac"))]
            if let Some(d) = &self.mp4 {
                // E3/E6: container ownership is enough. Do not wait until the
                // tail moov fits in the routing window; M4A requests it itself.
                if d.identify(rest, eof).is_mine() {
                    self.selected = Some(Selected::Mp4);
                }
            }
            #[cfg(feature = "aac")]
            if rest.first() == Some(&255)
                && rest.get(1).is_some_and(|b| b & 0xf6 == 0xf0)
                && self.adts.is_some()
            {
                self.selected = Some(Selected::Adts);
            }
            #[cfg(feature = "mp3")]
            if rest.first() == Some(&255)
                && rest.get(1).is_some_and(|b| b & 0xe6 == 0xe2)
                && self.mp3.is_some()
            {
                self.selected = Some(Selected::Mp3);
            }
        }
        let p = match self.selected {
            #[cfg(feature = "mp3")]
            Some(Selected::Mp3) => self
                .mp3
                .as_mut()
                .ok_or(DecodeError::Unsupported)?
                .decode(rest, eof),
            #[cfg(feature = "aac")]
            Some(Selected::Adts) => self
                .adts
                .as_mut()
                .ok_or(DecodeError::Unsupported)?
                .decode(rest, eof),
            #[cfg(any(feature = "alac", feature = "aac"))]
            Some(Selected::Mp4) => self
                .mp4
                .as_mut()
                .ok_or(DecodeError::Unsupported)?
                .decode(rest, eof),
            _ => self.base.decode(rest, eof),
        }?;
        Ok(Progress {
            consumed: used + p.consumed,
            status: p.status,
        })
    }
}
impl Decoder for LiteDecoder {
    fn reset(&mut self) {
        self.base.reset();
        self.selected = None;
        self.failure = None;
        self.detail = None;
        #[cfg(feature = "mp3")]
        {
            if let Some(d) = &mut self.mp3 {
                d.reset();
            }
            self.tag_left = 0;
            self.tag_seen = false;
        }
        #[cfg(feature = "aac")]
        if let Some(d) = &mut self.adts {
            d.reset();
        }
        #[cfg(any(feature = "alac", feature = "aac"))]
        if let Some(d) = &mut self.mp4 {
            d.reset();
        }
    }
    fn format(&self) -> Option<SourceFormat> {
        match self.selected? {
            Selected::Base => self.base.format(),
            #[cfg(feature = "mp3")]
            Selected::Mp3 => self.mp3.as_ref()?.format(),
            #[cfg(feature = "aac")]
            Selected::Adts => self.adts.as_ref()?.format(),
            #[cfg(any(feature = "alac", feature = "aac"))]
            Selected::Mp4 => self.mp4.as_ref()?.format(),
        }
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
    fn pcm(&self) -> &[i32] {
        match self.selected {
            Some(Selected::Base) => self.base.pcm(),
            #[cfg(feature = "mp3")]
            Some(Selected::Mp3) => self.mp3.as_ref().map_or(&[], Decoder::pcm),
            #[cfg(feature = "aac")]
            Some(Selected::Adts) => self.adts.as_ref().map_or(&[], Decoder::pcm),
            #[cfg(any(feature = "alac", feature = "aac"))]
            Some(Selected::Mp4) => self.mp4.as_ref().map_or(&[], Decoder::pcm),
            None => &[],
        }
    }
    fn release(&mut self, frames: usize) {
        match self.selected {
            Some(Selected::Base) => self.base.release(frames),
            #[cfg(feature = "mp3")]
            Some(Selected::Mp3) => {
                if let Some(d) = &mut self.mp3 {
                    d.release(frames);
                }
            }
            #[cfg(feature = "aac")]
            Some(Selected::Adts) => {
                if let Some(d) = &mut self.adts {
                    d.release(frames);
                }
            }
            #[cfg(any(feature = "alac", feature = "aac"))]
            Some(Selected::Mp4) => {
                if let Some(d) = &mut self.mp4 {
                    d.release(frames);
                }
            }
            None => {}
        }
    }
    fn seek(&mut self, frame: u64) -> Result<u64, SeekError> {
        match self.selected {
            Some(Selected::Base) => self.base.seek(frame),
            #[cfg(any(feature = "alac", feature = "aac"))]
            Some(Selected::Mp4) => self
                .mp4
                .as_mut()
                .ok_or(SeekError::Unsupported)?
                .seek(frame)?
                .checked_add(self.base.skipped_tag_bytes())
                .ok_or(SeekError::Unsupported),
            // The MP3 decoder sees the stream after the leading ID3 tags.
            #[cfg(feature = "mp3")]
            Some(Selected::Mp3) => self
                .mp3
                .as_mut()
                .ok_or(SeekError::Unsupported)?
                .seek(frame)?
                .checked_add(self.base.skipped_tag_bytes())
                .ok_or(SeekError::Unsupported),
            _ => Err(SeekError::Unsupported),
        }
    }
    fn seek_request(&mut self) -> Option<u64> {
        match self.selected? {
            Selected::Base => self.base.seek_request(),
            #[cfg(any(feature = "alac", feature = "aac"))]
            Selected::Mp4 => self.mp4.as_mut()?.seek_request(),
            #[cfg(feature = "mp3")]
            Selected::Mp3 => self
                .mp3
                .as_mut()?
                .seek_request()
                .map(|to| to.saturating_add(self.base.skipped_tag_bytes())),
            #[cfg(feature = "aac")]
            Selected::Adts => None,
        }
    }
    fn take_jump(&mut self) -> Option<u64> {
        match self.selected? {
            Selected::Base => self.base.take_jump(),
            #[cfg(any(feature = "alac", feature = "aac"))]
            Selected::Mp4 => self
                .mp4
                .as_mut()?
                .take_jump()
                .map(|to| to.saturating_add(self.base.skipped_tag_bytes())),
            #[cfg(feature = "mp3")]
            Selected::Mp3 => None,
            #[cfg(feature = "aac")]
            Selected::Adts => None,
        }
    }
}
impl Resources for LiteDecoder {
    fn capacity_rejection(&self) -> Option<CapabilityError> {
        match self.selected? {
            Selected::Base => self.base.capacity_rejection(),
            #[cfg(feature = "mp3")]
            Selected::Mp3 => self.mp3.as_ref()?.capacity_rejection(),
            #[cfg(feature = "aac")]
            Selected::Adts => self.adts.as_ref()?.capacity_rejection(),
            #[cfg(any(feature = "alac", feature = "aac"))]
            Selected::Mp4 => self.mp4.as_ref()?.capacity_rejection(),
        }
    }
    fn demand(&self) -> Option<DecoderDemand> {
        match self.selected? {
            Selected::Base => self.base.demand(),
            #[cfg(feature = "mp3")]
            Selected::Mp3 => self.mp3.as_ref()?.demand(),
            #[cfg(feature = "aac")]
            Selected::Adts => self.adts.as_ref()?.demand(),
            #[cfg(any(feature = "alac", feature = "aac"))]
            Selected::Mp4 => self.mp4.as_ref()?.demand(),
        }
    }
    fn repair_count(&self) -> usize {
        match self.selected {
            Some(Selected::Base) => self.base.repair_count(),
            #[cfg(any(feature = "alac", feature = "aac"))]
            Some(Selected::Mp4) => self.mp4.as_ref().map_or(0, Resources::repair_count),
            _ => 0,
        }
    }
    fn repair(&self, index: usize) -> Option<Repair> {
        match self.selected? {
            Selected::Base => self.base.repair(index),
            #[cfg(any(feature = "alac", feature = "aac"))]
            Selected::Mp4 => self.mp4.as_ref()?.repair(index),
            #[cfg(feature = "mp3")]
            Selected::Mp3 => None,
            #[cfg(feature = "aac")]
            Selected::Adts => None,
        }
    }
}
