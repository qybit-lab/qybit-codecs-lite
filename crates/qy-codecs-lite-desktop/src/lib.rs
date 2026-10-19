//! X1 desktop adapter; allocation and report strings stay outside portable codecs.
#![forbid(unsafe_code)]
mod faststart;
mod formats;
pub use faststart::{FastStartReader, FastStartSource};
pub use formats::{LITE_EXTENSIONS, LiteFormats, desktop_decoder};
pub use qy_codecs_lite::{Active, AutoDecoder, LiteDecoder};
use qy_core::engine::{CapabilityError, DecoderDemand, Repair, Resources};
use qy_core::{DecodeError, Decoder, Progress, SeekError, SourceFormat};
use qy_player::Diagnostics;

/// Local newtype keeps std and qy-player outside the portable Lite crates.
pub struct DesktopDecoder(pub LiteDecoder);
impl DesktopDecoder {
    pub fn required_window(&self) -> usize {
        self.0.required_window()
    }
}
impl Decoder for DesktopDecoder {
    fn reset(&mut self) {
        self.0.reset();
    }
    fn format(&self) -> Option<SourceFormat> {
        self.0.format()
    }
    fn decode(&mut self, input: &[u8], eof: bool) -> Result<Progress, DecodeError> {
        self.0.decode(input, eof)
    }
    fn pcm(&self) -> &[i32] {
        self.0.pcm()
    }
    fn release(&mut self, frames: usize) {
        self.0.release(frames);
    }
    fn seek(&mut self, frame: u64) -> Result<u64, SeekError> {
        self.0.seek(frame)
    }
    fn seek_request(&mut self) -> Option<u64> {
        self.0.seek_request()
    }
    fn take_jump(&mut self) -> Option<u64> {
        self.0.take_jump()
    }
    fn take_preroll(&mut self) -> u64 {
        self.0.take_preroll()
    }
}
impl Resources for DesktopDecoder {
    fn capacity_rejection(&self) -> Option<CapabilityError> {
        self.0.capacity_rejection()
    }
    fn demand(&self) -> Option<DecoderDemand> {
        self.0.demand()
    }
    fn repair_count(&self) -> usize {
        self.0.repair_count()
    }
    fn repair(&self, index: usize) -> Option<Repair> {
        self.0.repair(index)
    }
}
impl Diagnostics for DesktopDecoder {
    fn failure_details(&self, out: &mut Vec<String>) {
        if let Some(detail) = self.0.routing_detail() {
            out.push(format!("Lite tag routing: {detail:?}"));
        }
        if let Some(mp4) = self.0.mp4() {
            if let Some(detail) = mp4.last_detail() {
                out.push(format!("M4A: {detail:?}"));
            }
            if let Some(alac) = mp4.audio().alac()
                && let Some(detail) = alac.last_detail()
            {
                out.push(format!("ALAC: {detail:?}"));
            }
            #[cfg(feature = "aac")]
            if let Some(aac) = mp4.audio().aac()
                && let Some(detail) = aac.last_detail()
            {
                out.push(format!("AAC-LC (lossy): {detail:?}"));
            }
        }
        #[cfg(feature = "aac")]
        if let Some(adts) = self.0.adts() {
            if let Some(detail) = adts.last_detail() {
                out.push(format!("AAC-LC ADTS (lossy): {detail:?}"));
            }
            if let Some(detail) = adts.audio().last_detail() {
                out.push(format!("AAC-LC packet: {detail:?}"));
            }
        }
        if let Some(base) = self.0.builtin() {
            base.failure_details(out);
        }
        #[cfg(feature = "mp3")]
        if let Some(mp3) = self.0.mp3()
            && let Some(detail) = mp3.last_detail()
        {
            out.push(format!("MP3 (lossy): {detail:?}"));
        }
    }
    fn source_notes(&self, out: &mut Vec<String>) {
        if let Some(base) = self.0.builtin() {
            base.source_notes(out);
        }
    }
    fn skipped_tag_bytes(&self) -> u64 {
        self.0.skipped_tag_bytes()
    }
}
