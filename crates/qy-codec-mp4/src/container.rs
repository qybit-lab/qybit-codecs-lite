//! ISO/IEC 14496-12 tables; moov is retained in caller-owned memory.
use crate::Packets;
use qy_core::engine::{CapabilityError, DecoderDemand, Resources, Unit};
use qy_core::{DecodeError, Decoder, Identify, Progress, SeekError, SourceFormat, Status};

pub(crate) fn u32be(b: &[u8], at: usize) -> Result<u32, DecodeError> {
    let a = b
        .get(at..at.checked_add(4).ok_or(DecodeError::Malformed)?)
        .ok_or(DecodeError::Malformed)?;
    Ok(u32::from_be_bytes([a[0], a[1], a[2], a[3]]))
}
fn u64be(b: &[u8], at: usize) -> Result<u64, DecodeError> {
    Ok((u64::from(u32be(b, at)?) << 32) | u64::from(u32be(b, at + 4)?))
}
#[derive(Clone, Copy, Default)]
struct Span {
    at: usize,
    end: usize,
}
fn boxes(b: &[u8], parent: Span, tag: &[u8; 4]) -> Result<Option<Span>, DecodeError> {
    let mut at = parent.at;
    let mut found = None;
    while at < parent.end {
        if parent.end - at < 8 {
            return Err(DecodeError::Malformed);
        }
        let size = u32be(b, at)?;
        let (n, header) = if size == 1 {
            (u64be(b, at + 8)?, 16)
        } else if size == 0 {
            ((parent.end - at) as u64, 8)
        } else {
            (u64::from(size), 8)
        };
        if n < header as u64 || n > (parent.end - at) as u64 {
            return Err(DecodeError::Malformed);
        }
        let end = at + n as usize;
        if b.get(at + 4..at + 8) == Some(tag.as_slice()) {
            if found.is_some() {
                return Err(DecodeError::Malformed);
            }
            found = Some(Span {
                at: at + header,
                end,
            });
        }
        at = end;
    }
    Ok(found)
}
fn child(b: &[u8], p: Span, tag: &[u8; 4]) -> Result<Span, DecodeError> {
    boxes(b, p, tag)?.ok_or(DecodeError::Malformed)
}
#[derive(Clone, Copy, Default)]
struct Table {
    at: usize,
    count: u32,
    stride: usize,
}
impl Table {
    fn value(self, b: &[u8], row: u32, col: usize) -> Result<u32, DecodeError> {
        if row >= self.count {
            return Err(DecodeError::Malformed);
        }
        u32be(b, self.at + row as usize * self.stride + col * 4)
    }
    fn full(b: &[u8], span: Span, stride: usize) -> Result<Self, DecodeError> {
        if span.end - span.at < 8 {
            return Err(DecodeError::Malformed);
        }
        if u32be(b, span.at)? != 0 {
            return Err(DecodeError::Unsupported);
        }
        let count = u32be(b, span.at + 4)?;
        if 8u64 + u64::from(count) * stride as u64 != (span.end - span.at) as u64 {
            return Err(DecodeError::Malformed);
        }
        Ok(Self {
            at: span.at + 8,
            count,
            stride,
        })
    }
}
#[derive(Clone, Copy, Default)]
struct Track {
    sizes: Table,
    offsets: Table,
    sc: Table,
    times: Table,
    default_size: u32,
    packets: u32,
    wide: bool,
    entry: Span,
    timescale: u32,
    trim_start: u64,
    trim_end: u64,
    max_packet: u32,
}
impl Track {
    fn packet_size(self, b: &[u8], i: u32) -> Result<u32, DecodeError> {
        if i >= self.packets {
            return Err(DecodeError::Malformed);
        }
        if self.default_size != 0 {
            Ok(self.default_size)
        } else {
            self.sizes.value(b, i, 0)
        }
    }
    fn offset(self, b: &[u8], i: u32) -> Result<u64, DecodeError> {
        if self.wide {
            u64be(b, self.offsets.at + i as usize * 8)
        } else {
            Ok(u64::from(self.offsets.value(b, i, 0)?))
        }
    }
    fn parse(b: &[u8]) -> Result<Self, DecodeError> {
        let root = Span {
            at: 0,
            end: b.len(),
        };
        let mut selected = None;
        let mut at = 0;
        while at < b.len() {
            let short = u32be(b, at)?;
            let (n, header) = if short == 1 {
                (u64be(b, at + 8)?, 16)
            } else if short == 0 {
                ((b.len() - at) as u64, 8)
            } else {
                (u64::from(short), 8)
            };
            if n < header as u64 || n > (b.len() - at) as u64 {
                return Err(DecodeError::Malformed);
            }
            let n = n as usize;
            if b.get(at + 4..at + 8) == Some(b"trak") {
                let trak = Span {
                    at: at + header,
                    end: at + n,
                };
                let mdia = child(b, trak, b"mdia")?;
                let handler = child(b, mdia, b"hdlr")?;
                if handler.end - handler.at < 24 {
                    return Err(DecodeError::Malformed);
                }
                if b.get(handler.at + 8..handler.at + 12) == Some(b"soun") {
                    if selected.is_some() {
                        return Err(DecodeError::Unsupported);
                    }
                    selected = Some((trak, mdia));
                }
            }
            at += n;
        }
        let (trak, mdia) = selected.ok_or(DecodeError::Unsupported)?;
        let mdhd = child(b, mdia, b"mdhd")?;
        let version = *b.get(mdhd.at).ok_or(DecodeError::Malformed)?;
        let minimum = match version {
            0 => 24,
            1 => 36,
            _ => return Err(DecodeError::Unsupported),
        };
        if mdhd.end - mdhd.at < minimum {
            return Err(DecodeError::Malformed);
        }
        let timescale = match version {
            0 => u32be(b, mdhd.at + 12)?,
            1 => u32be(b, mdhd.at + 20)?,
            _ => return Err(DecodeError::Unsupported),
        };
        if timescale == 0 {
            return Err(DecodeError::Malformed);
        }
        let minf = child(b, mdia, b"minf")?;
        let stbl = child(b, minf, b"stbl")?;
        let stsd = child(b, stbl, b"stsd")?;
        if stsd.end - stsd.at < 8 {
            return Err(DecodeError::Malformed);
        }
        if u32be(b, stsd.at)? != 0 || u32be(b, stsd.at + 4)? != 1 {
            return Err(DecodeError::Unsupported);
        }
        let entry_at = stsd.at + 8;
        let entry_short = u32be(b, entry_at)?;
        let (entry_size, entry_header) = if entry_short == 1 {
            (u64be(b, entry_at + 8)?, 16)
        } else {
            (u64::from(entry_short), 8)
        };
        if entry_size < (entry_header + 28) as u64 || entry_size != (stsd.end - entry_at) as u64 {
            return Err(DecodeError::Malformed);
        }
        let entry = Span {
            at: entry_at,
            end: stsd.end,
        };
        let data_ref = b
            .get(entry.at + entry_header + 6..entry.at + entry_header + 8)
            .ok_or(DecodeError::Malformed)?;
        if data_ref != [0, 1] {
            return Err(DecodeError::Unsupported);
        }
        let dinf = child(b, minf, b"dinf")?;
        let dref = child(b, dinf, b"dref")?;
        if dref.end - dref.at < 8 {
            return Err(DecodeError::Malformed);
        }
        if u32be(b, dref.at)? != 0 || u32be(b, dref.at + 4)? != 1 {
            return Err(DecodeError::Unsupported);
        }
        let url_at = dref.at + 8;
        let url_size = u32be(b, url_at)? as usize;
        if url_size < 12
            || url_size > dref.end - url_at
            || url_at + url_size != dref.end
            || b.get(url_at + 4..url_at + 8) != Some(b"url ")
            || u32be(b, url_at + 8)? != 1
        {
            return Err(DecodeError::Unsupported);
        }
        let times = Table::full(b, child(b, stbl, b"stts")?, 8)?;
        let sc = Table::full(b, child(b, stbl, b"stsc")?, 12)?;
        let stsz = child(b, stbl, b"stsz")?;
        if stsz.end - stsz.at < 12 {
            return Err(DecodeError::Malformed);
        }
        if u32be(b, stsz.at)? != 0 {
            return Err(DecodeError::Unsupported);
        }
        let default_size = u32be(b, stsz.at + 4)?;
        let packets = u32be(b, stsz.at + 8)?;
        let bytes = 12u64
            + if default_size == 0 {
                u64::from(packets) * 4
            } else {
                0
            };
        if bytes != (stsz.end - stsz.at) as u64 {
            return Err(DecodeError::Malformed);
        }
        let sizes = Table {
            at: stsz.at + 12,
            count: packets,
            stride: 4,
        };
        let co = boxes(b, stbl, b"stco")?;
        let co64 = boxes(b, stbl, b"co64")?;
        let (span, wide) = match (co, co64) {
            (Some(a), None) => (a, false),
            (None, Some(a)) => (a, true),
            _ => return Err(DecodeError::Malformed),
        };
        let offsets = Table::full(b, span, if wide { 8 } else { 4 })?;
        let mut count = 0u64;
        let mut total_frames = 0u64;
        for i in 0..times.count {
            let n = times.value(b, i, 0)?;
            let duration = times.value(b, i, 1)?;
            if n == 0 || duration == 0 {
                return Err(DecodeError::Malformed);
            }
            count += u64::from(n);
            total_frames = total_frames
                .checked_add(u64::from(n) * u64::from(duration))
                .ok_or(DecodeError::Malformed)?;
        }
        if count != u64::from(packets) {
            return Err(DecodeError::Malformed);
        }
        let mut mapped = 0u64;
        for i in 0..sc.count {
            let first = sc.value(b, i, 0)?;
            let per = sc.value(b, i, 1)?;
            let description = sc.value(b, i, 2)?;
            let next = if i + 1 < sc.count {
                sc.value(b, i + 1, 0)?
            } else {
                offsets.count.checked_add(1).ok_or(DecodeError::Malformed)?
            };
            if (i == 0 && first != 1)
                || first >= next
                || first > offsets.count
                || next > offsets.count + 1
                || per == 0
            {
                return Err(DecodeError::Malformed);
            }
            if description != 1 {
                return Err(DecodeError::Unsupported);
            }
            mapped += u64::from(next - first) * u64::from(per);
        }
        if mapped != u64::from(packets) {
            return Err(DecodeError::Malformed);
        }
        let mut track = Self {
            sizes,
            offsets,
            sc,
            times,
            default_size,
            packets,
            wide,
            entry,
            timescale,
            trim_start: 0,
            trim_end: total_frames,
            max_packet: default_size,
        };
        if default_size == 0 {
            for i in 0..packets {
                let size = track.packet_size(b, i)?;
                if size == 0 {
                    return Err(DecodeError::Malformed);
                }
                track.max_packet = track.max_packet.max(size);
            }
        }
        // Validate monotonic, non-overlapping audio chunks before publishing PCM.
        let mut last_end = 0u64;
        let mut sample = 0u32;
        let mut row = 0;
        for chunk in 0..offsets.count {
            if row + 1 < sc.count && sc.value(b, row + 1, 0)? == chunk + 1 {
                row += 1;
            }
            let begin = track.offset(b, chunk)?;
            if begin < last_end {
                return Err(DecodeError::Unsupported);
            }
            let per = sc.value(b, row, 1)?;
            let mut end = begin;
            if default_size != 0 {
                end = end
                    .checked_add(u64::from(per) * u64::from(default_size))
                    .ok_or(DecodeError::Malformed)?;
                sample = sample.checked_add(per).ok_or(DecodeError::Malformed)?;
            } else {
                for _ in 0..per {
                    end = end
                        .checked_add(u64::from(track.packet_size(b, sample)?))
                        .ok_or(DecodeError::Malformed)?;
                    sample += 1;
                }
            }
            last_end = end;
        }
        if let Some(edts) = boxes(b, trak, b"edts")? {
            let elst = child(b, edts, b"elst")?;
            if elst.end - elst.at < 8 {
                return Err(DecodeError::Malformed);
            }
            let vf = u32be(b, elst.at)?;
            let entries = u32be(b, elst.at + 4)?;
            if entries != 1 || vf > 0x0100_0000 || vf & 0x00ff_ffff != 0 {
                return Err(DecodeError::Unsupported);
            }
            let (duration, media, rate_at) = if vf == 0 {
                (
                    u64::from(u32be(b, elst.at + 8)?),
                    i64::from(u32be(b, elst.at + 12)? as i32),
                    elst.at + 16,
                )
            } else {
                (
                    u64be(b, elst.at + 8)?,
                    u64be(b, elst.at + 16)? as i64,
                    elst.at + 24,
                )
            };
            if rate_at + 4 != elst.end || u32be(b, rate_at)? != 0x0001_0000 || media < 0 {
                return Err(DecodeError::Unsupported);
            }
            let mvhd = child(b, root, b"mvhd")?;
            if mvhd.end - mvhd.at < 20 {
                return Err(DecodeError::Malformed);
            }
            let mvver = *b.get(mvhd.at).ok_or(DecodeError::Malformed)?;
            if mvver == 1 && mvhd.end - mvhd.at < 24 {
                return Err(DecodeError::Malformed);
            }
            let movie_scale = match mvver {
                0 => u32be(b, mvhd.at + 12)?,
                1 => u32be(b, mvhd.at + 20)?,
                _ => return Err(DecodeError::Unsupported),
            };
            if movie_scale == 0 {
                return Err(DecodeError::Malformed);
            }
            track.trim_start = media as u64;
            let scaled = u128::from(duration) * u128::from(timescale);
            let span = scaled / u128::from(movie_scale);
            // A coarse movie clock can extend beyond the available media. Clamp
            // that end, but never silently round an edit inside an audio sample.
            if scaled % u128::from(movie_scale) != 0
                && span < u128::from(total_frames.saturating_sub(track.trim_start))
            {
                return Err(DecodeError::Unsupported);
            }
            track.trim_end = track
                .trim_start
                .checked_add(u64::try_from(span).map_err(|_| DecodeError::Malformed)?)
                .ok_or(DecodeError::Malformed)?
                .min(total_frames);
            if track.trim_start > track.trim_end {
                return Err(DecodeError::Malformed);
            }
        }
        Ok(track)
    }
}
#[derive(Clone, Copy, Default)]
struct Cursor {
    sample: u32,
    chunk: u32,
    in_chunk: u32,
    sc_row: u32,
    time_row: u32,
    time_used: u32,
    offset: u64,
    frame: u64,
}
impl Cursor {
    fn new(t: Track, b: &[u8]) -> Result<Self, DecodeError> {
        Ok(Self {
            offset: if t.packets != 0 { t.offset(b, 0)? } else { 0 },
            ..Self::default()
        })
    }
    fn at_frame(t: Track, b: &[u8], target: u64) -> Result<Self, DecodeError> {
        let mut c = Self::default();
        let mut before = 0u64;
        let mut samples = 0u64;
        let mut found = false;
        for row in 0..t.times.count {
            let count = u64::from(t.times.value(b, row, 0)?);
            let duration = u64::from(t.times.value(b, row, 1)?);
            let end = before
                .checked_add(count * duration)
                .ok_or(DecodeError::Malformed)?;
            if target < end {
                let within = (target - before) / duration;
                c.sample = u32::try_from(samples + within).map_err(|_| DecodeError::Malformed)?;
                c.frame = before + within * duration;
                c.time_row = row;
                c.time_used = within as u32;
                found = true;
                break;
            }
            before = end;
            samples += count;
        }
        if !found {
            return Err(DecodeError::Malformed);
        }
        let mut sample_before = 0u64;
        for row in 0..t.sc.count {
            let first = t.sc.value(b, row, 0)?;
            let per = u64::from(t.sc.value(b, row, 1)?);
            let next = if row + 1 < t.sc.count {
                t.sc.value(b, row + 1, 0)?
            } else {
                t.offsets.count + 1
            };
            let span = u64::from(next - first) * per;
            if u64::from(c.sample) < sample_before + span {
                let local = u64::from(c.sample) - sample_before;
                c.chunk = first - 1 + (local / per) as u32;
                c.in_chunk = (local % per) as u32;
                c.sc_row = row;
                c.offset = t.offset(b, c.chunk)?;
                if t.default_size != 0 {
                    c.offset = c
                        .offset
                        .checked_add(u64::from(c.in_chunk) * u64::from(t.default_size))
                        .ok_or(DecodeError::Malformed)?;
                } else {
                    for index in c.sample - c.in_chunk..c.sample {
                        c.offset = c
                            .offset
                            .checked_add(u64::from(t.packet_size(b, index)?))
                            .ok_or(DecodeError::Malformed)?;
                    }
                }
                return Ok(c);
            }
            sample_before += span;
        }
        Err(DecodeError::Malformed)
    }
    fn advance(&mut self, t: Track, b: &[u8]) -> Result<(), DecodeError> {
        self.frame = self
            .frame
            .checked_add(u64::from(t.times.value(b, self.time_row, 1)?))
            .ok_or(DecodeError::Malformed)?;
        self.offset = self
            .offset
            .checked_add(u64::from(t.packet_size(b, self.sample)?))
            .ok_or(DecodeError::Malformed)?;
        self.sample += 1;
        self.in_chunk += 1;
        self.time_used += 1;
        if self.sample == t.packets {
            return Ok(());
        }
        if self.time_used == t.times.value(b, self.time_row, 0)? {
            self.time_row += 1;
            self.time_used = 0;
        }
        if self.in_chunk == t.sc.value(b, self.sc_row, 1)? {
            self.chunk += 1;
            self.in_chunk = 0;
            self.offset = t.offset(b, self.chunk)?;
            if self.sc_row + 1 < t.sc.count && t.sc.value(b, self.sc_row + 1, 0)? == self.chunk + 1
            {
                self.sc_row += 1;
            }
        }
        Ok(())
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Detail {
    Box,
    DuplicateMoov,
    MetadataCapacity { required: u64, available: usize },
    InputCapacity { required: u32, available: usize },
    TailMoov,
    Fragmented,
    Tables,
    Timing,
    Packet,
    Truncated,
}
#[derive(Clone, Copy)]
enum State {
    Header,
    Skip(u64),
    Moov { length: usize, filled: usize },
    Media { end: Option<u64> },
    End,
}
static MOOV: Unit = Unit {
    codec: "M4A",
    name: "moov metadata",
};
static PACKET: Unit = Unit {
    codec: "M4A",
    name: "audio packet",
};
/// Streaming Decoder for an audio track with front or tail moov. State and tables
/// live in host slices; it never calls I/O or invents PCM on a damaged packet.
pub struct Mp4Decoder<A: Packets> {
    audio: A,
    metadata: &'static mut [u8],
    metadata_len: usize,
    input_capacity: usize,
    state: State,
    offset: u64,
    track: Option<Track>,
    cursor: Cursor,
    format: Option<SourceFormat>,
    failure: Option<DecodeError>,
    detail: Option<Detail>,
    discard: u64,
    limit: u64,
    media_end: Option<u64>,
    first_media: Option<u64>,
    moov_at: Option<u64>,
    jump: Option<u64>,
}
impl<A: Packets> Mp4Decoder<A> {
    pub fn new(
        audio: A,
        metadata: &'static mut [u8],
        input_capacity: usize,
    ) -> Result<Self, DecodeError> {
        if metadata.is_empty() || input_capacity < 16 {
            return Err(DecodeError::CapacityExceeded);
        }
        Ok(Self {
            audio,
            metadata,
            metadata_len: 0,
            input_capacity,
            state: State::Header,
            offset: 0,
            track: None,
            cursor: Cursor::default(),
            format: None,
            failure: None,
            detail: None,
            discard: 0,
            limit: 0,
            media_end: None,
            first_media: None,
            moov_at: None,
            jump: None,
        })
    }
    pub fn audio(&self) -> &A {
        &self.audio
    }
    pub fn required_window(&self) -> usize {
        self.input_capacity
    }
    pub fn last_detail(&self) -> Option<Detail> {
        self.detail
    }
    pub fn declared_frames(&self) -> Option<u64> {
        self.track.map(|t| t.trim_end - t.trim_start)
    }
    /// Prefix recognition without copying metadata or changing decoder state.
    /// A recognized ftyp owns the container even when its tail index is not in
    /// this prefix. Track and codec configuration use the production parsers.
    pub fn identify(&self, head: &[u8], eof: bool) -> Identify<Detail> {
        let more = |total, container| {
            if eof {
                Identify::Rejected {
                    error: DecodeError::Truncated,
                    detail: Some(Detail::Truncated),
                }
            } else {
                Identify::NeedMore { total, container }
            }
        };
        let reject = |error, detail| Identify::Rejected { error, detail };
        if head.len() < 8 {
            if head.len() > 4 && !b"ftyp".starts_with(&head[4..]) {
                return Identify::Foreign;
            }
            return if eof {
                Identify::Foreign
            } else {
                more(head.len() as u64 + 1, false)
            };
        }
        if head.get(4..8) != Some(b"ftyp") {
            return Identify::Foreign;
        }
        let mut at = 0usize;
        loop {
            let Some(h) = head.get(at..).filter(|h| h.len() >= 8) else {
                return more((at as u64).saturating_add(8), true);
            };
            let short = u32::from_be_bytes([h[0], h[1], h[2], h[3]]);
            let header = if short == 1 { 16 } else { 8 };
            if h.len() < header {
                return more(at as u64 + header as u64, true);
            }
            let n = if short == 1 {
                match u64be(h, 8) {
                    Ok(n) => n,
                    Err(e) => return reject(e, Some(Detail::Box)),
                }
            } else if short == 0 {
                return match &h[4..8] {
                    b"moov" => reject(DecodeError::Unsupported, None),
                    b"mdat" => reject(DecodeError::Unsupported, Some(Detail::TailMoov)),
                    b"moof" => reject(DecodeError::Unsupported, Some(Detail::Fragmented)),
                    // Unknown zero-sized boxes own the rest of the source;
                    // the streaming parser cannot find a following index.
                    _ => more(head.len() as u64 + 1, true),
                };
            } else {
                u64::from(short)
            };
            if n < header as u64 {
                return reject(DecodeError::Malformed, Some(Detail::Box));
            }
            let Some(end) = (at as u64).checked_add(n) else {
                return reject(DecodeError::Malformed, None);
            };
            if &h[4..8] == b"moof" {
                return reject(DecodeError::Unsupported, Some(Detail::Fragmented));
            }
            if &h[4..8] == b"moov" {
                if n > h.len() as u64 {
                    return more(end, true);
                }
                let b = &h[header..n as usize];
                let t = match Track::parse(b) {
                    Ok(t) => t,
                    Err(e) => return reject(e, Some(Detail::Tables)),
                };
                let f = match self.audio.identify(&b[t.entry.at..t.entry.end]) {
                    Ok(f) => f,
                    Err(e) => return reject(e, None),
                };
                if f.sample_rate() != t.timescale {
                    return reject(DecodeError::Unsupported, Some(Detail::Timing));
                }
                let data_start = if t.packets == 0 {
                    end
                } else {
                    match t.offset(b, 0) {
                        Ok(o) => o,
                        Err(e) => return reject(e, Some(Detail::Tables)),
                    }
                };
                if t.packets == 0 {
                    return Identify::Supported {
                        format: f,
                        data_start,
                    };
                }
                // A valid moov alone is not enough: a damaged top-level box
                // before the first packet must not be reported as Supported.
                let packet = match t.packet_size(b, 0) {
                    Ok(n) => n,
                    Err(e) => return reject(e, Some(Detail::Tables)),
                };
                return identify_media(head, eof, f, data_start, packet, at as u64);
            }
            let Ok(next) = usize::try_from(end) else {
                return more(end.saturating_add(8), true);
            };
            at = next;
        }
    }
    fn fail(&mut self, e: DecodeError, d: Detail) -> DecodeError {
        self.detail = Some(d);
        e
    }
    fn advance(&mut self, n: usize) -> Result<(), DecodeError> {
        self.offset = self
            .offset
            .checked_add(n as u64)
            .ok_or(DecodeError::Malformed)?;
        Ok(())
    }
    fn need(&mut self, n: usize, eof: bool) -> Result<Progress, DecodeError> {
        if eof {
            Err(self.fail(DecodeError::Truncated, Detail::Truncated))
        } else {
            Ok(Progress {
                consumed: n,
                status: Status::NeedInput,
            })
        }
    }
    fn inner(&mut self, input: &[u8], eof: bool) -> Result<Progress, DecodeError> {
        if !self.audio.pcm().is_empty() {
            return Ok(Progress {
                consumed: 0,
                status: Status::NeedOutput,
            });
        }
        let mut pos = 0;
        loop {
            match self.state {
                State::End => {
                    return Ok(Progress {
                        consumed: pos,
                        status: Status::End,
                    });
                }
                State::Header => {
                    if pos == input.len() && eof {
                        if self.track.is_some_and(|t| self.cursor.sample == t.packets) {
                            self.state = State::End;
                            continue;
                        }
                        return Err(self.fail(DecodeError::Truncated, Detail::Truncated));
                    }
                    if input.len() - pos < 8 {
                        return self.need(pos, eof);
                    }
                    let size = u32be(input, pos)?;
                    let header = if size == 1 { 16 } else { 8 };
                    if input.len() - pos < header {
                        return self.need(pos, eof);
                    }
                    let n = if size == 1 {
                        Some(u64be(input, pos + 8)?)
                    } else if size == 0 {
                        None
                    } else {
                        Some(u64::from(size))
                    };
                    if n.is_some_and(|n| n < header as u64) {
                        return Err(self.fail(DecodeError::Malformed, Detail::Box));
                    }
                    let tag = &input[pos + 4..pos + 8];
                    let box_at = self.offset;
                    // This decoder's declared scope is ISO BMFF/M4A with an
                    // initial FileTypeBox, matching routing and recognition.
                    if box_at == 0 && tag != b"ftyp" {
                        return Err(self.fail(DecodeError::Unsupported, Detail::Box));
                    }
                    let end = n
                        .map(|n| self.offset.checked_add(n).ok_or(DecodeError::Malformed))
                        .transpose()?;
                    pos += header;
                    self.advance(header)?;
                    match tag {
                        b"moof" => {
                            return Err(self.fail(DecodeError::Unsupported, Detail::Fragmented));
                        }
                        b"moov" => {
                            if self.track.is_some() {
                                // Re-reading the same tail index after returning to media is
                                // not a second moov. Never reconfigure the packet decoder.
                                if self.first_media.is_some() && self.moov_at == Some(box_at) {
                                    self.state = State::Skip(
                                        end.ok_or(DecodeError::Unsupported)? - self.offset,
                                    );
                                    continue;
                                }
                                return Err(
                                    self.fail(DecodeError::Malformed, Detail::DuplicateMoov)
                                );
                            }
                            self.moov_at = Some(box_at);
                            let size = n.ok_or(DecodeError::Unsupported)? - header as u64;
                            if size > self.metadata.len() as u64 {
                                return Err(self.fail(
                                    DecodeError::CapacityExceeded,
                                    Detail::MetadataCapacity {
                                        required: size,
                                        available: self.metadata.len(),
                                    },
                                ));
                            }
                            self.state = State::Moov {
                                length: size as usize,
                                filled: 0,
                            };
                        }
                        b"mdat" => {
                            if self.track.is_none() {
                                // ISO BMFF size includes its header. A zero-sized mdat
                                // extends to EOF and cannot have a following moov.
                                let to = end.ok_or_else(|| {
                                    self.fail(DecodeError::Unsupported, Detail::TailMoov)
                                })?;
                                self.first_media.get_or_insert(box_at);
                                self.offset = to;
                                self.state = State::Header;
                                self.jump = Some(to);
                                return Ok(Progress {
                                    consumed: pos,
                                    status: Status::NeedInput,
                                });
                            }
                            self.media_end = end;
                            self.state = State::Media { end };
                        }
                        _ => self.state = State::Skip(end.map_or(u64::MAX, |e| e - self.offset)),
                    }
                }
                State::Skip(left) => {
                    let n = (input.len() - pos).min(usize::try_from(left).unwrap_or(usize::MAX));
                    pos += n;
                    self.advance(n)?;
                    if n as u64 == left {
                        self.state = State::Header;
                    } else if eof {
                        if left == u64::MAX
                            && self.track.is_some_and(|t| self.cursor.sample == t.packets)
                        {
                            self.state = State::End;
                        } else {
                            return Err(self.fail(DecodeError::Truncated, Detail::Truncated));
                        }
                    } else {
                        self.state = State::Skip(if left == u64::MAX {
                            u64::MAX
                        } else {
                            left - n as u64
                        });
                        return self.need(pos, false);
                    }
                }
                State::Moov { length, filled } => {
                    let n = (length - filled).min(input.len() - pos);
                    self.metadata[filled..filled + n].copy_from_slice(&input[pos..pos + n]);
                    pos += n;
                    self.advance(n)?;
                    if filled + n < length {
                        self.state = State::Moov {
                            length,
                            filled: filled + n,
                        };
                        return self.need(pos, eof);
                    }
                    self.metadata_len = length;
                    let t = Track::parse(&self.metadata[..length]).inspect_err(|_| {
                        self.detail = Some(Detail::Tables);
                    })?;
                    let f = self
                        .audio
                        .configure(&self.metadata[t.entry.at..t.entry.end])?;
                    if f.sample_rate() != t.timescale {
                        return Err(self.fail(DecodeError::Unsupported, Detail::Timing));
                    }
                    if t.max_packet as usize > self.input_capacity {
                        return Err(self.fail(
                            DecodeError::CapacityExceeded,
                            Detail::InputCapacity {
                                required: t.max_packet,
                                available: self.input_capacity,
                            },
                        ));
                    }
                    self.cursor = Cursor::new(t, self.metadata)?;
                    self.discard = t.trim_start;
                    self.limit = t.trim_end;
                    self.track = Some(t);
                    self.format = Some(f);
                    self.state = State::Header;
                    if let Some(to) = self.first_media {
                        self.offset = to;
                        self.jump = Some(to);
                        return Ok(Progress {
                            consumed: pos,
                            status: Status::NeedInput,
                        });
                    }
                }
                State::Media { end } => {
                    let t = self.track.ok_or(DecodeError::Malformed)?;
                    if self.cursor.sample == t.packets {
                        self.state = State::Skip(end.map_or(u64::MAX, |e| e - self.offset));
                        continue;
                    }
                    if end.is_some_and(|e| self.cursor.offset >= e) {
                        self.state = State::Skip(end.map_or(u64::MAX, |e| e - self.offset));
                        continue;
                    }
                    if self.cursor.offset < self.offset {
                        return Err(self.fail(DecodeError::Malformed, Detail::Tables));
                    }
                    if self.cursor.offset > self.offset {
                        let left = self.cursor.offset - self.offset;
                        let n =
                            (input.len() - pos).min(usize::try_from(left).unwrap_or(usize::MAX));
                        pos += n;
                        self.advance(n)?;
                        if (n as u64) < left {
                            return self.need(pos, eof);
                        }
                        continue;
                    }
                    let size = t.packet_size(self.metadata, self.cursor.sample)? as usize;
                    if end.is_some_and(|e| size as u64 > e - self.offset) {
                        return Err(self.fail(DecodeError::Malformed, Detail::Tables));
                    }
                    if input.len() - pos < size {
                        return self.need(pos, eof);
                    }
                    let frames = self.audio.decode_packet(&input[pos..pos + size])?;
                    let duration = t.times.value(self.metadata, self.cursor.time_row, 1)? as usize;
                    if !self.audio.valid_duration(
                        frames,
                        duration,
                        self.cursor.sample + 1 == t.packets,
                    ) {
                        return Err(self.fail(DecodeError::Malformed, Detail::Timing));
                    }
                    let trim_front = self.discard.min(frames as u64) as usize;
                    self.audio.release(trim_front);
                    self.discard -= trim_front as u64;
                    let valid_end =
                        (self.limit.saturating_sub(self.cursor.frame)).min(frames as u64) as usize;
                    // Keep only declared audible media; Packets must expose a frame-trim operation.
                    self.audio.truncate(valid_end.saturating_sub(trim_front));
                    pos += size;
                    self.advance(size)?;
                    self.cursor.advance(t, self.metadata)?;
                    let produced = self.audio.pcm().len()
                        / self.format.ok_or(DecodeError::Malformed)?.words_per_frame();
                    if produced != 0 {
                        return Ok(Progress {
                            consumed: pos,
                            status: Status::Frames(produced),
                        });
                    }
                }
            }
        }
    }
}
impl<A: Packets> Decoder for Mp4Decoder<A> {
    fn reset(&mut self) {
        self.audio.reset();
        self.metadata_len = 0;
        self.state = State::Header;
        self.offset = 0;
        self.track = None;
        self.cursor = Cursor::default();
        self.format = None;
        self.failure = None;
        self.detail = None;
        self.discard = 0;
        self.limit = 0;
        self.media_end = None;
        self.first_media = None;
        self.moov_at = None;
        self.jump = None;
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
        self.audio.release(n)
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
    fn take_jump(&mut self) -> Option<u64> {
        self.jump.take()
    }
    fn seek(&mut self, target: u64) -> Result<u64, SeekError> {
        if !self.audio.seekable() {
            return Err(SeekError::Unsupported);
        }
        if self.failure.is_some() {
            return Err(SeekError::Unsupported);
        }
        let t = self.track.ok_or(SeekError::Unsupported)?;
        if target >= t.trim_end - t.trim_start {
            return Err(SeekError::PastEnd);
        }
        let frame = target + t.trim_start;
        let c = Cursor::at_frame(t, self.metadata, frame).map_err(|_| SeekError::Unsupported)?;
        // Initial version locates within the current mdat; otherwise use Core's exact fallback.
        let end = self.media_end.ok_or(SeekError::Unsupported)?;
        if c.offset >= end {
            return Err(SeekError::Unsupported);
        }
        self.audio.release(usize::MAX);
        self.jump = None;
        self.discard = frame - c.frame;
        self.cursor = c;
        self.offset = c.offset;
        self.state = State::Media { end: Some(end) };
        Ok(c.offset)
    }
}
impl<A: Packets> Resources for Mp4Decoder<A> {
    fn demand(&self) -> Option<DecoderDemand> {
        let t = self.track?;
        let mut demand = self.audio.demand()?;
        demand.max_unit_bytes = t.max_packet;
        demand.window = u32::try_from(self.input_capacity).unwrap_or(u32::MAX);
        demand.input_unit = &PACKET;
        Some(demand)
    }
    fn capacity_rejection(&self) -> Option<CapabilityError> {
        match self.detail {
            Some(Detail::MetadataCapacity {
                required,
                available,
            }) => Some(CapabilityError::InputUnit {
                bytes: u32::try_from(required).unwrap_or(u32::MAX),
                window: u32::try_from(available).unwrap_or(u32::MAX),
                unit: &MOOV,
            }),
            Some(Detail::InputCapacity {
                required,
                available,
            }) => Some(CapabilityError::InputUnit {
                bytes: required,
                window: u32::try_from(available).unwrap_or(u32::MAX),
                unit: &PACKET,
            }),
            _ => self.audio.capacity_rejection(),
        }
    }
}

/// Relocate a regular, non-fragmented moov ahead of media, updating absolute
/// stco/co64 offsets. Used by host adapters, never called while decoding PCM.
/// `moov` includes its original box header; no audio bytes are changed.
pub fn relocate_moov(moov: &mut [u8], insert: u64, original: u64) -> Result<(), DecodeError> {
    if insert > original {
        return Err(DecodeError::Unsupported);
    }
    let length = moov.len() as u64;
    let old_end = original.checked_add(length).ok_or(DecodeError::Malformed)?;
    const PATH: [&[u8; 4]; 5] = [b"moov", b"trak", b"mdia", b"minf", b"stbl"];
    fn walk(
        b: &mut [u8],
        p: Span,
        depth: usize,
        insert: u64,
        original: u64,
        old_end: u64,
        length: u64,
    ) -> Result<(), DecodeError> {
        let mut at = p.at;
        while at < p.end {
            if p.end - at < 8 {
                return Err(DecodeError::Malformed);
            }
            let size = u32be(b, at)?;
            let (n, h) = if size == 1 {
                (u64be(b, at + 8)?, 16)
            } else if size == 0 {
                ((p.end - at) as u64, 8)
            } else {
                (u64::from(size), 8)
            };
            if n < h as u64 || n > (p.end - at) as u64 {
                return Err(DecodeError::Malformed);
            }
            let end = at + n as usize;
            if depth < PATH.len() {
                if b.get(at + 4..at + 8) == Some(PATH[depth].as_slice()) {
                    walk(
                        b,
                        Span { at: at + h, end },
                        depth + 1,
                        insert,
                        original,
                        old_end,
                        length,
                    )?;
                }
            } else if matches!(b.get(at + 4..at + 8), Some(b"stco" | b"co64")) {
                let wide = b.get(at + 4..at + 8) == Some(b"co64");
                let table = Table::full(b, Span { at: at + h, end }, if wide { 8 } else { 4 })?;
                for i in 0..table.count {
                    let off = table.at + i as usize * table.stride;
                    let old = if wide {
                        u64be(b, off)?
                    } else {
                        u64::from(u32be(b, off)?)
                    };
                    if old >= original && old < old_end {
                        return Err(DecodeError::Malformed);
                    }
                    let new = if old >= insert && old < original {
                        old.checked_add(length).ok_or(DecodeError::Malformed)?
                    } else {
                        old
                    };
                    if wide {
                        b[off..off + 8].copy_from_slice(&new.to_be_bytes());
                    } else {
                        b[off..off + 4].copy_from_slice(
                            &u32::try_from(new)
                                .map_err(|_| DecodeError::Unsupported)?
                                .to_be_bytes(),
                        );
                    }
                }
            }
            at = end;
        }
        Ok(())
    }
    walk(
        moov,
        Span {
            at: 0,
            end: moov.len(),
        },
        0,
        insert,
        original,
        old_end,
        length,
    )
}

// Reuse top-level box semantics to locate the indexed first packet. This does
// not inspect its audio bits (payload corruption belongs to packet decoding).
fn identify_media(
    head: &[u8],
    eof: bool,
    format: SourceFormat,
    data_start: u64,
    packet: u32,
    moov_at: u64,
) -> Identify<Detail> {
    let reject = |error, detail| Identify::Rejected {
        error,
        detail: Some(detail),
    };
    let more = |total| {
        if eof {
            reject(DecodeError::Truncated, Detail::Truncated)
        } else {
            Identify::NeedMore {
                total,
                container: true,
            }
        }
    };
    let mut at = 0usize;
    loop {
        let Some(h) = head.get(at..).filter(|h| h.len() >= 8) else {
            return more(at as u64 + 8);
        };
        let short = u32::from_be_bytes([h[0], h[1], h[2], h[3]]);
        let header = if short == 1 { 16 } else { 8 };
        if h.len() < header {
            return more(at as u64 + header as u64);
        }
        let n = if short == 1 {
            match u64be(h, 8) {
                Ok(n) => Some(n),
                Err(e) => return reject(e, Detail::Box),
            }
        } else if short == 0 {
            None
        } else {
            Some(u64::from(short))
        };
        if n.is_some_and(|n| n < header as u64) {
            return reject(DecodeError::Malformed, Detail::Box);
        }
        let end = match n.map(|n| (at as u64).checked_add(n)) {
            Some(Some(e)) => Some(e),
            None => None,
            _ => {
                return Identify::Rejected {
                    error: DecodeError::Malformed,
                    detail: None,
                };
            }
        };
        match &h[4..8] {
            b"moof" => return reject(DecodeError::Unsupported, Detail::Fragmented),
            b"moov" if at as u64 != moov_at => {
                return reject(DecodeError::Malformed, Detail::DuplicateMoov);
            }
            b"mdat" => {
                let begin = at as u64 + header as u64;
                if data_start < begin {
                    return reject(DecodeError::Malformed, Detail::Tables);
                }
                if end.is_none_or(|end| data_start < end) {
                    if data_start > head.len() as u64 {
                        return more(data_start);
                    }
                    if data_start
                        .checked_add(u64::from(packet))
                        .is_none_or(|p| end.is_some_and(|e| p > e))
                    {
                        return reject(DecodeError::Malformed, Detail::Tables);
                    }
                    return Identify::Supported { format, data_start };
                }
            }
            _ => {}
        }
        let Some(next) = end.and_then(|e| usize::try_from(e).ok()) else {
            return more(head.len() as u64 + 1);
        };
        at = next;
    }
}
