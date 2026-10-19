//! Seekable-source adapter: tail moov becomes a virtual front moov. Metadata and
//! offsets change, never audio packets. Workspace is provided once and recycled.
use qy_player::TrackSource;
use std::io::{self, Read, Seek, SeekFrom};
use std::sync::{Arc, Mutex, PoisonError};
type Pool = Arc<Mutex<Option<&'static mut [u8]>>>;
fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}
fn exact_seek<R: Seek>(r: &mut R, at: u64) -> io::Result<()> {
    if r.seek(SeekFrom::Start(at))? != at {
        return Err(invalid("source seek returned a different offset"));
    }
    Ok(())
}
/// Optional desktop source adapter. Builtin sources pass through byte for byte;
/// M4A needs seekable storage when its index is at the end of the file.
pub struct FastStartSource<S> {
    source: S,
    pool: Pool,
}
impl<S> FastStartSource<S> {
    pub fn new(source: S, moov: &'static mut [u8]) -> Self {
        Self {
            source,
            pool: Arc::new(Mutex::new(Some(moov))),
        }
    }
    pub fn source(&self) -> &S {
        &self.source
    }
}
impl<S: TrackSource> TrackSource for FastStartSource<S> {
    type Reader = FastStartReader<S::Reader>;
    fn count(&self) -> u32 {
        self.source.count()
    }
    fn name(&self, track: u32) -> String {
        self.source.name(track)
    }
    fn open(&mut self, track: u32) -> io::Result<Self::Reader> {
        let raw = self.source.open(track)?;
        let buffer = self
            .pool
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::WouldBlock,
                    "previous source reader still owns the moov workspace",
                )
            })?;
        let mut reader = FastStartReader {
            raw,
            pool: Arc::clone(&self.pool),
            buffer: Some(buffer),
            head: [0; 12],
            head_len: 0,
            position: 0,
            raw_position: 0,
            layout: None,
        };
        reader.prepare()?;
        Ok(reader)
    }
}
#[derive(Clone, Copy)]
struct Layout {
    insert: u64,
    old_start: u64,
    moov_len: u64,
    file_len: u64,
}
/// Reader returned by FastStartSource; the header workspace returns to its pool
/// on drop, so changing tracks does not allocate another metadata buffer.
pub struct FastStartReader<R> {
    raw: R,
    pool: Pool,
    buffer: Option<&'static mut [u8]>,
    head: [u8; 12],
    head_len: usize,
    position: u64,
    raw_position: u64,
    layout: Option<Layout>,
}
impl<R: Read + Seek> FastStartReader<R> {
    fn prepare(&mut self) -> io::Result<()> {
        while self.head_len < self.head.len() {
            let n = self.raw.read(&mut self.head[self.head_len..])?;
            if n == 0 {
                break;
            }
            self.head_len += n;
        }
        self.raw_position = self.head_len as u64;
        if self.head_len < 8 || &self.head[4..8] != b"ftyp" {
            return Ok(());
        }
        let file_len = self.raw.seek(SeekFrom::End(0))?;
        let mut at = 0;
        let mut insert = 0;
        let mut media = None;
        let mut movie = None;
        while at < file_len {
            exact_seek(&mut self.raw, at)?;
            let mut h = [0u8; 16];
            self.raw.read_exact(&mut h[..8])?;
            let n = u32::from_be_bytes([h[0], h[1], h[2], h[3]]);
            let header = if n == 1 {
                self.raw.read_exact(&mut h[8..])?;
                16
            } else {
                8
            };
            let size = if n == 1 {
                u64::from_be_bytes([h[8], h[9], h[10], h[11], h[12], h[13], h[14], h[15]])
            } else if n == 0 {
                file_len - at
            } else {
                u64::from(n)
            };
            if size < header || size > file_len - at {
                return Err(invalid("invalid M4A box extent"));
            }
            match &h[4..8] {
                b"ftyp" if at == 0 => insert = size,
                b"moov" => {
                    if movie.is_some() {
                        return Err(invalid("duplicate moov"));
                    }
                    movie = Some((at, size));
                }
                b"mdat" => {
                    media.get_or_insert(at);
                }
                b"moof" => return Err(invalid("fragmented M4A is unsupported")),
                _ => {}
            }
            at = at
                .checked_add(size)
                .ok_or_else(|| invalid("M4A extent overflow"))?;
        }
        let (old_start, moov_len) = movie.ok_or_else(|| invalid("missing moov"))?;
        if media.is_some_and(|m| old_start > m) {
            let buffer = self
                .buffer
                .as_deref_mut()
                .ok_or_else(|| invalid("missing moov workspace"))?;
            if moov_len > buffer.len() as u64 {
                return Err(io::Error::new(
                    io::ErrorKind::OutOfMemory,
                    format!(
                        "M4A moov needs {moov_len} bytes; workspace has {}",
                        buffer.len()
                    ),
                ));
            }
            exact_seek(&mut self.raw, old_start)?;
            let b = &mut buffer[..moov_len as usize];
            self.raw.read_exact(b)?;
            qy_codec_mp4::relocate_moov(b, insert, old_start).map_err(|e| {
                io::Error::new(io::ErrorKind::InvalidData, format!("M4A relocation: {e:?}"))
            })?;
            self.layout = Some(Layout {
                insert,
                old_start,
                moov_len,
                file_len,
            });
        }
        exact_seek(&mut self.raw, 0)?;
        self.raw_position = 0;
        self.head_len = 0;
        Ok(())
    }
}
impl<R: Read + Seek> Read for FastStartReader<R> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if out.is_empty() {
            return Ok(0);
        }
        if let Some(l) = self.layout {
            if self.position >= l.file_len {
                return Ok(0);
            }
            let (physical, end) = if self.position < l.insert {
                (self.position, l.insert)
            } else if self.position < l.insert + l.moov_len {
                let at = (self.position - l.insert) as usize;
                let n = out.len().min(l.moov_len as usize - at);
                let b = self
                    .buffer
                    .as_deref()
                    .ok_or_else(|| invalid("missing moov workspace"))?;
                out[..n].copy_from_slice(&b[at..at + n]);
                self.position += n as u64;
                return Ok(n);
            } else if self.position < l.old_start + l.moov_len {
                (self.position - l.moov_len, l.old_start + l.moov_len)
            } else {
                (self.position, l.file_len)
            };
            let n = out
                .len()
                .min(usize::try_from(end - self.position).unwrap_or(usize::MAX));
            if self.raw_position != physical {
                exact_seek(&mut self.raw, physical)?;
                self.raw_position = physical;
            }
            let read = self.raw.read(&mut out[..n])?;
            self.position += read as u64;
            self.raw_position += read as u64;
            Ok(read)
        } else {
            if self.position < (self.head_len as u64) {
                let at = self.position as usize;
                let n = out.len().min(self.head_len - at);
                out[..n].copy_from_slice(&self.head[at..at + n]);
                self.position += n as u64;
                return Ok(n);
            }
            let n = self.raw.read(out)?;
            self.position += n as u64;
            self.raw_position += n as u64;
            Ok(n)
        }
    }
}
impl<R: Read + Seek> Seek for FastStartReader<R> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        if let Some(l) = self.layout {
            let p = match to {
                SeekFrom::Start(p) => i128::from(p),
                SeekFrom::Current(p) => i128::from(self.position) + i128::from(p),
                SeekFrom::End(p) => i128::from(l.file_len) + i128::from(p),
            };
            let p = u64::try_from(p).map_err(|_| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "negative or overflowing virtual position",
                )
            })?;
            let physical = if p < l.insert {
                p
            } else if p < l.insert + l.moov_len {
                l.insert
            } else if p < l.old_start + l.moov_len {
                p - l.moov_len
            } else {
                p
            };
            exact_seek(&mut self.raw, physical)?;
            self.raw_position = physical;
            self.position = p;
            Ok(p)
        } else {
            // Current is virtual while the sniffed prefix is still replaying.
            let to = if let SeekFrom::Current(n) = to {
                let p = i128::from(self.position) + i128::from(n);
                SeekFrom::Start(u64::try_from(p).map_err(|_| {
                    io::Error::new(io::ErrorKind::InvalidInput, "negative position")
                })?)
            } else {
                to
            };
            let p = self.raw.seek(to)?;
            self.head_len = 0;
            self.position = p;
            self.raw_position = p;
            Ok(p)
        }
    }
}
impl<R> Drop for FastStartReader<R> {
    fn drop(&mut self) {
        if let Some(b) = self.buffer.take() {
            *self.pool.lock().unwrap_or_else(PoisonError::into_inner) = Some(b);
        }
    }
}
