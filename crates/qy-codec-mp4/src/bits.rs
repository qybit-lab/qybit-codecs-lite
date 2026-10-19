//! Checked MSB-first reader shared by audio packet implementations.
use qy_core::DecodeError;
#[derive(Clone)]
pub struct Bits<'a> {
    data: &'a [u8],
    at: usize,
}
impl<'a> Bits<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self { data, at: 0 }
    }
    pub fn position(&self) -> usize {
        self.at
    }
    pub fn read(&mut self, n: u32) -> Result<u64, DecodeError> {
        if n > 64 {
            return Err(DecodeError::Malformed);
        }
        let end = self
            .at
            .checked_add(n as usize)
            .ok_or(DecodeError::Malformed)?;
        if end.div_ceil(8) > self.data.len() {
            return Err(DecodeError::Truncated);
        }
        let mut v = 0u64;
        while self.at < end {
            let take = (8 - self.at % 8).min(end - self.at);
            let byte = *self.data.get(self.at / 8).ok_or(DecodeError::Truncated)?;
            v = (v << take)
                | u64::from((byte >> (8 - self.at % 8 - take)) & ((1u16 << take) - 1) as u8);
            self.at += take;
        }
        Ok(v)
    }
    pub fn skip(&mut self, n: usize) -> Result<(), DecodeError> {
        let end = self.at.checked_add(n).ok_or(DecodeError::Malformed)?;
        if end.div_ceil(8) > self.data.len() {
            return Err(DecodeError::Truncated);
        }
        self.at = end;
        Ok(())
    }
    pub fn rewind_one(&mut self) -> Result<(), DecodeError> {
        self.at = self.at.checked_sub(1).ok_or(DecodeError::Malformed)?;
        Ok(())
    }
    pub fn align(&mut self) -> Result<(), DecodeError> {
        self.skip((8 - self.at % 8) % 8)
    }
    pub fn signed(&mut self, n: u32) -> Result<i64, DecodeError> {
        if n == 0 || n > 63 {
            return Err(DecodeError::Malformed);
        }
        Ok(sign(self.read(n)? as i64, n))
    }
}
pub fn sign(v: i64, bits: u32) -> i64 {
    (v << (64 - bits)) >> (64 - bits)
}
