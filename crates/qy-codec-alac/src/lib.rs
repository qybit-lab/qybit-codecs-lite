//! ALAC v0, an independent integer implementation of Apple's published format.
//! See plugins/docs/specs/alac/SOURCES.md. No production decoder dependencies.
#![no_std]
#![forbid(unsafe_code)]
use qy_codec_mp4::{
    Packets,
    bits::{Bits, sign},
};
pub type AlacDecoder = qy_codec_mp4::Mp4Decoder<AlacPackets>;
use qy_core::engine::{CapabilityError, DecoderDemand, Resources, Unit};
use qy_core::{ChannelLayout, DecodeError, SourceFormat};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Detail {
    Configuration,
    Version,
    Layout,
    Workspace { required: usize, available: usize },
    Element,
    Header,
    FrameLength,
    Predictor,
    Rice,
    PacketLength,
    Truncated,
}
#[derive(Debug, Clone, Copy)]
pub struct Config {
    pub frame_length: u32,
    pub bits: u8,
    pub channels: u8,
    pub sample_rate: u32,
    pub pb: u8,
    pub mb: u8,
    pub kb: u8,
}
impl Config {
    pub fn parse(b: &[u8]) -> Result<Self, DecodeError> {
        let h = b.get(..24).ok_or(DecodeError::Truncated)?;
        let u32at = |i| u32::from_be_bytes([h[i], h[i + 1], h[i + 2], h[i + 3]]);
        if h[4] != 0 {
            return Err(DecodeError::Unsupported);
        }
        if (h[5] == 0 || h[5] > 32)
            || h[9] == 0
            || h[8] == 0
            || h[8] > 31
            || u32at(0) == 0
            || u32at(20) == 0
        {
            return Err(DecodeError::Malformed);
        }
        if !matches!(h[5], 16 | 20 | 24 | 32) {
            return Err(DecodeError::Unsupported);
        }
        if b.len() != 24 {
            let layout = b.get(24..48).ok_or(DecodeError::Malformed)?;
            if b.len() != 48
                || layout[..4] != 24u32.to_be_bytes()
                || &layout[4..8] != b"chan"
                || layout[8..12] != [0; 4]
                || layout[16..24] != [0; 8]
            {
                return Err(DecodeError::Malformed);
            }
            let tag = u32::from_be_bytes([layout[12], layout[13], layout[14], layout[15]]);
            let expected = match h[9] {
                1 => (100u32 << 16) | 1,
                2 => (101u32 << 16) | 2,
                _ => 0,
            };
            if tag != expected {
                return Err(DecodeError::Unsupported);
            }
        }
        if h[9] > 2 {
            return Err(DecodeError::Unsupported);
        }
        Ok(Self {
            frame_length: u32at(0),
            bits: h[5],
            pb: h[6],
            mb: h[7],
            kb: h[8],
            channels: h[9],
            sample_rate: u32at(20),
        })
    }
    pub fn format(self) -> Result<SourceFormat, DecodeError> {
        let layout = if self.channels == 1 {
            ChannelLayout::MONO
        } else {
            ChannelLayout::STEREO
        };
        SourceFormat::with_layout(self.sample_rate, layout, self.bits)
            .map_err(|_| DecodeError::Unsupported)
    }
}
static FRAME: Unit = Unit {
    codec: "ALAC",
    name: "packet",
};
/// Host-provided output and planar prediction workspace. No large inline arrays.
pub struct AlacPackets {
    pcm: &'static mut [i32],
    work: &'static mut [i64],
    config: Option<Config>,
    start: usize,
    end: usize,
    detail: Option<Detail>,
}
impl AlacPackets {
    pub fn new(pcm: &'static mut [i32], work: &'static mut [i64]) -> Result<Self, DecodeError> {
        if pcm.is_empty() || work.is_empty() {
            return Err(DecodeError::CapacityExceeded);
        }
        Ok(Self {
            pcm,
            work,
            config: None,
            start: 0,
            end: 0,
            detail: None,
        })
    }
    pub fn last_detail(&self) -> Option<Detail> {
        self.detail
    }
    pub fn config(&self) -> Option<Config> {
        self.config
    }
    pub fn configure_cookie(&mut self, cookie: &[u8]) -> Result<SourceFormat, DecodeError> {
        self.reset();
        let cfg = Config::parse(cookie).inspect_err(|_| {
            self.detail = Some(Detail::Configuration);
        })?;
        let required = (cfg.frame_length as usize)
            .checked_mul(usize::from(cfg.channels))
            .ok_or(DecodeError::CapacityExceeded)?;
        self.config = Some(cfg);
        let available = self.pcm.len().min(self.work.len());
        if required > available {
            self.detail = Some(Detail::Workspace {
                required,
                available,
            });
            return Err(DecodeError::CapacityExceeded);
        }
        self.config = Some(cfg);
        cfg.format()
    }
    fn reject(&mut self, e: DecodeError, d: Detail) -> DecodeError {
        self.detail = Some(d);
        e
    }
    fn packet(&mut self, bytes: &[u8]) -> Result<usize, DecodeError> {
        let cfg = self.config.ok_or(DecodeError::Malformed)?;
        let channels = usize::from(cfg.channels);
        let mut bits = Bits::new(bytes);
        let mut channel = 0;
        let mut packet_frames = None;
        loop {
            let element = bits.read(3)?;
            match element {
                7 => {
                    bits.align()?;
                    if bits.position() / 8 != bytes.len() || channel != channels {
                        return Err(self.reject(DecodeError::Malformed, Detail::PacketLength));
                    }
                    break;
                }
                6 => {
                    let mut n = bits.read(4)? as usize;
                    if n == 15 {
                        n += bits.read(8)? as usize;
                        n -= 1;
                    }
                    bits.skip(n * 8)?;
                    continue;
                }
                4 => {
                    bits.read(4)?;
                    let align = bits.read(1)?;
                    let mut n = bits.read(8)? as usize;
                    if n == 255 {
                        n += bits.read(8)? as usize;
                    }
                    if align != 0 {
                        bits.align()?;
                    }
                    bits.skip(n * 8)?;
                    continue;
                }
                0 | 1 | 3 => {}
                _ => return Err(self.reject(DecodeError::Unsupported, Detail::Element)),
            }
            let count = if element == 1 { 2 } else { 1 };
            if channel + count > channels {
                return Err(self.reject(DecodeError::Malformed, Detail::Element));
            }
            bits.read(4)?;
            if bits.read(12)? != 0 {
                return Err(self.reject(DecodeError::Malformed, Detail::Header));
            }
            let partial = bits.read(1)? != 0;
            let shift = bits.read(2)? as u32 * 8;
            let raw = bits.read(1)? != 0;
            if shift == 24 || (!raw && shift >= u32::from(cfg.bits)) {
                return Err(self.reject(DecodeError::Malformed, Detail::Header));
            }
            let n = if partial {
                bits.read(32)? as usize
            } else {
                cfg.frame_length as usize
            };
            if n == 0 || n > cfg.frame_length as usize || packet_frames.is_some_and(|old| old != n)
            {
                return Err(self.reject(DecodeError::Malformed, Detail::FrameLength));
            }
            packet_frames = Some(n);
            if raw {
                if shift != 0 {
                    return Err(self.reject(DecodeError::Malformed, Detail::Header));
                }
                for i in 0..n {
                    for ch in 0..count {
                        self.pcm[i * channels + channel + ch] =
                            bits.signed(u32::from(cfg.bits))? as i32;
                    }
                }
            } else {
                let mix_bits = bits.read(8)? as u32;
                let mix_weight = bits.signed(8)?;
                if mix_bits > 31 {
                    return Err(self.reject(DecodeError::Malformed, Detail::Header));
                }
                let mut predictors = [Predictor::EMPTY; 2];
                for p in &mut predictors[..count] {
                    p.mode = bits.read(4)? as u8;
                    p.quant = bits.read(4)? as u32;
                    p.factor = bits.read(3)? as u32;
                    p.order = bits.read(5)? as usize;
                    for coefficient in &mut p.coefficients[..p.order] {
                        *coefficient = bits.signed(16)? as i16;
                    }
                }
                let mut low = bits.clone();
                let low_count = n
                    .checked_mul(count)
                    .and_then(|v| v.checked_mul(shift as usize))
                    .ok_or(DecodeError::Malformed)?;
                bits.skip(low_count)?;
                let width = u32::from(cfg.bits) - shift + u32::from(count == 2);
                for (ch, p) in predictors[..count].iter_mut().enumerate() {
                    let plane = &mut self.work[ch * n..(ch + 1) * n];
                    residuals(&mut bits, plane, cfg, p.factor, width)?;
                    if p.mode != 0 {
                        integrate(plane, width);
                    }
                    predict(plane, p, width);
                }
                for i in 0..n {
                    let mut u = self.work[i];
                    let mut v = if count == 2 { self.work[n + i] } else { 0 };
                    if count == 2 && mix_weight != 0 {
                        let left = u + v - ((mix_weight * v) >> mix_bits);
                        v = left - v;
                        u = left;
                    }
                    self.pcm[i * channels + channel] =
                        sign((u << shift) | low.read(shift)? as i64, u32::from(cfg.bits)) as i32;
                    if count == 2 {
                        self.pcm[i * channels + channel + 1] =
                            sign((v << shift) | low.read(shift)? as i64, u32::from(cfg.bits))
                                as i32;
                    }
                }
            }
            channel += count;
        }
        let n = packet_frames.ok_or(DecodeError::Malformed)?;
        self.start = 0;
        self.end = n * channels;
        Ok(n)
    }
}
#[derive(Clone, Copy)]
struct Predictor {
    coefficients: [i16; 31],
    order: usize,
    mode: u8,
    quant: u32,
    factor: u32,
}
impl Predictor {
    const EMPTY: Self = Self {
        coefficients: [0; 31],
        order: 0,
        mode: 0,
        quant: 0,
        factor: 0,
    };
}
fn rice(bits: &mut Bits<'_>, k: u32, width: u32, divisor: u64) -> Result<u64, DecodeError> {
    let mut q = 0;
    while q < 9 {
        if bits.read(1)? == 0 {
            break;
        }
        q += 1;
    }
    if q == 9 {
        return bits.read(width);
    }
    let mut value = q * divisor;
    if k != 1 {
        let rem = bits.read(k)?;
        if rem >= 2 {
            value += rem - 1;
        } else {
            bits.rewind_one()?;
        }
    }
    Ok(value)
}
fn residuals(
    bits: &mut Bits<'_>,
    out: &mut [i64],
    cfg: Config,
    factor: u32,
    width: u32,
) -> Result<(), DecodeError> {
    let mut history = u64::from(cfg.mb);
    let pb = u64::from(cfg.pb) * u64::from(factor) / 4;
    let mut adjustment = 0u64;
    let mut at = 0;
    while at < out.len() {
        let k = (63 - ((history >> 9) + 3).leading_zeros()).min(u32::from(cfg.kb));
        let n = rice(bits, k, width, (1u64 << k) - 1)?;
        let mapped = n + adjustment;
        out[at] = if mapped & 1 != 0 {
            -((mapped >> 1) as i64) - 1
        } else {
            (mapped >> 1) as i64
        };
        at += 1;
        history = history + pb * mapped - ((pb * history) >> 9);
        if n > 65535 {
            history = 65535;
        }
        adjustment = 0;
        if history < 128 && at < out.len() {
            let h = history as u32;
            let k = h.leading_zeros() - 24 + ((h + 16) >> 6);
            let run = rice(bits, k, 16, ((1u64 << k) - 1) & ((1u64 << cfg.kb) - 1))?;
            if run > (out.len() - at) as u64 {
                return Err(DecodeError::Malformed);
            }
            out[at..at + run as usize].fill(0);
            at += run as usize;
            adjustment = u64::from(run < 65535);
            history = 0;
        }
    }
    Ok(())
}
fn integrate(out: &mut [i64], width: u32) {
    for i in 1..out.len() {
        out[i] = sign(out[i] + out[i - 1], width);
    }
}
fn predict(out: &mut [i64], p: &mut Predictor, width: u32) {
    if p.order == 0 {
        return;
    }
    if p.order == 31 {
        integrate(out, width);
        return;
    }
    for i in 1..(p.order + 1).min(out.len()) {
        out[i] = sign(out[i] + out[i - 1], width);
    }
    for i in p.order + 1..out.len() {
        let base = out[i - p.order - 1];
        let residual = out[i];
        let mut sum = if p.quant == 0 {
            0
        } else {
            1i64 << (p.quant - 1)
        };
        for j in 0..p.order {
            sum += (out[i - j - 1] - base) * i64::from(p.coefficients[j]);
        }
        out[i] = sign(base + (sum >> p.quant) + residual, width);
        let direction = residual.signum();
        let mut remaining = residual;
        if direction == 0 {
            continue;
        }
        for j in (0..p.order).rev() {
            let d = base - out[i - j - 1];
            let change = d.signum() * direction;
            p.coefficients[j] = p.coefficients[j].wrapping_sub(change as i16);
            remaining -= (p.order - j) as i64 * ((change * d) >> p.quant);
            if (direction > 0 && remaining <= 0) || (direction < 0 && remaining >= 0) {
                break;
            }
        }
    }
}
impl Packets for AlacPackets {
    fn reset(&mut self) {
        self.config = None;
        self.start = 0;
        self.end = 0;
        self.detail = None;
    }
    fn identify(&self, entry: &[u8]) -> Result<SourceFormat, DecodeError> {
        Config::parse(sample_cookie(entry)?)?.format()
    }
    fn configure(&mut self, entry: &[u8]) -> Result<SourceFormat, DecodeError> {
        self.configure_cookie(sample_cookie(entry)?)
    }
    fn decode_packet(&mut self, bytes: &[u8]) -> Result<usize, DecodeError> {
        self.start = 0;
        self.end = 0;
        match self.packet(bytes) {
            Ok(n) => Ok(n),
            Err(e) => {
                self.start = 0;
                self.end = 0;
                if self.detail.is_none() {
                    self.detail = Some(if e == DecodeError::Truncated {
                        Detail::Truncated
                    } else {
                        Detail::Header
                    });
                }
                Err(e)
            }
        }
    }
    fn pcm(&self) -> &[i32] {
        &self.pcm[self.start..self.end]
    }
    fn release(&mut self, frames: usize) {
        let width = self.config.map_or(1, |c| usize::from(c.channels));
        self.start = self
            .start
            .saturating_add(frames.saturating_mul(width))
            .min(self.end);
    }

