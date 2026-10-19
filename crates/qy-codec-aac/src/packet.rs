//! AAC-LC raw_data_block; all large workspaces belong to the host.
use crate::{
    config::Config,
    dsp,
    noiseless::{self, BAND_WORK, Channel, Ics, TnsFilter},
    tools,
};
use qy_codec_mp4::bits::Bits;
use qy_core::engine::{CapabilityError, DecoderDemand, Resources, Unit};
use qy_core::{DecodeError, SourceFormat};
pub struct Buffers {
    pub pcm: &'static mut [i32],
    pub quant: &'static mut [i16],
    pub spectrum: &'static mut [i128],
    pub overlap: &'static mut [i128],
    pub time: &'static mut [i128],
    pub short: &'static mut [i128],
    pub fft: &'static mut [i128],
    pub books: &'static mut [u8],
    pub scales: &'static mut [i16],
    pub filters: &'static mut [TnsFilter],
    pub mask: &'static mut [u8],
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Detail {
    Element { kind: u8, bit: usize },
    Configuration,
    Workspace { required: usize, available: usize },
    Syntax,
    Tool,
    Synthesis,
}
static FRAME: Unit = Unit {
    codec: "AAC-LC (lossy)",
    name: "raw_data_block",
};
pub struct AacPackets {
    buffers: Buffers,
    config: Option<Config>,
    previous: [Option<bool>; 2],
    rng: u32,
    start: usize,
    end: usize,
    failure: Option<DecodeError>,
    detail: Option<Detail>,
}
impl AacPackets {
    pub fn new(buffers: Buffers) -> Result<Self, DecodeError> {
        if buffers.time.len() < 2048 || buffers.short.len() < 256 || buffers.fft.len() < 4096 {
            return Err(DecodeError::CapacityExceeded);
        }
        Ok(Self {
            buffers,
            config: None,
            previous: [None; 2],
            rng: 0x12345678,
            start: 0,
            end: 0,
            failure: None,
            detail: None,
        })
    }
    pub fn reset(&mut self) {
        self.config = None;
        self.previous = [None; 2];
        self.rng = 0x12345678;
        self.start = 0;
        self.end = 0;
        self.failure = None;
        self.detail = None;
        self.buffers.overlap.fill(0);
    }
    pub fn last_detail(&self) -> Option<Detail> {
        self.detail
    }
    pub fn config(&self) -> Option<Config> {
        self.config
    }
    pub fn configure(&mut self, config: Config) -> Result<SourceFormat, DecodeError> {
        self.reset();
        self.config = Some(config);
        let channels = usize::from(config.channels());
        let samples = 1024 * channels;
        let capacity = self.frame_capacity(channels);
        if capacity < 1024 {
            self.detail = Some(Detail::Workspace {
                required: 1024,
                available: capacity,
            });
            self.failure = Some(DecodeError::CapacityExceeded);
            return Err(DecodeError::CapacityExceeded);
        }
        self.buffers.spectrum[..samples].fill(0);
        config.format()
    }
    fn frame_capacity(&self, channels: usize) -> usize {
        let samples = self
            .buffers
            .pcm
            .len()
            .min(self.buffers.quant.len())
            .min(self.buffers.spectrum.len())
            .min(self.buffers.overlap.len())
            / channels;
        let side_channels = (self.buffers.books.len() / BAND_WORK)
            .min(self.buffers.scales.len() / BAND_WORK)
            .min(self.buffers.filters.len() / 8);
        let capacity = samples.min((side_channels / channels).saturating_mul(1024));
        if channels == 2 && self.buffers.mask.len() < BAND_WORK {
            0
        } else {
            capacity
        }
    }
    pub fn pcm(&self) -> &[i32] {
        if self.failure.is_some() {
            &[]
        } else {
            &self.buffers.pcm[self.start..self.end]
        }
    }
    pub fn release(&mut self, n: usize) {
        let channels = self.config.map_or(1, |c| usize::from(c.channels()));
        self.start = self
            .start
            .saturating_add(n.saturating_mul(channels))
            .min(self.end);
    }
    pub fn truncate(&mut self, n: usize) {
        let channels = self.config.map_or(1, |c| usize::from(c.channels()));
        self.end = self
            .end
            .min(self.start.saturating_add(n.saturating_mul(channels)));
    }
    pub fn decode_packet(&mut self, bytes: &[u8]) -> Result<usize, DecodeError> {
        if let Some(e) = self.failure {
            return Err(e);
        }
        self.start = 0;
        self.end = 0;
        match self.packet(bytes) {
            Ok(()) => {
                self.end =
                    1024 * usize::from(self.config.ok_or(DecodeError::Malformed)?.channels());
                Ok(1024)
            }
            Err(e) => {
                self.failure = Some(e);
                if self.detail.is_none() {
                    self.detail = Some(Detail::Syntax);
                }
                Err(e)
            }
        }
    }
    fn channel(
        &mut self,
        bits: &mut Bits<'_>,
        config: Config,
        common: Option<Ics>,
        ch: usize,
    ) -> Result<Channel, DecodeError> {
        noiseless::parse(
            bits,
            config,
            common,
            &mut self.buffers.quant[ch * 1024..(ch + 1) * 1024],
            &mut self.buffers.books[ch * BAND_WORK..(ch + 1) * BAND_WORK],
            &mut self.buffers.scales[ch * BAND_WORK..(ch + 1) * BAND_WORK],
            &mut self.buffers.filters[ch * 8..(ch + 1) * 8],
            ch == 1,
        )
    }
    fn packet(&mut self, bytes: &[u8]) -> Result<(), DecodeError> {
        let config = self.config.ok_or(DecodeError::Malformed)?;
        let channels = usize::from(config.channels());
        if self.buffers.books.len() < channels * BAND_WORK
            || self.buffers.scales.len() < channels * BAND_WORK
            || self.buffers.filters.len() < channels * 8
        {
            return Err(DecodeError::CapacityExceeded);
        }
        let mut bits = Bits::new(bytes);
        let mut heads = [None; 2];
        let mut common = None;
        let mut mask_mode = 0;
        self.buffers.mask.fill(0);
        loop {
            let kind = bits.read(3)? as u8;
            self.detail = Some(Detail::Element {
                kind,
                bit: bits.position() - 3,
            });
            match kind {
                0 => {
                    if channels != 1 || heads[0].is_some() {
                        return Err(DecodeError::Malformed);
                    }
                    bits.read(4)?;
                    heads[0] = Some(self.channel(&mut bits, config, None, 0)?);
                }
                1 => {
                    if channels != 2 || heads[0].is_some() {
                        return Err(DecodeError::Malformed);
                    }
                    bits.read(4)?;
                    if bits.read(1)? != 0 {
                        let ics = Ics::parse(&mut bits, config)?;
                        mask_mode = bits.read(2)? as u8;
                        if mask_mode == 3 {
                            return Err(DecodeError::Malformed);
                        }
                        for g in 0..ics.groups {
                            for band in 0..ics.max_sfb {
                                self.buffers.mask[g * 64 + band] = match mask_mode {
                                    1 => bits.read(1)? as u8,
                                    2 => 1,
                                    _ => 0,
                                };
                            }
                        }
                        common = Some(ics);
                    }
                    for (ch, head) in heads.iter_mut().enumerate() {
                        *head = Some(self.channel(&mut bits, config, common, ch)?);
                    }
                }
                4 => {
                    bits.read(4)?;
                    let align = bits.read(1)? != 0;
                    let mut n = bits.read(8)? as usize;
                    if n == 255 {
                        n += bits.read(8)? as usize;
                    }
                    if align {
                        bits.align()?;
                    }
                    bits.skip(n * 8)?;
                }
                5 => {
                    if crate::config::pce(&mut bits, config.sample_rate()?)? != config.channels() {
                        return Err(DecodeError::Unsupported);
                    }
                }
                6 => {
                    let mut n = bits.read(4)? as usize;
                    if n == 15 {
                        n += bits.read(8)? as usize;
                        n -= 1;
                    }
                    skip_fill(&mut bits, n)?;
                }
                7 => {
                    bits.align()?;
                    if bits.position() / 8 != bytes.len() {
                        return Err(DecodeError::Malformed);
                    }
                    break;
                }
                _ => return Err(DecodeError::Unsupported),
            }
        }
        for (ch, head) in heads.iter().take(channels).enumerate() {
            let head = head.ok_or(DecodeError::Malformed)?;
            self.buffers.spectrum[ch * 1024..(ch + 1) * 1024].fill(0);
            let mut first = 0;
            for g in 0..head.ics.groups {
                for band in 0..head.ics.max_sfb {
                    let at = ch * BAND_WORK + g * 64 + band;
                    if self.buffers.books[at] > 11 {
                        continue;
                    }
                    for window in first..first + usize::from(head.ics.lengths[g]) {
                        for bin in
                            usize::from(head.ics.bands[band])..usize::from(head.ics.bands[band + 1])
                        {
                            let sample = ch * 1024 + window * head.ics.window_len() + bin;
                            self.buffers.spectrum[sample] = dsp::inverse_quant(
                                self.buffers.quant[sample],
                                self.buffers.scales[at],
                            )?;
                        }
                    }
                }
                first += usize::from(head.ics.lengths[g]);
            }
        }
        if let Some(ics) = common {
            tools::stereo(
                self.buffers.spectrum,
                ics,
                self.buffers.books,
                self.buffers.scales,
                self.buffers.mask,
                mask_mode,
                &mut self.rng,
            )?;
        } else {
            for (ch, head) in heads.iter().take(channels).enumerate() {
                let head = head.ok_or(DecodeError::Malformed)?;
                if self.buffers.books[ch * BAND_WORK..(ch + 1) * BAND_WORK]
                    .iter()
                    .any(|b| matches!(*b, 14 | 15))
                {
                    return Err(DecodeError::Unsupported);
                }
                tools::pns(
                    &mut self.buffers.spectrum[ch * 1024..(ch + 1) * 1024],
                    head.ics,
                    &self.buffers.books[ch * BAND_WORK..(ch + 1) * BAND_WORK],
                    &self.buffers.scales[ch * BAND_WORK..(ch + 1) * BAND_WORK],
                    &mut self.rng,
                )?;
            }
        }
        self.detail = Some(Detail::Synthesis);
        for (ch, head) in heads.iter().take(channels).enumerate() {
            let head = head.ok_or(DecodeError::Malformed)?;
            let spectrum = &mut self.buffers.spectrum[ch * 1024..(ch + 1) * 1024];
            tools::tns(
                spectrum,
                head.ics,
                &self.buffers.filters[ch * 8..ch * 8 + head.filters],
            )?;
            dsp::synthesize(
                spectrum,
                &mut self.buffers.overlap[ch * 1024..(ch + 1) * 1024],
                self.buffers.time,
                self.buffers.short,
                self.buffers.fft,
                self.buffers.pcm,
                ch,
                channels,
                head.ics.sequence,
                head.ics.shape,
                self.previous[ch],
            )?;
            self.previous[ch] = Some(head.ics.shape);
        }
        self.detail = None;
        Ok(())
    }
}
impl Resources for AacPackets {
    fn demand(&self) -> Option<DecoderDemand> {
        let config = self.config?;
        Some(DecoderDemand {
            max_unit_frames: 1024,
            unit_frames_capacity: u32::try_from(
                self.frame_capacity(usize::from(config.channels())),
            )
            .unwrap_or(u32::MAX),
            max_unit_bytes: 0,
            window: 0,
            decode_unit: &FRAME,
            input_unit: &FRAME,
        })
    }
    fn capacity_rejection(&self) -> Option<CapabilityError> {
        match self.detail {
            Some(Detail::Workspace {
                required,
                available,
            }) => Some(CapabilityError::DecodeUnit {
                frames: required as u32,
                max: u32::try_from(available).unwrap_or(u32::MAX),
                unit: &FRAME,
            }),
            _ => None,
        }
    }
}
impl qy_codec_mp4::Packets for AacPackets {
    fn identify(&self, entry: &[u8]) -> Result<SourceFormat, DecodeError> {
        Config::parse_asc(crate::esds::audio_specific_config(entry)?)?.format()
    }
    fn reset(&mut self) {
        AacPackets::reset(self);
    }
    fn configure(&mut self, entry: &[u8]) -> Result<SourceFormat, DecodeError> {
        self.reset();
        self.detail = Some(Detail::Configuration);
        let asc = crate::esds::audio_specific_config(entry)?;
        self.configure(Config::parse_asc(asc)?)
    }
    fn decode_packet(&mut self, b: &[u8]) -> Result<usize, DecodeError> {
        AacPackets::decode_packet(self, b)
    }
    fn pcm(&self) -> &[i32] {
        AacPackets::pcm(self)
    }
    fn release(&mut self, n: usize) {
        AacPackets::release(self, n);
    }
    fn truncate(&mut self, n: usize) {
        AacPackets::truncate(self, n);
    }
    fn seekable(&self) -> bool {
        false
    } // overlap/PNS state requires sequential pre-roll
    fn valid_duration(&self, frames: usize, duration: usize, last: bool) -> bool {
        frames == duration || (last && duration != 0 && duration < frames)
    }
}
fn skip_fill(bits: &mut Bits<'_>, bytes: usize) -> Result<(), DecodeError> {
    let end = bits
        .position()
        .checked_add(bytes * 8)
        .ok_or(DecodeError::Malformed)?;
    while bits.position() < end {
        match bits.read(4)? {
            0 => {
                bits.skip(
                    end.checked_sub(bits.position())
                        .ok_or(DecodeError::Malformed)?,
                )?;
            }
            1 => {
                if bits.read(4)? != 0 {
                    return Err(DecodeError::Malformed);
                }
                while bits.position() < end {
                    if bits.read(8)? != 0xa5 {
                        return Err(DecodeError::Malformed);
                    }
                }
            }
            11 => {
                if bits.read(1)? != 0 {
                    bits.skip(8)?;
                }
                if bits.read(1)? != 0 {
                    loop {
                        bits.skip(7)?;
                        if bits.read(1)? == 0 {
                            break;
                        }
                    }
                }
                let mut bands = 1;
                if bits.read(1)? != 0 {
                    bands += bits.read(4)? as usize;
                    bits.skip(4 + bands * 8)?;
                }
                if bits.read(1)? != 0 {
                    bits.skip(8)?;
                }
                bits.skip(bands * 8)?;
            }
            2 => {
                if bits.read(4)? == 0 {
                    let mut length = 0usize;
                    loop {
                        let part = bits.read(8)? as usize;
                        length = length.checked_add(part).ok_or(DecodeError::Malformed)?;
                        if bits.position() > end {
                            return Err(DecodeError::Malformed);
                        }
                        if part != 255 {
                            break;
                        }
                    }
                    bits.skip(length.checked_mul(8).ok_or(DecodeError::Malformed)?)?;
                } else {
                    // Table 4.57: unknown data-element versions consume the
                    // remaining fill payload, with align=0.
                    bits.skip(
                        end.checked_sub(bits.position())
                            .ok_or(DecodeError::Malformed)?,
                    )?;
                }
            }
            12..=14 => return Err(DecodeError::Unsupported), // Surround / SBR
            _ => {
                // ISO/IEC 14496-3:2009 table 4.57 explicitly discards reserved
                // extension payloads. They are ancillary, not AAC tools.
                bits.skip(
                    end.checked_sub(bits.position())
                        .ok_or(DecodeError::Malformed)?,
                )?;
            }
        }
        if bits.position() > end {
            return Err(DecodeError::Malformed);
        }
    }
    Ok(())
}

#[cfg(test)]
mod fill_tests {
    use super::*;
    #[test]
    fn ancillary_reserved_and_enhancement_payloads() {
        for bytes in [
            &[0x20, 2, 0xaa, 0xbb][..],
            &[0x25, 0xaa][..],
            &[0x55, 0xaa][..],
            &[0x10, 0xa5][..],
        ] {
            let mut bits = Bits::new(bytes);
            assert_eq!(skip_fill(&mut bits, bytes.len()), Ok(()));
            assert_eq!(bits.position(), bytes.len() * 8);
        }
        for kind in 12..=14 {
            assert_eq!(
                skip_fill(&mut Bits::new(&[kind << 4]), 1),
                Err(DecodeError::Unsupported)
            );
        }
        assert_eq!(
            skip_fill(&mut Bits::new(&[0x20, 3, 0xaa]), 3),
            Err(DecodeError::Truncated)
        );
        assert_eq!(
            skip_fill(&mut Bits::new(&[0x20, 1, 0xaa]), 2),
            Err(DecodeError::Malformed)
        );
        assert_eq!(
            skip_fill(&mut Bits::new(&[0x10, 0]), 2),
            Err(DecodeError::Malformed)
        );
    }
}
