#![allow(clippy::unwrap_used, clippy::expect_used)]
use qy_codec_alac::AlacPackets;
use qy_codec_mp4::Packets;
use std::{path::Path, process::Command};
fn tool(name: &str, args: &[&str]) -> std::process::Output {
    let o = Command::new(name).args(args).output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    o
}
fn check(path: &Path, expected: &[i32]) {
    let b = std::fs::read(path).unwrap();
    let positions: Vec<_> = b
        .windows(4)
        .enumerate()
        .filter(|(_, x)| *x == b"alac")
        .map(|(i, _)| i)
        .collect();
    let config_at = positions
        .iter()
        .find(|&&i| b.get(i - 4..i) == Some(&36u32.to_be_bytes()))
        .copied()
        .unwrap();
    let cookie = &b[config_at + 8..config_at + 32];
    let mut d = AlacPackets::new(
        Box::leak(vec![0; 8192].into_boxed_slice()),
        Box::leak(vec![0; 8192].into_boxed_slice()),
    )
    .unwrap();
    d.configure_cookie(cookie).unwrap();
    let csv = tool(
        "ffprobe",
        &[
            "-v",
            "error",
            "-show_entries",
            "packet=duration,size,pos",
            "-of",
            "csv=p=0",
            path.to_str().unwrap(),
        ],
    );
    let mut samples = vec![];
    for row in String::from_utf8(csv.stdout).unwrap().lines() {
        let a: Vec<usize> = row.split(',').map(|x| x.parse().unwrap()).collect();
        let (n, size, pos) = (a[0], a[1], a[2]);
        assert_eq!(
            d.decode_packet(&b[pos..pos + size]),
            Ok(n),
            "cookie={cookie:?}, packet {pos}/{size}, detail={:?}",
            d.last_detail()
        );
        samples.extend_from_slice(d.pcm());
        d.release(n);
    }
    assert_eq!(samples.len(), expected.len());
    assert!(
        samples == expected,
        "first sample mismatch {:?}",
        samples.iter().zip(expected).position(|(a, b)| a != b)
    );
    let make = || {
        qy_codec_alac::AlacDecoder::new(
            AlacPackets::new(
                Box::leak(vec![0; 8192].into_boxed_slice()),
                Box::leak(vec![0; 8192].into_boxed_slice()),
            )
            .unwrap(),
            Box::leak(vec![0; 65536].into_boxed_slice()),
            65536,
        )
        .unwrap()
    };
    let checked = qy_testkit::check(make, &[&b]).unwrap();
    assert_eq!(checked[0].ending, qy_testkit::Ending::End);
    assert!(
        checked[0].words == expected,
        "M4A source mismatch {:?}",
        checked[0]
            .words
            .iter()
            .zip(expected)
            .position(|(a, b)| a != b)
    );
    let frames = (expected.len() / d.config().unwrap().channels as usize) as u64;
    assert_eq!(
        qy_testkit::check_seek(
            make,
            &b,
            &[0, 1, 4095, 4096, frames - 1, frames, frames + 1]
        ),
        Ok(qy_testkit::SeekSupport::Supported)
    );
}
#[test]
fn ffmpeg_alac_packets_match_source_integers_for_compressed_and_escape_data() {
    if Command::new("ffmpeg").arg("-version").output().is_err() {
        assert!(std::env::var_os("QY_FFMPEG_REQUIRED").is_none());
        return;
    }
    let dir = std::env::temp_dir().join(format!("qy-alac-packets-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for depth in [16, 24] {
        for channels in [1, 2] {
            for kind in 0..3 {
                let n = 9001;
                let mut expected = vec![];
                let mut raw = vec![];
                let mut rng = 17u32;
                for i in 0..n {
                    for ch in 0..channels {
                        rng ^= rng << 13;
                        rng ^= rng >> 17;
                        rng ^= rng << 5;
                        let v = match kind {
                            0 => 0,
                            1 => {
                                (((i as f64 * 0.037 + ch as f64).sin() * 0.8)
                                    * ((1u32 << (depth - 1)) - 1) as f64)
                                    as i32
                            }
                            _ => (rng as i32) >> (32 - depth),
                        };
                        expected.push(v);
                        raw.extend_from_slice(&v.to_le_bytes()[..depth as usize / 8]);
                    }
                }
                let input = dir.join("in.raw");
                let output = dir.join("out.m4a");
                std::fs::write(&input, &raw).unwrap();
                tool(
                    "ffmpeg",
                    &[
                        "-v",
                        "error",
                        "-y",
                        "-f",
                        if depth == 16 { "s16le" } else { "s24le" },
                        "-ar",
                        "192000",
                        "-ac",
                        &channels.to_string(),
                        "-i",
                        input.to_str().unwrap(),
                        "-c:a",
                        "alac",
                        "-movflags",
                        "+faststart",
                        output.to_str().unwrap(),
                    ],
                );
                check(&output, &expected);
            }
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
}
