#![allow(clippy::unwrap_used, clippy::expect_used)]
use qy_codecs_lite_desktop::LiteFormats;
use qy_player::Formats;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Self {
        let path = std::env::temp_dir().join(format!("qy-lite-l7-{}-{tag}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
fn fixture(codec: &str, name: &str) -> Vec<u8> {
    std::fs::read(format!(
        "{}/../../crates/qy-codec-{codec}/tests/fixtures/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}
fn cli(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_qybit-lite"))
        .args(args)
        .output()
        .unwrap()
}
fn data(bytes: &[u8]) -> &[u8] {
    let mut at = 12;
    while at + 8 <= bytes.len() {
        let n = u32::from_le_bytes(bytes[at + 4..at + 8].try_into().unwrap()) as usize;
        if &bytes[at..at + 4] == b"data" {
            return &bytes[at + 8..at + 8 + n];
        }
        at += 8 + n + (n & 1);
    }
    panic!("WAV has no data");
}
#[test]
fn cli_and_probe_read_original_front_and_tail_m4a() {
    let dir = Temp::new("cli-probe");
    let mut prober = LiteFormats.prober().unwrap();
    for (codec, stem, bits) in [
        ("alac", "alac16_2ch_44100", 16),
        ("aac", "aac_2ch_48000", 24),
    ] {
        let mut sources = Vec::new();
        let mut outputs = Vec::new();
        let mut infos = Vec::new();
        for suffix in ["", "_tail", "_tagged"] {
            let input = dir.0.join(format!("{stem}{suffix}.m4a"));
            let output = dir.0.join(format!("{stem}{suffix}.wav"));
            let bytes = if suffix == "_tagged" {
                [
                    b"ID3\x04\0\0\0\0\0\0".as_slice(),
                    fixture(codec, &format!("{stem}_tail.m4a")).as_slice(),
                ]
                .concat()
            } else {
                fixture(codec, &format!("{stem}{suffix}.m4a"))
            };
            std::fs::write(&input, &bytes).unwrap();
            sources.push(bytes);
            let result = cli(&["decode", input.to_str().unwrap(), output.to_str().unwrap()]);
            assert!(
                result.status.success(),
                "{}",
                String::from_utf8_lossy(&result.stderr)
            );
            let report = String::from_utf8_lossy(&result.stdout);
            if codec == "aac" {
                assert!(report.contains("有损"), "{report}");
            }
            outputs.push(data(&std::fs::read(output).unwrap()).to_vec());
            infos.push(prober.probe(&input).unwrap());
        }
        assert_eq!(outputs[0], outputs[1]);
        assert_eq!(outputs[0], outputs[2]);
        assert_eq!(infos[0], infos[1]);
        assert_eq!(infos[0], infos[2]);
        assert_eq!(infos[0].format.is_lossy(), codec == "aac");
        let reference: Vec<i32> = fixture(codec, &format!("{stem}.s32le"))
            .chunks_exact(4)
            .map(|b| i32::from_le_bytes(b.try_into().unwrap()))
            .collect();
        let actual: Vec<i32> = outputs[0]
            .chunks_exact(bits / 8)
            .map(|b| {
                if bits == 16 {
                    i32::from(i16::from_le_bytes(b.try_into().unwrap()))
                } else {
                    i32::from_le_bytes([b[0], b[1], b[2], if b[2] & 128 != 0 { 255 } else { 0 }])
                }
            })
            .collect();
        assert_eq!(actual.len(), reference.len());
        let inputs: Vec<_> = sources.iter().map(Vec::as_slice).collect();
        for bytes in &sources {
            let support = qy_testkit::check_seek(
                || LiteFormats.decoder().unwrap().0,
                bytes,
                &[0, 1, 1024, 4096, (actual.len() / 2) as u64],
            );
            assert_eq!(
                support,
                Ok(if codec == "alac" {
                    qy_testkit::SeekSupport::Supported
                } else {
                    qy_testkit::SeekSupport::Unsupported
                })
            );
        }

        let checked = qy_testkit::check(|| LiteFormats.decoder().unwrap().0, &inputs).unwrap();
        for decoded in checked {
            assert_eq!(decoded.ending, qy_testkit::Ending::End);
            assert_eq!(decoded.words, actual);
        }

        if codec == "alac" {
            assert_eq!(actual, reference);
        } else {
            let errors: Vec<f64> = actual
                .iter()
                .zip(&reference)
                .map(|(&a, &b)| (f64::from(a) - f64::from(b)) / 8388608.0)
                .collect();
            assert!(errors.iter().all(|e| e.abs() <= 2f64.powi(-14)));
            assert!(
                (errors.iter().map(|e| e * e).sum::<f64>() / errors.len() as f64).sqrt()
                    < 2f64.powi(-15) / 12f64.sqrt()
            );
        }
        assert_eq!(infos[0].frames, Some((actual.len() / 2) as u64));
    }
}
#[test]
fn format_list_help_and_device_argument_include_lite() {
    for ext in ["wav", "bw64", "flac", "aifc", "m4a", "mp4", "aac", "mp3"] {
        assert!(LiteFormats.extensions().contains(&ext));
    }
    assert!(LiteFormats.is_audio_path(Path::new("MUSIC.M4A")));
    assert!(!LiteFormats.is_audio_path(Path::new("other.ape")));
    let help = cli(&["--help"]);
    assert!(help.status.success());
    assert!(String::from_utf8_lossy(&help.stdout).contains(LiteFormats.names()));
    let error = cli(&["--device", "music.mp3"]);
    assert!(!error.status.success());
    assert!(String::from_utf8_lossy(&error.stderr).contains("看起来是音频文件"));
}
#[test]
fn shared_gui_model_probes_and_plays_tail_m4a() {
    use qy_player::testing::{FakeBackend, FakeDevice};
    use qy_ui::{Probe, Ui};
    let dir = Temp::new("gui");
    let input = dir.0.join("music.m4a");
    std::fs::write(&input, fixture("alac", "alac16_2ch_44100_tail.m4a")).unwrap();
    let mut backend = FakeBackend::new(&[(16, 16)]);
    backend.device = FakeDevice::Clock;
    let outputs = backend.clone();
    let mut ui = Ui::with_formats(
        LiteFormats,
        move |_: Option<&str>| Ok(backend.clone()),
        Arc::new(|| {}),
    );
    ui.add_paths(vec![input]);
    let start = Instant::now();
    while ui.model.entries.len() != 1 || ui.model.entries.iter().any(|e| e.probe == Probe::Pending)
    {
        ui.wait(Duration::from_millis(5));
        assert!(start.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(
        matches!(&ui.model.entries[0].probe, Probe::Ready(i) if i.label == "ALAC" && i.frames == Some((fixture("alac", "alac16_2ch_44100.s32le").len()/8) as u64))
    );
    ui.play_from(0);
    let start = Instant::now();
    while ui.model.last.is_none() || ui.model.playing.is_some() {
        ui.wait(Duration::from_millis(5));
        assert!(start.elapsed() < Duration::from_secs(15));
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(ui.model.last.as_ref().unwrap().software_intact);
    let expected: Vec<u8> = fixture("alac", "alac16_2ch_44100.s32le")
        .chunks_exact(4)
        .flat_map(|b| (i32::from_le_bytes(b.try_into().unwrap()) as i16).to_le_bytes())
        .collect();
    let outs = outputs.outputs();
    assert_eq!(&outs[0].rendered[..expected.len()], expected.as_slice());
}
#[test]
fn cli_decodes_mp3_with_trailing_ape_tag_and_reports_it() {
    let temp = Temp::new("mp3-ape");
    let mp3 = fixture("mp3", "mp3_2ch_44100_gapless.mp3");
    let mut footer = b"APETAGEX".to_vec();
    footer.extend(2000u32.to_le_bytes());
    footer.extend(32u32.to_le_bytes());
    footer.extend([0; 16]);
    let mut outputs = vec![];
    for (name, bytes) in [
        ("plain", mp3.clone()),
        ("ape", [mp3.as_slice(), &footer].concat()),
    ] {
        let input = temp.0.join(format!("{name}.mp3"));
        let output = temp.0.join(format!("{name}.wav"));
        std::fs::write(&input, bytes).unwrap();
        let result = cli(&["decode", input.to_str().unwrap(), output.to_str().unwrap()]);
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let report = String::from_utf8_lossy(&result.stdout).into_owned();
        assert_eq!(
            report.contains("未读取，样本不受影响"),
            name == "ape",
            "{report}"
        );
        outputs.push(data(&std::fs::read(output).unwrap()).to_vec());
    }
    assert_eq!(outputs[0], outputs[1]);
}