    fn truncate(&mut self, frames: usize) {
        let width = self.config.map_or(1, |c| usize::from(c.channels));
        self.end = self
            .end
            .min(self.start.saturating_add(frames.saturating_mul(width)));
    }
}
impl Resources for AlacPackets {
    fn demand(&self) -> Option<DecoderDemand> {
        let cfg = self.config?;
        Some(DecoderDemand {
            max_unit_frames: cfg.frame_length,
            unit_frames_capacity: u32::try_from(
                self.pcm.len().min(self.work.len()) / usize::from(cfg.channels),
            )
            .unwrap_or(u32::MAX),
            max_unit_bytes: 0, // authoritative compressed sizes are in the container
            window: 0,         // supplied by the container, not by the packet codec
            decode_unit: &FRAME,
            input_unit: &FRAME,
        })
    }
    fn capacity_rejection(&self) -> Option<CapabilityError> {
        match (self.detail, self.config) {
            (Some(Detail::Workspace { available, .. }), Some(cfg)) => {
                Some(CapabilityError::DecodeUnit {
                    frames: cfg.frame_length,
                    max: u32::try_from(available / usize::from(cfg.channels)).unwrap_or(u32::MAX),
                    unit: &FRAME,
                })
            }
            _ => None,
        }
    }
}

