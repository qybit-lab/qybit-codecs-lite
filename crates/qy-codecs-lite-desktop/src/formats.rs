//! E2 application assembly; no device or file I/O in portable decoders.
use crate::{AutoDecoder, DesktopDecoder, LiteDecoder};
use qy_codec_auto::profile::DESKTOP;
use qy_codec_flac::Capacity;
use qy_codecs_lite::{AlacPackets, LiteMp4Decoder, Mp4Packets};
use qy_player::HostResources;
use qy_player::assembly::{BUILTIN_EXTENSIONS, HeaderError, read_header};
use qy_player::{Diagnostics, Formats, Probe, TrackInfo};
use std::path::Path;
fn leak<T: Default + Clone>(n: usize) -> &'static mut [T] {
    Box::leak(vec![T::default(); n].into_boxed_slice())
}
#[cfg(feature = "aac")]
fn aac() -> Result<qy_codecs_lite::AacPackets, String> {
    qy_codecs_lite::AacPackets::new(qy_codec_aac::Buffers {
        pcm: leak(2048),
        quant: leak(2048),
        spectrum: leak(2048),
        overlap: leak(2048),
        time: leak(2048),
        short: leak(256),
        fft: leak(4096),
        books: leak(1024),
        scales: leak(1024),
        filters: leak(16),
        mask: leak(512),
    })
    .map_err(|e| format!("AAC workspace: {e:?}"))
}
pub fn desktop_decoder() -> Result<DesktopDecoder, String> {
    let cap = Capacity::DESKTOP_MULTICHANNEL;
    let base = AutoDecoder::new(
        leak(qy_core::PCM_WORK_SAMPLES),
        cap,
        leak(cap.workspace_len()),
        leak(cap.pcm_len()),
    )
    .map_err(|e| format!("builtin workspace: {e:?}"))?;
    let alac =
        AlacPackets::new(leak(8192), leak(8192)).map_err(|e| format!("ALAC workspace: {e:?}"))?;
    let packets = Mp4Packets::new().with_alac(alac);
    #[cfg(feature = "aac")]
    let packets = packets.with_aac(aac()?);
    let m4a = LiteMp4Decoder::new(packets, leak(65536), 65536)
        .map_err(|e| format!("M4A workspace: {e:?}"))?;
    let decoder = DesktopDecoder(LiteDecoder::from_base(base).with_mp4(m4a));
    #[cfg(feature = "aac")]
    let decoder = DesktopDecoder(
        decoder.0.with_adts(
            qy_codecs_lite::AdtsDecoder::new(aac()?, 8192)
                .map_err(|e| format!("ADTS workspace: {e:?}"))?,
        ),
    );
    #[cfg(feature = "mp3")]
    let decoder = DesktopDecoder(
        decoder.0.with_mp3(
            qy_codecs_lite::Mp3Decoder::new(
                qy_codecs_lite::Mp3Frames::new(qy_codecs_lite::Mp3Buffers {
                    pcm: leak(2304),
                    quant: leak(1152),
                    spectrum: leak(1152),
                    overlap: leak(1152),
                    hybrid: leak(1152),
                    work: leak(576),
                    polyphase: leak(2048),
                    reservoir: leak(2048),
                    scalefactors: leak(128),
                    intensity_limits: leak(64),
                })
                .map_err(|e| format!("MP3 workspace: {e:?}"))?,
                2048,
            )
            .map_err(|e| format!("MP3 input: {e:?}"))?,
        ),
    );
    Ok(decoder)
}

/// Official extensions plus the supported Lite containers (not every MP4 codec).
pub const LITE_EXTENSIONS: &[&str] = &[
    BUILTIN_EXTENSIONS[0],
    BUILTIN_EXTENSIONS[1],
    BUILTIN_EXTENSIONS[2],
    BUILTIN_EXTENSIONS[3],
    BUILTIN_EXTENSIONS[4],
    BUILTIN_EXTENSIONS[5],
    BUILTIN_EXTENSIONS[6],
    BUILTIN_EXTENSIONS[7],
    "m4a",
    "mp4",
    #[cfg(feature = "aac")]
    "aac",
    #[cfg(feature = "mp3")]
    "mp3",
];
#[derive(Debug, Clone, Copy, Default)]
pub struct LiteFormats;
impl Formats for LiteFormats {
    type Decoder = DesktopDecoder;
    fn resources(&self) -> Result<HostResources<DesktopDecoder>, String> {
        let (d, window) = self.decoder()?;
        HostResources::with_decoder(d, window, DESKTOP).map_err(|e| format!("播放资源：{e:?}"))
    }
    fn decoder(&self) -> Result<(DesktopDecoder, usize), String> {
        let d = desktop_decoder()?;
        let window = d.required_window();
        Ok((d, window))
    }
    fn prober(&self) -> Result<Box<dyn Probe>, String> {
        let (decoder, limit) = self.decoder()?;
        Ok(Box::new(LiteProbe {
            decoder,
            limit,
            window: Vec::new(),
        }))
    }
    fn extensions(&self) -> &[&'static str] {
        LITE_EXTENSIONS
    }
    fn names(&self) -> &str {
        match (cfg!(feature = "aac"), cfg!(feature = "mp3")) {
            (true, true) => "WAV / FLAC / AIFF / ALAC / AAC-LC / MP3",
            (true, false) => "WAV / FLAC / AIFF / ALAC / AAC-LC",
            (false, true) => "WAV / FLAC / AIFF / ALAC / MP3",
            (false, false) => "WAV / FLAC / AIFF / ALAC",
        }
    }
}
struct LiteProbe {
    decoder: DesktopDecoder,
    limit: usize,
    window: Vec<u8>,
}
impl Probe for LiteProbe {
    fn probe(&mut self, path: &Path) -> Result<TrackInfo, String> {
        let format = match read_header(&mut self.decoder, &mut self.window, self.limit, path) {
            Ok(f) => f,
            Err(HeaderError::Io(s)) => return Err(s),
            Err(HeaderError::Decode(e)) => {
                let mut details = Vec::new();
                self.decoder.failure_details(&mut details);
                return Err(format!("{e:?}：{}", details.join("；")));
            }
        };
        let (label, frames) = match self.decoder.0.active() {
            Some(crate::Active::Builtin) => {
                let base = self.decoder.0.base();
                let label = match base.codec() {
                    qy_codec_auto::Codec::Wav => "WAV",
                    qy_codec_auto::Codec::Flac => "FLAC",
                    qy_codec_auto::Codec::Aiff => "AIFF",
                    _ => return Err("无法识别的基础格式".into()),
                };
                (label, base.declared_frames())
            }
            Some(crate::Active::Mp4) => {
                let d = self.decoder.0.mp4().ok_or("M4A 尚未就绪")?;
                (
                    if format.is_lossy() { "AAC-LC" } else { "ALAC" },
                    d.declared_frames(),
                )
            }
            #[cfg(feature = "aac")]
            Some(crate::Active::Adts) => ("AAC-LC", None),
            #[cfg(feature = "mp3")]
            Some(crate::Active::Mp3) => ("MP3", None),
            _ => return Err("文件中没有启用的音频格式".into()),
        };
        Ok(TrackInfo {
            label,
            format,
            frames,
        })
    }
}
