//! Virtual-time embedded host with the real Engine, static queue and DMA feeder.
#![allow(clippy::unwrap_used, clippy::expect_used)]
#[path = "../../qy-codecs-lite/tests/common/mod.rs"]
mod common;
#[path = "../../../tests/support/aifc.rs"]
mod support;
use qy_codecs_lite::LiteDecoder;
use qy_core::engine::{Engine, EngineConfig, ErrorPolicy, ReusePolicy};
use qy_core::{Core, DeviceFormat};
use qy_ext_demo::embedded::{CAPS, PROFILE, QN, Tracks};
use qy_host_embedded::{
    AudioOutput, Demand, Feeder, FeederAccess, Load, Notice, OutputCaps, Player,
};
use qy_pcm_format::static_queue::StaticFrameQueue;
use std::{cell::RefCell, rc::Rc};

struct World {
    feeder: Feeder<QN>,
    format: Option<DeviceFormat>,
    running: bool,
    next: u64,
    period: u64,
    pending: Vec<u8>,
    bytes: Vec<u8>,
    now: u64,
}
impl World {
    fn fill(&mut self) {
        let width = usize::from(self.format.unwrap().block_align());
        let mut buf = vec![0; 256 * width];
        let n = self.feeder.fill(&mut buf).data_frames;
        buf.truncate(n * width);
        self.pending = buf;
    }
    fn advance(&mut self) {
        self.now += 20;
        if self.running && self.now >= self.next {
            self.bytes.append(&mut self.pending);
            self.next += self.period;
            self.fill();
        }
    }
}
#[derive(Clone)]
struct Shared(Rc<RefCell<World>>);
impl FeederAccess<QN> for Shared {
    fn with<R>(&self, f: impl FnOnce(&mut Feeder<QN>) -> R) -> Option<R> {
        Some(f(&mut self.0.borrow_mut().feeder))
    }
}
impl AudioOutput for Shared {
    type Error = ();
    fn caps(&self) -> OutputCaps {
        OutputCaps {
            in_flight: 1,
            ..CAPS
        }
    }
    fn configure(&mut self, f: &DeviceFormat) -> Result<(), ()> {
        self.0.borrow_mut().format = Some(*f);
        Ok(())
    }
    fn start(&mut self) -> Result<(), ()> {
        let mut w = self.0.borrow_mut();
        w.period = (256_000_000u64).div_ceil(u64::from(w.format.ok_or(())?.sample_rate()));
        w.next = w.now + w.period;
        w.running = true;
        w.fill();
        Ok(())
    }
    fn stop(&mut self) {
        let mut w = self.0.borrow_mut();
        w.running = false;
        w.pending.clear();
    }
}
type TestPlayer = Player<LiteDecoder, Tracks, Shared, Shared, QN>;
fn build(tracks: Vec<(String, Vec<u8>)>, seekable: bool) -> (TestPlayer, Shared) {
    let q = Box::leak(Box::new(StaticFrameQueue::<QN>::new()));
    let (producer, consumer) = q.split().unwrap();
    let shared = Shared(Rc::new(RefCell::new(World {
        feeder: Feeder::new(consumer, 1),
        format: None,
        running: false,
        next: 0,
        period: 0,
        pending: vec![],
        bytes: vec![],
        now: 0,
    })));
    let cap = PROFILE.flac_capacity().unwrap();
    let base = qy_codecs_lite::AutoDecoder::new(
        common::leak(qy_core::PCM_WORK_SAMPLES),
        cap,
        common::leak(cap.workspace_len()),
        common::leak(cap.pcm_len()),
    )
    .unwrap();
    let mp4 = qy_codecs_lite::LiteMp4Decoder::new(
        qy_codecs_lite::Mp4Packets::new().with_alac(
            qy_codecs_lite::AlacPackets::new(common::leak(8192), common::leak(8192)).unwrap(),
        ),
        common::leak(65536),
        65536,
    )
    .unwrap();
    let d = LiteDecoder::new(base).with_mp4(mp4);
    let window = d.required_window();
    let core = Core::with_window(common::leak(window), window, d).unwrap();
    let engine = Engine::new(
        core,
        producer,
        &mut [],
        EngineConfig {
            caps: PROFILE.caps,
            reuse: ReusePolicy::Accepts,
            on_error: ErrorPolicy::Skip,
        },
    );
    // Simulation declares 100us per 512-byte unit; these are not board measurements.
    // Existing WAV/FLAC load declarations plus a dedicated AIFF-C PCM load.
    let caps = PROFILE.caps;
    let mut loads = qy_ext_demo::embedded::loads().to_vec();
    loads.push(Load {
        header_jumps: 0,
        unit_jumps: 0,
        jump_us: 0,
        demand: Demand {
            bytes_per_sec: u64::from(caps.max_rate) * u64::from(caps.max_channels) * 8,
            unit_bytes: 512,
            unit_frames: 512 / (u32::from(caps.max_channels) * 8),
        },
        unit_read_us: 100,
        decode_us: 100,
        open_us: 1000,
    });
    loads.push(Load {
        demand: Demand {
            bytes_per_sec: 44100 * 2 * 4,
            unit_bytes: 65536,
            unit_frames: 4096,
        },
        unit_read_us: 100,
        decode_us: 100,
        open_us: 1000,
        header_jumps: 2,
        unit_jumps: 0,
        jump_us: 100,
    });
    let p = Player::new(
        engine,
        Tracks::new(tracks, seekable),
        shared.clone(),
        shared.clone(),
        512,
        &loads,
    )
    .unwrap();
    (p, shared)
}
fn run(p: &mut TestPlayer, w: &Shared, mut hook: impl FnMut(&mut TestPlayer, u64)) -> Vec<Notice> {
    let mut notices = vec![];
    for _ in 0..1_000_000 {
        let now = w.0.borrow().now;
        hook(p, now);
        let step = p.step();
        while let Some(n) = p.pop_notice() {
            notices.push(n)
        }
        w.0.borrow_mut().advance();
        if step == qy_host_embedded::Step::Idle && !p.status().active && !w.0.borrow().running {
            return notices;
        }
    }
    panic!("virtual host timeout: {notices:?}")
}
fn source(tag: &[u8; 4]) -> (Vec<u8>, Vec<u8>) {
    let payload: Vec<u8> = (0..17_640)
        .flat_map(|i| ((i as i16).wrapping_mul(31)).to_be_bytes())
        .collect();
    let expected: Vec<u8> = payload.chunks_exact(2).flat_map(|b| [b[1], b[0]]).collect();
    (
        support::form(&[
            support::fver(),
            support::comm(tag, 16, 2, 8_820, b""),
            support::sound(&payload, 0, 0),
        ]),
        expected,
    )
}
#[test]
fn embedded_player_mixes_extensions_and_none_skips_bad_input_and_pauses_exactly() {
    let (twos, e) = source(b"twos");
    let (none, e2) = source(b"NONE");
    // F5 now supports twos24; an invalid float width remains malformed.
    let bad = support::form(&[support::fver(), support::comm(b"fl32", 24, 2, 0, b"")]);
    let wav = common::fixture("qy-codec-wav", "pcm16_stereo_44k.wav");
    let flac = common::fixture("qy-codec-flac", "cli_16_stereo_44k_default.flac");
    let ref16 = |dir, name| -> Vec<u8> {
        common::fixture(dir, name)
            .chunks_exact(4)
            .flat_map(|b| (i32::from_le_bytes(b.try_into().unwrap()) as i16).to_le_bytes())
            .collect()
    };
    // FFmpeg expands s16 into full-scale s32 (left aligned); the libFLAC
    // fixture below already contains right-aligned source integers.
    let ew: Vec<u8> = common::fixture("qy-codec-wav", "pcm16_stereo_44k.ffmpeg.s32le")
        .chunks_exact(4)
        .flat_map(|b| ((i32::from_le_bytes(b.try_into().unwrap()) >> 16) as i16).to_le_bytes())
        .collect();
    let ef = ref16("qy-codec-flac", "cli_16_stereo_44k_default.s32le");
    let (mut p, w) = build(
        vec![
            ("a.aifc".into(), twos),
            ("bad.aifc".into(), bad),
            ("b.aifc".into(), none),
            ("c.wav".into(), wav),
            ("d.flac".into(), flac),
        ],
        true,
    );
    assert!(p.play(0));
    let mut stage = 0;
    let mut pause_at = 0;
    let notices = run(&mut p, &w, |p, now| {
        if stage == 0 && now > 50_000 {
            p.pause();
            stage = 1;
            pause_at = now
        } else if stage == 1 && now > pause_at + 100_000 {
            p.resume();
            stage = 2;
        }
    });
    assert_eq!(stage, 2);
    assert!(notices.contains(&Notice::Finished));
    assert!(
        notices
            .iter()
            .any(|n| matches!(n, Notice::Skipped { track: 1, .. }))
    );
    let expected = [e, e2, ew, ef].concat();
    let w = w.0.borrow();
    assert!(
        w.bytes == expected,
        "byte mismatch: actual {} expected {}; first difference {:?}",
        w.bytes.len(),
        expected.len(),
        w.bytes.iter().zip(&expected).position(|(a, b)| a != b)
    );
    drop(w);
    assert_eq!(p.status().output.underruns, 0);
    assert_eq!(p.status().counters.decode_errors, 1);
    assert!(p.status().output.paused_fills > 0);
}
#[test]
fn embedded_io_seek_failure_falls_back_to_exact_sequential_decode() {
    for seekable in [true, false] {
        let (bytes, expected) = source(b"twos");
        let (mut p, w) = build(vec![("a.aifc".into(), bytes)], seekable);
        assert!(p.play(0));
        // Public serial command requests the starting position before output starts.
        let mut line = String::new();
        p.command(qy_host_embedded::Command::Seek(100), &mut line)
            .unwrap();
        let notices = run(&mut p, &w, |_, _| {});
        assert!(notices.contains(&Notice::Finished), "{notices:?}");
        assert_eq!(w.0.borrow().bytes, expected[4410 * 4..]);
    }
}

