use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use lazyframe::ffmpeg::args::FfmpegCommand;
use lazyframe::ffmpeg::runner::{RenderEvent, RenderJob};
use lazyframe::media::keyframes::spawn_keyframe_scan;
use lazyframe::media::waveform::{WAVEFORM_BUCKETS, spawn_waveform_scan};

static TEST_ID: AtomicU64 = AtomicU64::new(0);

struct TestDir(PathBuf);

impl TestDir {
    fn new() -> Self {
        let id = TEST_ID.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("lazyframe-media-test-{}-{id}", std::process::id()));
        fs::create_dir_all(&path).expect("create integration test directory");
        Self(path)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn ffmpeg_available() -> bool {
    Command::new("ffmpeg")
        .arg("-version")
        .output()
        .is_ok_and(|output| output.status.success())
        && Command::new("ffprobe")
            .arg("-version")
            .output()
            .is_ok_and(|output| output.status.success())
}

fn command(argv: Vec<String>) -> FfmpegCommand {
    FfmpegCommand {
        argv,
        label: "integration render".into(),
        weight: 1.0,
    }
}

fn wait_for_event(job: &RenderJob) -> RenderEvent {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        match job.rx.recv_timeout(Duration::from_millis(100)) {
            Ok(event @ RenderEvent::Finished { .. })
            | Ok(event @ RenderEvent::Cancelled)
            | Ok(event @ RenderEvent::Failed { .. }) => return event,
            Ok(RenderEvent::Progress { .. }) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) if Instant::now() < deadline => {}
            Err(error) => panic!("render worker ended without a final event: {error}"),
        }
        assert!(
            Instant::now() < deadline,
            "render did not finish before timeout"
        );
    }
}

fn probe(path: &Path) -> serde_json::Value {
    let output = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "format=duration:stream=codec_type,codec_name,width,height",
            "-of",
            "json",
        ])
        .arg(path)
        .output()
        .expect("run ffprobe");
    assert!(output.status.success());
    serde_json::from_slice(&output.stdout).expect("parse ffprobe json")
}

#[test]
fn ffmpeg_render_with_unicode_paths_has_valid_output_properties() {
    if !ffmpeg_available() {
        eprintln!("skipping FFmpeg integration test: ffmpeg and ffprobe are required");
        return;
    }
    let dir = TestDir::new();
    let input = dir.path("clip with spaces.mp4");
    let temporary = dir.path("temporary.mp4");
    let output = dir.path("გამოტანა.mp4");
    let generated = Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=320x180:rate=24:duration=2",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:sample_rate=48000:duration=2",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
            "-shortest",
        ])
        .arg(&input)
        .status()
        .expect("generate fixture");
    assert!(generated.success());

    let job = RenderJob::spawn(
        vec![command(vec![
            "ffmpeg".into(),
            "-hide_banner".into(),
            "-nostdin".into(),
            "-y".into(),
            "-i".into(),
            input.to_string_lossy().into_owned(),
            "-t".into(),
            "1.0".into(),
            "-vf".into(),
            "scale=160:-2".into(),
            "-c:v".into(),
            "libx264".into(),
            "-c:a".into(),
            "aac".into(),
            temporary.to_string_lossy().into_owned(),
        ])],
        temporary,
        output.clone(),
        None,
        1.0,
    );

    assert!(matches!(wait_for_event(&job), RenderEvent::Finished { .. }));
    assert!(output.is_file());
    let metadata = probe(&output);
    let streams = metadata["streams"].as_array().expect("streams");
    assert_eq!(streams[0]["codec_type"], "video");
    assert_eq!(streams[0]["codec_name"], "h264");
    assert_eq!(streams[0]["width"], 160);
    assert_eq!(streams[0]["height"], 90);
    assert_eq!(streams[1]["codec_type"], "audio");
    let duration: f64 = metadata["format"]["duration"]
        .as_str()
        .expect("duration")
        .parse()
        .expect("numeric duration");
    assert!((0.8..=1.2).contains(&duration));
}