fn sample_cookie(entry: &[u8]) -> Result<&[u8], DecodeError> {
    // ISO AudioSampleEntry: size/type (8), fixed fields (28), child boxes.
    if entry.get(4..8) != Some(b"alac") {
        return Err(DecodeError::Unsupported);
    }
    let entry_header = if entry.get(..4) == Some(&1u32.to_be_bytes()) {
        16
    } else {
        8
    };
    if entry.len() < entry_header + 28 {
        return Err(DecodeError::Malformed);
    }
    if entry.get(entry_header + 8..entry_header + 10) != Some(&[0, 0]) {
        return Err(DecodeError::Unsupported);
    }
    let mut at = entry_header + 28;
    while at + 8 <= entry.len() {
        let h = &entry[at..at + 8];
        let short = u32::from_be_bytes([h[0], h[1], h[2], h[3]]);
        let (n, header) = if short == 1 {
            let x = entry.get(at + 8..at + 16).ok_or(DecodeError::Malformed)?;
            (
                u64::from_be_bytes([x[0], x[1], x[2], x[3], x[4], x[5], x[6], x[7]]),
                16,
            )
        } else {
            (u64::from(short), 8)
        };
        if n < header as u64 || n > (entry.len() - at) as u64 {
            return Err(DecodeError::Malformed);
        }
        if &h[4..8] == b"alac" {
            if n < (header + 28) as u64 {
                return Err(DecodeError::Malformed);
            }
            if entry.get(at + header..at + header + 4) != Some(&[0; 4]) {
                return Err(DecodeError::Unsupported);
            }
            return Ok(&entry[at + header + 4..at + n as usize]);
        }
        at += n as usize;
    }
    Err(DecodeError::Malformed)
}