#[test]
fn native_tail_m4a_jumps_in_embedded_host_and_unseekable_fails_once() {
    let fixture = |name: &str| {
        std::fs::read(format!(
            "{}/../qy-codec-alac/tests/fixtures/{name}",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap()
    };
    let front = fixture("alac16_2ch_44100.m4a");
    let tail = fixture("alac16_2ch_44100_tail.m4a");
    let expected: Vec<u8> = fixture("alac16_2ch_44100.s32le")
        .chunks_exact(4)
        .flat_map(|b| (i32::from_le_bytes(b.try_into().unwrap()) as i16).to_le_bytes())
        .collect();
    let (mut p, w) = build(
        vec![
            ("front.m4a".into(), front.clone()),
            ("tail.m4a".into(), tail.clone()),
        ],
        true,
    );
    p.play(0);
    let notices = run(&mut p, &w, |_, _| {});
    assert!(notices.contains(&Notice::Finished));
    assert_eq!(
        w.0.borrow().bytes,
        [expected.clone(), expected.clone()].concat()
    );
    assert_eq!(p.status().counters.parse_jumps, 2);
    assert_eq!(p.status().output.underruns, 0);
    let (mut p, w) = build(
        vec![("tail.m4a".into(), tail), ("front.m4a".into(), front)],
        false,
    );
    p.play(0);
    let notices = run(&mut p, &w, |_, _| {});
    assert!(
        notices
            .iter()
            .any(|n| matches!(n, Notice::Skipped { track: 0, .. }))
    );
    assert_eq!(p.status().counters.unsupported, 1);
    assert_eq!(w.0.borrow().bytes, expected);
}
