//! MSB-first reader with an exact bit boundary for part2_3_length.
use qy_core::DecodeError;
#[derive(Clone)]
pub struct Bits<'a> {
    bytes: &'a [u8],
    at: usize,
    end: usize,
}
impl<'a> Bits<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Self {
            bytes,
            at: 0,
            end: bytes.len().saturating_mul(8),
        }
    }
    pub fn range(bytes: &'a [u8], start: usize, end: usize) -> Result<Self, DecodeError> {
        if start > end || end > bytes.len().saturating_mul(8) {
            return Err(DecodeError::Truncated);
        }
        Ok(Self {
            bytes,
            at: start,
            end,
        })
    }
    pub fn position(&self) -> usize {
        self.at
    }
    pub fn remaining(&self) -> usize {
        self.end - self.at
    }
    pub fn read(&mut self, n: u32) -> Result<u32, DecodeError> {
        if n > 32 {
            return Err(DecodeError::Malformed);
        }
        if n as usize > self.remaining() {
            return Err(DecodeError::Truncated);
        }
        let mut value = 0;
        for _ in 0..n {
            value = (value << 1) | u32::from((self.bytes[self.at / 8] >> (7 - self.at % 8)) & 1);
            self.at += 1;
        }
        Ok(value)
    }
    pub fn skip(&mut self, n: usize) -> Result<(), DecodeError> {
        if n > self.remaining() {
            return Err(DecodeError::Truncated);
        }
        self.at += n;
        Ok(())
    }
}
