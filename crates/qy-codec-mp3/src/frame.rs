use crate::{bits::Bits, dsp, header::Header, side::Side, spectral};
use qy_core::{ChannelLayout, DecodeError, SampleEncoding, SourceFormat};
/// How decoded samples are written. All arithmetic is integer either way.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Output {
    /// 24-bit integer. A reconstruction beyond full scale is clipped and
    /// counted ([`FrameDecoder::clipped_samples`]).
    #[default]
    Int24,
    /// IEEE f32 (bits in the `i32` words): the exact integer sum is converted
    /// once, so values beyond full scale are kept for the device or mixer.
    Float32,
}
pub struct Buffers {
    pub pcm: &'static mut [i32],
    pub quant: &'static mut [i16],
    pub spectrum: &'static mut [i64],
    pub overlap: &'static mut [i64],
    pub hybrid: &'static mut [i64],
    pub work: &'static mut [i64],
    pub polyphase: &'static mut [i64],
    pub reservoir: &'static mut [u8],
    pub scalefactors: &'static mut [u8],
    pub intensity_limits: &'static mut [u8],
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Detail {
    Header,
    Side,
    Reservoir { back: usize, available: usize },
    Entropy { granule: usize, channel: usize },
    Stereo,
    Synthesis,
    Workspace { required: usize, available: usize },
    Input { required: usize, available: usize },
    ChangedConfiguration,
    Truncated,
    Tag,
    Gapless,
}
pub struct FrameDecoder {
    buffers: Buffers,
    header: Option<Header>,
    length: usize,
    available: usize,
    start: usize,
    end: usize,
    failure: Option<DecodeError>,
    detail: Option<Detail>,
    output: Output,
    clipped: u64,
    /// Seeking: a frame whose bit reservoir lies before the restart point is
    /// stored for the following frames instead of being an error.
    priming: bool,
    primed: bool,
}
impl FrameDecoder {
    pub fn new(buffers: Buffers) -> Result<Self, DecodeError> {
        if buffers.work.len() < 576
            || buffers.reservoir.len() < 2048
            || buffers.intensity_limits.len() < 64
        {
            return Err(DecodeError::CapacityExceeded);
        }
        let mut value = Self {
            buffers,
            header: None,
            length: 0,
            available: 0,
            start: 0,
            end: 0,
            failure: None,
            detail: None,
            output: Output::Int24,
            clipped: 0,
            priming: false,
            primed: false,
        };
        value.reset();
        Ok(value)
    }
    pub fn reset(&mut self) {
        self.header = None;
        self.length = 0;
        self.available = 0;
        self.start = 0;
        self.end = 0;
        self.failure = None;
        self.detail = None;
        self.clipped = 0;
        self.buffers.overlap.fill(0);
        self.buffers.polyphase.fill(0);
        self.buffers.scalefactors.fill(0);
    }
    /// Restart decoding at another frame of the same stream (seek): empty the
    /// bit reservoir and the filter bank state, keep the configuration.
    pub(crate) fn restart(&mut self) {
        self.length = 0;
        self.available = 0;
        self.start = 0;
        self.end = 0;
        self.failure = None;
        self.detail = None;
        self.buffers.overlap.fill(0);
        self.buffers.polyphase.fill(0);
        self.buffers.scalefactors.fill(0);
    }
    /// Decode a seek preroll frame: `Ok(None)` if its bit reservoir is not
    /// available yet and its main data was only stored for later frames.
    pub(crate) fn preroll_frame(&mut self, bytes: &[u8]) -> Result<Option<usize>, DecodeError> {
        self.priming = true;
        self.primed = false;
        let result = self.decode_frame(bytes);
        self.priming = false;
        result.map(|n| (!self.primed).then_some(n))
    }
    /// Select the sample representation; takes effect from the next track.
    pub fn with_output(mut self, output: Output) -> Self {
        self.output = output;
        self
    }
    pub fn output(&self) -> Output {
        self.output
    }
    /// Samples of the current track clipped to 24-bit full scale (`Int24`).
    pub fn clipped_samples(&self) -> u64 {
        self.clipped
    }
    pub fn format(&self) -> Option<SourceFormat> {
        let h = self.header?;
        match self.output {
            Output::Int24 => h.format().ok(),
            Output::Float32 => {
                let layout = if h.channels == 1 {
                    ChannelLayout::MONO
                } else {
                    ChannelLayout::STEREO
                };
                SourceFormat::float(h.rate, layout, SampleEncoding::Float32)
                    .ok()
                    .map(SourceFormat::lossy)
            }
        }
    }
    pub fn last_detail(&self) -> Option<Detail> {
        self.detail
    }
    pub fn pcm(&self) -> &[i32] {
        if self.failure.is_some() {
            &[]
        } else {
            &self.buffers.pcm[self.start..self.end]
        }
    }
    pub fn release(&mut self, frames: usize) {
        let channels = self.header.map_or(1, |h| h.channels);
        self.start = self
            .start
            .saturating_add(frames.saturating_mul(channels))
            .min(self.end);
    }
    pub(crate) fn truncate(&mut self, frames: usize) {
        let channels = self.header.map_or(1, |h| h.channels);
        self.end = self
            .end
            .min(self.start.saturating_add(frames.saturating_mul(channels)));
    }
    pub(crate) fn capacity(&self, h: Header) -> usize {
        let channel_work = (self.buffers.quant.len() / 576)
            .min(self.buffers.spectrum.len() / 576)
            .min(self.buffers.overlap.len() / 576)
            .min(self.buffers.hybrid.len() / 576)
            .min(self.buffers.polyphase.len() / 1024)
            .min(self.buffers.scalefactors.len() / 64);
        if channel_work < h.channels {
            0
        } else {
            self.buffers.pcm.len() / h.channels
        }
    }
    pub(crate) fn configure(&mut self, h: Header) -> Result<(), DecodeError> {
        if let Some(old) = self.header {
            if !h.same_format(old) {
                self.detail = Some(Detail::ChangedConfiguration);
                return Err(DecodeError::Unsupported);
            }
        } else {
            self.header = Some(h);
            let capacity = self.capacity(h);
            if capacity < h.frames() {
                self.detail = Some(Detail::Workspace {
                    required: h.frames(),
                    available: capacity,
                });
                return Err(DecodeError::CapacityExceeded);
            }
        }
        Ok(())
    }
    pub fn decode_frame(&mut self, bytes: &[u8]) -> Result<usize, DecodeError> {
        if let Some(error) = self.failure {
            return Err(error);
        }
        let result = self.inner(bytes);
        if let Err(error) = result {
            self.failure = Some(error);
            self.start = 0;
            self.end = 0;
        }
        result
    }
    fn inner(&mut self, bytes: &[u8]) -> Result<usize, DecodeError> {
        if !self.pcm().is_empty() {
            return Err(DecodeError::Malformed);
        }
        self.detail = Some(Detail::Header);
        let h = Header::parse(bytes)?;
        if bytes.len() < h.frame_bytes {
            return Err(DecodeError::Truncated);
        }
        if bytes.len() > h.frame_bytes {
            return Err(DecodeError::Malformed);
        }
        // The physical frame is complete. Exhausting part2_3_length or its
        // reservoir span now means invalid content, not a short source file.
        self.complete(bytes, h).map_err(|error| match error {
            DecodeError::Truncated => DecodeError::Malformed,
            other => other,
        })
    }
    fn complete(&mut self, bytes: &[u8], h: Header) -> Result<usize, DecodeError> {
        self.configure(h)?;
        self.detail = Some(Detail::Side);
        let mut side = Side::parse(bytes, h)?;
        if self.priming && (side.back > self.length || side.back > self.available) {
            // The reservoir starts before the restart point: keep this frame's
            // main data for the next frames; nothing is decoded or output.
            let data = &bytes[4 + usize::from(h.crc) * 2 + h.side_bytes..];
            let keep = self.length.min(511);
            self.buffers
                .reservoir
                .copy_within(self.length - keep..self.length, 0);
            self.buffers.reservoir[keep..keep + data.len()].copy_from_slice(data);
            self.length = keep + data.len();
            self.available = self.length;
            self.start = 0;
            self.end = 0;
            self.detail = None;
            self.primed = true;
            return Ok(0);
        }
        if side.back > self.length || side.back > self.available {
            self.detail = Some(Detail::Reservoir {
                back: side.back,
                available: self.available.min(self.length),
            });
            return Err(DecodeError::Malformed);
        }
        let data = &bytes[4 + usize::from(h.crc) * 2 + h.side_bytes..];
        let keep = self.length.min(511);
        self.buffers
            .reservoir
            .copy_within(self.length - keep..self.length, 0);
        self.buffers.reservoir[keep..keep + data.len()].copy_from_slice(data);
        self.length = keep + data.len();
        let mut at = (keep - side.back) * 8;
        for gr in 0..h.frames() / 576 {
            for ch in 0..h.channels {
                let g = &mut side.granules[gr * h.channels + ch];
                self.detail = Some(Detail::Entropy {
                    granule: gr,
                    channel: ch,
                });
                let end = at.checked_add(g.length).ok_or(DecodeError::Malformed)?;
                let mut bits = Bits::range(&self.buffers.reservoir[..self.length], at, end)?;
                spectral::scalefactors(
                    &mut bits,
                    h,
                    g,
                    gr,
                    side.scfsi[ch],
                    &mut self.buffers.scalefactors[ch * 64..(ch + 1) * 64],
                    self.buffers.intensity_limits,
                    ch == 1,
                )?;
                spectral::entropy(
                    &mut bits,
                    h,
                    *g,
                    &mut self.buffers.quant[ch * 576..(ch + 1) * 576],
                )?;
                dsp::requant(
                    &self.buffers.quant[ch * 576..(ch + 1) * 576],
                    &mut self.buffers.spectrum[ch * 576..(ch + 1) * 576],
                    &self.buffers.scalefactors[ch * 64..(ch + 1) * 64],
                    h,
                    *g,
                )?;
                at = end;
            }
            self.detail = Some(Detail::Stereo);
            dsp::stereo(
                self.buffers.spectrum,
                self.buffers.quant,
                self.buffers.scalefactors,
                self.buffers.intensity_limits,
                h,
                [
                    side.granules[gr * h.channels],
                    side.granules[gr * h.channels + h.channels - 1],
                ],
            )?;
            self.detail = Some(Detail::Synthesis);
            for ch in 0..h.channels {
                let g = side.granules[gr * h.channels + ch];
                let spectrum = &mut self.buffers.spectrum[ch * 576..(ch + 1) * 576];
                dsp::reorder(spectrum, self.buffers.work, h, g)?;
                dsp::alias(spectrum, h, g)?;
                dsp::hybrid(
                    spectrum,
                    &mut self.buffers.overlap[ch * 576..(ch + 1) * 576],
                    &mut self.buffers.hybrid[ch * 576..(ch + 1) * 576],
                    h,
                    g,
                )?;
                dsp::synth(
                    &self.buffers.hybrid[ch * 576..(ch + 1) * 576],
                    &mut self.buffers.polyphase[ch * 1024..(ch + 1) * 1024],
                    &mut self.buffers.pcm[gr * 576 * h.channels..(gr + 1) * 576 * h.channels],
                    ch,
                    h.channels,
                    self.output,
                    &mut self.clipped,
                )?;
            }
        }
        self.available = (self.length * 8 - at) / 8;
        self.start = 0;
        self.end = h.frames() * h.channels;
        self.detail = None;
        Ok(h.frames())
    }
}
