use crate::{bits::Bits, header::Header};
use qy_core::DecodeError;
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Granule {
    pub length: usize,
    pub big: usize,
    pub gain: u8,
    pub compress: u16,
    pub block: u8,
    pub mixed: bool,
    pub tables: [u8; 3],
    pub subgain: [u8; 3],
    pub regions: [usize; 2],
    pub pre: bool,
    pub scale: u8,
    pub quad: u8,
}
pub(crate) struct Side {
    pub back: usize,
    pub scfsi: [u8; 2],
    pub granules: [Granule; 4],
}
impl Side {
    pub fn parse(frame: &[u8], h: Header) -> Result<Self, DecodeError> {
        let start = 4 + usize::from(h.crc) * 2;
        let data = frame
            .get(start..start + h.side_bytes)
            .ok_or(DecodeError::Truncated)?;
        h.check_crc(frame)?;
        let mut bits = Bits::new(data);
        let back = bits.read(if h.version == 3 { 9 } else { 8 })? as usize;
        bits.skip(match (h.version == 3, h.channels) {
            (true, 1) => 5,
            (true, _) => 3,
            (false, 1) => 1,
            _ => 2,
        })?;
        let mut scfsi = [0; 2];
        if h.version == 3 {
            for flags in &mut scfsi[..h.channels] {
                *flags = bits.read(4)? as u8;
            }
        }
        let mut granules = [Granule::default(); 4];
        for g in &mut granules[..h.frames() / 576 * h.channels] {
            g.length = bits.read(12)? as usize;
            g.big = bits.read(9)? as usize;
            g.gain = bits.read(8)? as u8;
            g.compress = bits.read(if h.version == 3 { 4 } else { 9 })? as u16;
            if g.big > 288 {
                return Err(DecodeError::Malformed);
            }
            if bits.read(1)? != 0 {
                g.block = bits.read(2)? as u8;
                if g.block == 0 {
                    return Err(DecodeError::Malformed);
                }
                g.mixed = bits.read(1)? != 0;
                for table in &mut g.tables[..2] {
                    *table = bits.read(5)? as u8;
                }
                for gain in &mut g.subgain {
                    *gain = bits.read(3)? as u8;
                }
                g.regions = if g.block == 2 && !g.mixed {
                    [8, 12]
                } else {
                    [7, 13]
                };
            } else {
                for table in &mut g.tables {
                    *table = bits.read(5)? as u8;
                }
                g.regions = [bits.read(4)? as usize, bits.read(3)? as usize];
                if g.regions[0] + g.regions[1] > 20 {
                    return Err(DecodeError::Malformed);
                }
            }
            if g.tables.iter().any(|t| matches!(t, 4 | 14)) {
                return Err(DecodeError::Malformed);
            }
            if h.version == 3 {
                g.pre = bits.read(1)? != 0;
            }
            g.scale = bits.read(1)? as u8;
            g.quad = bits.read(1)? as u8;
        }
        if bits.remaining() != 0 {
            return Err(DecodeError::Malformed);
        }
        Ok(Self {
            back,
            scfsi,
            granules,
        })
    }
}