#[test]
fn failed_render_does_not_install_output() {
    if !ffmpeg_available() {
        eprintln!("skipping FFmpeg integration test: ffmpeg and ffprobe are required");
        return;
    }
    let dir = TestDir::new();
    let temporary = dir.path("temporary.mp4");
    let output = dir.path("output.mp4");
    let job = RenderJob::spawn(
        vec![command(vec![
            "ffmpeg".into(),
            "-hide_banner".into(),
            "-nostdin".into(),
            "-i".into(),
            dir.path("missing input.mp4").to_string_lossy().into_owned(),
            "-y".into(),
            temporary.to_string_lossy().into_owned(),
        ])],
        temporary.clone(),
        output.clone(),
        None,
        1.0,
    );

    assert!(matches!(wait_for_event(&job), RenderEvent::Failed { .. }));
    assert!(!output.exists());
    assert!(!temporary.exists());
}

#[test]
fn render_never_overwrites_existing_output() {
    if !ffmpeg_available() {
        eprintln!("skipping FFmpeg integration test: ffmpeg and ffprobe are required");
        return;
    }
    let dir = TestDir::new();
    let input = dir.path("input.mp4");
    let temporary = dir.path("temporary.mp4");
    let output = dir.path("existing.mp4");
    fs::write(&output, b"preserve me").expect("create existing destination");
    let generated = Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "color=c=black:s=64x64:d=0.2",
            "-c:v",
            "libx264",
        ])
        .arg(&input)
        .status()
        .expect("generate fixture");
    assert!(generated.success());
    let job = RenderJob::spawn(
        vec![command(vec![
            "ffmpeg".into(),
            "-hide_banner".into(),
            "-nostdin".into(),
            "-y".into(),
            "-i".into(),
            input.to_string_lossy().into_owned(),
            temporary.to_string_lossy().into_owned(),
        ])],
        temporary.clone(),
        output.clone(),
        None,
        1.0,
    );

    assert!(matches!(wait_for_event(&job), RenderEvent::Failed { .. }));
    assert_eq!(
        fs::read(&output).expect("preserved destination"),
        b"preserve me"
    );
    assert!(!temporary.exists());
}

#[test]
fn cancelled_render_reaps_child_and_cleans_temporary_output() {
    if !ffmpeg_available() {
        eprintln!("skipping FFmpeg integration test: ffmpeg and ffprobe are required");
        return;
    }
    let dir = TestDir::new();
    let temporary = dir.path("temporary.mkv");
    let output = dir.path("output.mkv");
    let job = RenderJob::spawn(
        vec![command(vec![
            "ffmpeg".into(),
            "-hide_banner".into(),
            "-nostdin".into(),
            "-re".into(),
            "-f".into(),
            "lavfi".into(),
            "-i".into(),
            "testsrc2=size=640x360:rate=30:duration=60".into(),
            "-c:v".into(),
            "libx264".into(),
            temporary.to_string_lossy().into_owned(),
        ])],
        temporary.clone(),
        output.clone(),
        None,
        60.0,
    );
    job.cancel();

    assert!(matches!(wait_for_event(&job), RenderEvent::Cancelled));
    drop(job);
    assert!(!output.exists());
    assert!(!temporary.exists());
}

#[test]
fn media_scans_return_keyframes_and_bounded_waveform_data() {
    if !ffmpeg_available() {
        eprintln!("skipping FFmpeg integration test: ffmpeg and ffprobe are required");
        return;
    }
    let dir = TestDir::new();
    let input = dir.path("scans.mp4");
    let generated = Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=160x90:rate=10:duration=2",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:sample_rate=8000:duration=2",
            "-c:v",
            "libx264",
            "-g",
            "5",
            "-c:a",
            "aac",
            "-shortest",
        ])
        .arg(&input)
        .status()
        .expect("generate scan fixture");
    assert!(generated.success());

    let keyframes = spawn_keyframe_scan(input.clone());
    let waveform = spawn_waveform_scan(input, 2.0);
    let keyframes = keyframes
        .rx
        .recv_timeout(Duration::from_secs(10))
        .expect("keyframe scan result");
    let waveform = waveform
        .rx
        .recv_timeout(Duration::from_secs(10))
        .expect("waveform scan result");
    assert!(!keyframes.is_empty());
    assert_eq!(waveform.len(), WAVEFORM_BUCKETS);
    assert!(waveform.iter().any(|peak| *peak > 0.0));
}
