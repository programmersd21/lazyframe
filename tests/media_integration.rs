use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use lazyframe::config::Config;
use lazyframe::ffmpeg::args::FfmpegCommand;
use lazyframe::ffmpeg::args::{RenderSpec, build_commands};
use lazyframe::ffmpeg::hwaccel::Capabilities;
use lazyframe::ffmpeg::plan::{
    Container, Encoder, EncoderChoice, RateControl, Scale, Settings, VideoPlan, resolve_plan,
};
use lazyframe::ffmpeg::probe::{MediaMeta, probe_file};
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
        expected_duration_sec: 0.0,
    }
}

fn wait_for_event(job: &RenderJob) -> RenderEvent {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        match job.rx.recv_timeout(Duration::from_millis(100)) {
            Ok(event @ RenderEvent::Finished { .. })
            | Ok(event @ RenderEvent::FinishedMany { .. })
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
            "format=duration:stream=codec_type,codec_name,width,height,avg_frame_rate,r_frame_rate,nb_frames:stream_side_data=rotation:stream_tags=language,title",
            "-of",
            "json",
        ])
        .arg(path)
        .output()
        .expect("run ffprobe");
    assert!(output.status.success());
    serde_json::from_slice(&output.stdout).expect("parse ffprobe json")
}

fn generate_video(path: &Path, size: &str) {
    let generated = Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            &format!("testsrc2=size={size}:rate=24:duration=1"),
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
        ])
        .arg(path)
        .status()
        .expect("generate video fixture");
    assert!(generated.success());
}

fn render_settings(
    input: &Path,
    output: &Path,
    settings: &Settings,
    meta: &MediaMeta,
    dir: &TestDir,
) -> (RenderEvent, usize) {
    let caps = Capabilities::default();
    let plan = resolve_plan(settings, meta, &caps).expect("resolve integration render plan");
    let extension = output
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("mp4");
    let temp_output = dir.path(&format!("temporary.{extension}"));
    let is_two_pass = matches!(
        &plan.video,
        VideoPlan::Encode {
            rate: RateControl::TwoPass(_),
            ..
        }
    );
    let passlog_dir = is_two_pass.then(|| dir.path("passlog"));
    if let Some(path) = &passlog_dir {
        fs::create_dir_all(path).expect("create two-pass log directory");
    }
    let passlog_prefix = passlog_dir.as_ref().map(|path| path.join("lf2pass"));
    let spec = RenderSpec {
        input,
        output: &temp_output,
        start_sec: settings.start.0,
        duration_sec: settings.duration_sec(),
        source_pix_fmt: meta.pix_fmt.as_deref(),
        passlog_prefix,
        caps: &caps,
    };
    let commands = build_commands(&plan, &spec);
    let command_count = commands.len();
    let job = RenderJob::spawn(
        commands,
        temp_output,
        output.to_path_buf(),
        passlog_dir,
        settings.duration_sec(),
    );
    (wait_for_event(&job), command_count)
}

fn settings_for(meta: &MediaMeta) -> Settings {
    Config::default().initial_settings(meta.duration_sec)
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
fn missing_render_executable_reports_failure_and_cleans_temporary_output() {
    let dir = TestDir::new();
    let temporary = dir.path("temporary.mkv");
    let output = dir.path("output.mkv");
    let job = RenderJob::spawn(
        vec![command(vec![
            dir.path("missing-ffmpeg").to_string_lossy().into_owned(),
            "-version".into(),
        ])],
        temporary.clone(),
        output.clone(),
        None,
        1.0,
    );

    let event = wait_for_event(&job);
    assert!(matches!(event, RenderEvent::Failed { .. }));
    drop(job);
    assert!(!temporary.exists());
    assert!(!output.exists());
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
fn dropping_active_render_cancels_and_cleans_up() {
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
    let started = Instant::now();
    drop(job);
    assert!(started.elapsed() < Duration::from_secs(5));
    assert!(!temporary.exists());
    assert!(!output.exists());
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

#[test]
fn probe_inventories_multiple_audio_streams_and_subtitles() {
    if !ffmpeg_available() {
        eprintln!("skipping FFmpeg integration test: ffmpeg and ffprobe are required");
        return;
    }
    let dir = TestDir::new();
    let input = dir.path("tracks.mkv");
    let subtitle = dir.path("subtitle.srt");
    fs::write(&subtitle, "1\n00:00:00,000 --> 00:00:00,800\ntrack test\n")
        .expect("write subtitle fixture");
    let status = Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "color=c=black:s=64x64:d=1",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=1",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=880:duration=1",
            "-i",
        ])
        .arg(&subtitle)
        .args([
            "-map",
            "0:v:0",
            "-map",
            "1:a:0",
            "-map",
            "2:a:0",
            "-map",
            "3:s:0",
            "-metadata:s:a:0",
            "language=eng",
            "-metadata:s:a:1",
            "language=fra",
            "-metadata:s:a:1",
            "title=French",
            "-c:v",
            "libx264",
            "-c:a",
            "flac",
            "-c:s",
            "srt",
        ])
        .arg(&input)
        .status()
        .expect("generate multi-stream fixture");
    assert!(status.success());
    let metadata = probe_file(&input).expect("probe multi-stream fixture");
    assert_eq!(
        metadata
            .streams
            .iter()
            .filter(|stream| stream.kind == "audio")
            .count(),
        2
    );
    assert_eq!(
        metadata
            .streams
            .iter()
            .filter(|stream| stream.kind == "subtitle")
            .count(),
        1
    );

    let output = dir.path("selected-track.mkv");
    let settings = settings_for(&metadata);
    let caps = Capabilities::default();
    let plan = resolve_plan(&settings, &metadata, &caps).expect("resolve track plan");
    let spec = RenderSpec {
        input: &input,
        output: &dir.path("selected-track.part.mkv"),
        start_sec: settings.start.0,
        duration_sec: settings.duration_sec(),
        source_pix_fmt: metadata.pix_fmt.as_deref(),
        passlog_prefix: None,
        caps: &caps,
    };
    let commands = lazyframe::ffmpeg::args::build_commands_with_audio_stream(&plan, &spec, 1);
    let temporary = spec.output.to_path_buf();
    let job = RenderJob::spawn(
        commands,
        temporary,
        output.clone(),
        None,
        settings.duration_sec(),
    );
    let event = wait_for_event(&job);
    assert!(matches!(event, RenderEvent::Finished { .. }));
    let rendered = probe(&output);
    let streams = rendered["streams"].as_array().expect("rendered streams");
    assert_eq!(
        streams
            .iter()
            .filter(|stream| stream["codec_type"] == "audio")
            .count(),
        1
    );
    assert_eq!(
        streams
            .iter()
            .find(|stream| stream["codec_type"] == "audio")
            .and_then(|stream| stream["tags"]["language"].as_str()),
        Some("fra")
    );
}

#[test]
fn rotated_and_variable_frame_rate_stream_copy_preserves_media_metadata() {
    if !ffmpeg_available() {
        eprintln!("skipping FFmpeg integration test: ffmpeg and ffprobe are required");
        return;
    }
    let dir = TestDir::new();
    let source = dir.path("source.mp4");
    let rotated = dir.path("rotated.mp4");
    generate_video(&source, "320x180");

    let help = Command::new("ffmpeg")
        .args(["-hide_banner", "-h", "full"])
        .output()
        .expect("inspect FFmpeg rotation options");
    let help_text = format!(
        "{}{}",
        String::from_utf8_lossy(&help.stdout),
        String::from_utf8_lossy(&help.stderr)
    );
    let mut rotate_command = Command::new("ffmpeg");
    rotate_command.args(["-hide_banner", "-loglevel", "error", "-y"]);
    if help_text.contains("-display_rotation") {
        rotate_command.args(["-display_rotation:v:0", "90", "-i"]);
    } else {
        rotate_command.arg("-i");
    }
    let rotate_command = rotate_command.arg(&source).args(["-c", "copy"]);
    if !help_text.contains("-display_rotation") {
        rotate_command.args(["-metadata:s:v:0", "rotate=90"]);
    }
    let rotated_status = rotate_command
        .arg(&rotated)
        .status()
        .expect("write rotated fixture");
    assert!(rotated_status.success(), "could not write rotated fixture");
    let rotated_meta = probe_file(&rotated).expect("probe rotated input");
    assert_eq!((rotated_meta.width, rotated_meta.height), (180, 320));
    assert_eq!(rotated_meta.rotation.abs() % 180, 90);

    let rotated_output = dir.path("rotated-copy.mp4");
    let (event, commands) = render_settings(
        &rotated,
        &rotated_output,
        &settings_for(&rotated_meta),
        &rotated_meta,
        &dir,
    );
    assert_eq!(commands, 1);
    assert!(matches!(event, RenderEvent::Finished { .. }));
    let output_meta = probe_file(&rotated_output).expect("probe rotated output");
    assert_eq!((output_meta.width, output_meta.height), (180, 320));
    assert_eq!(output_meta.rotation.abs() % 180, 90);

    let vfr = dir.path("variable-rate.mp4");
    let vfr_filter = "select='if(lt(t,0.5),1,not(mod(n,2)))'";
    let mut vfr_command = Command::new("ffmpeg");
    vfr_command.args([
        "-hide_banner",
        "-loglevel",
        "error",
        "-y",
        "-f",
        "lavfi",
        "-i",
        "testsrc2=size=320x180:rate=24:duration=1",
        "-vf",
        vfr_filter,
    ]);
    if help_text.contains("-fps_mode") {
        vfr_command.args(["-fps_mode", "vfr"]);
    } else {
        vfr_command.args(["-vsync", "vfr"]);
    }
    let generated = vfr_command
        .args(["-c:v", "libx264", "-pix_fmt", "yuv420p"])
        .arg(&vfr)
        .status()
        .expect("generate variable frame-rate fixture");
    assert!(generated.success());
    let vfr_meta = probe_file(&vfr).expect("probe variable frame-rate input");
    assert!(vfr_meta.vfr_or_unknown);
    let vfr_output = dir.path("variable-rate-copy.mp4");
    let (event, commands) =
        render_settings(&vfr, &vfr_output, &settings_for(&vfr_meta), &vfr_meta, &dir);
    assert_eq!(commands, 1);
    assert!(matches!(event, RenderEvent::Finished { .. }));
    let input_rates = probe(&vfr);
    let output_rates = probe(&vfr_output);
    assert_eq!(
        input_rates["streams"][0]["nb_frames"],
        output_rates["streams"][0]["nb_frames"]
    );
    assert_ne!(
        output_rates["streams"][0]["avg_frame_rate"],
        output_rates["streams"][0]["r_frame_rate"]
    );
}

#[test]
fn different_source_aspect_ratios_render_at_requested_height() {
    if !ffmpeg_available() {
        eprintln!("skipping FFmpeg integration test: ffmpeg and ffprobe are required");
        return;
    }
    let dir = TestDir::new();
    for (name, size, expected) in [
        ("landscape", "320x180", (284, 160)),
        ("portrait", "180x320", (90, 160)),
        ("square", "192x192", (160, 160)),
    ] {
        let input = dir.path(&format!("{name}.mp4"));
        let output = dir.path(&format!("{name}-scaled.mp4"));
        generate_video(&input, size);
        let meta = probe_file(&input).expect("probe aspect-ratio fixture");
        let mut settings = settings_for(&meta);
        settings.scale = Some(Scale::Height(160));
        let (event, _) = render_settings(&input, &output, &settings, &meta, &dir);
        assert!(matches!(event, RenderEvent::Finished { .. }));
        let rendered = probe(&output);
        assert_eq!(
            (
                rendered["streams"][0]["width"].as_u64().unwrap_or_default() as u32,
                rendered["streams"][0]["height"]
                    .as_u64()
                    .unwrap_or_default() as u32,
            ),
            expected
        );
    }
}

#[test]
fn audio_only_conversion_and_gif_export_have_expected_streams() {
    if !ffmpeg_available() {
        eprintln!("skipping FFmpeg integration test: ffmpeg and ffprobe are required");
        return;
    }
    let dir = TestDir::new();
    let audio_input = dir.path("audio-only.wav");
    let generated_audio = Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:sample_rate=48000:duration=1",
            "-c:a",
            "pcm_s16le",
        ])
        .arg(&audio_input)
        .status()
        .expect("generate audio-only fixture");
    assert!(generated_audio.success());
    let audio_meta = probe_file(&audio_input).expect("probe audio-only input");
    assert!(audio_meta.is_audio_only());
    let audio_output = dir.path("audio-only.mp3");
    let mut audio_settings = settings_for(&audio_meta);
    audio_settings.container = Container::Mp3;
    let (event, _) = render_settings(
        &audio_input,
        &audio_output,
        &audio_settings,
        &audio_meta,
        &dir,
    );
    assert!(matches!(event, RenderEvent::Finished { .. }));
    let audio_streams = probe(&audio_output);
    let streams = audio_streams["streams"].as_array().expect("audio streams");
    assert_eq!(streams.len(), 1);
    assert_eq!(streams[0]["codec_type"], "audio");
    assert_eq!(streams[0]["codec_name"], "mp3");

    let video_input = dir.path("gif-source.mp4");
    generate_video(&video_input, "320x180");
    let video_meta = probe_file(&video_input).expect("probe gif source");
    let mut gif_settings = settings_for(&video_meta);
    gif_settings.container = Container::Gif;
    gif_settings.gif_width = 160;
    gif_settings.gif_fps = 8;
    let gif_output = dir.path("output.gif");
    let (event, _) = render_settings(&video_input, &gif_output, &gif_settings, &video_meta, &dir);
    assert!(
        matches!(event, RenderEvent::Finished { .. }),
        "gif render failed: {event:?}"
    );
    let gif_streams = probe(&gif_output);
    let streams = gif_streams["streams"].as_array().expect("gif streams");
    assert_eq!(streams.len(), 1);
    assert_eq!(streams[0]["codec_name"], "gif");
    assert_eq!(streams[0]["width"], 160);
    assert_eq!(streams[0]["height"], 90);
}

#[test]
fn two_pass_encoding_renders_a_valid_output() {
    if !ffmpeg_available() {
        eprintln!("skipping FFmpeg integration test: ffmpeg and ffprobe are required");
        return;
    }
    let dir = TestDir::new();
    let input = dir.path("two-pass-source.mp4");
    let output = dir.path("two-pass-output.mp4");
    generate_video(&input, "320x180");
    let meta = probe_file(&input).expect("probe two-pass source");
    let mut settings = settings_for(&meta);
    settings.encoder = EncoderChoice::Specific(Encoder::X264);
    settings.target_mb = Some(2.0);
    let (event, commands) = render_settings(&input, &output, &settings, &meta, &dir);
    assert_eq!(commands, 2);
    assert!(matches!(event, RenderEvent::Finished { .. }));
    let rendered = probe(&output);
    assert_eq!(rendered["streams"][0]["codec_type"], "video");
    assert_eq!(rendered["streams"][0]["codec_name"], "h264");
    let duration = rendered["format"]["duration"]
        .as_str()
        .expect("two-pass duration")
        .parse::<f64>()
        .expect("numeric two-pass duration");
    assert!((0.8..=1.2).contains(&duration));
}

fn generate_av_fixture(path: &Path, secs: u32) {
    let generated = Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            &format!("testsrc2=size=320x180:rate=24:duration={secs}"),
            "-f",
            "lavfi",
            "-i",
            &format!("sine=frequency=440:sample_rate=48000:duration={secs}"),
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
            "-shortest",
        ])
        .arg(path)
        .status()
        .expect("generate av fixture");
    assert!(generated.success());
}

fn probe_duration(path: &Path) -> f64 {
    probe(path)["format"]["duration"]
        .as_str()
        .expect("duration")
        .parse()
        .expect("numeric duration")
}

fn first_frame_mean_rgb(path: &Path) -> (f64, f64, f64) {
    let out = Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-ss", "0.05", "-i"])
        .arg(path)
        .args([
            "-frames:v",
            "1",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgb24",
            "pipe:1",
        ])
        .output()
        .expect("extract frame");
    assert!(out.status.success());
    let px = out.stdout.as_chunks::<3>().0;
    assert!(!px.is_empty());
    let n = px.len() as f64;
    (
        px.iter().map(|p| p[0] as f64).sum::<f64>() / n,
        px.iter().map(|p| p[1] as f64).sum::<f64>() / n,
        px.iter().map(|p| p[2] as f64).sum::<f64>() / n,
    )
}

#[test]
fn separate_segment_exports_render_valid_files() {
    if !ffmpeg_available() {
        eprintln!("skipping FFmpeg integration test: ffmpeg and ffprobe are required");
        return;
    }
    use lazyframe::ffmpeg::plan::{TimeRange, TrimMode};
    use lazyframe::ffmpeg::segments::{build_separate_export, segment_final_paths};

    let dir = TestDir::new();
    let input = dir.path("segments-source.mp4");
    generate_av_fixture(&input, 3);
    let meta = probe_file(&input).expect("probe segment source");
    let mut settings = settings_for(&meta);
    settings.trim_mode = TrimMode::Accurate;
    settings.segments = vec![
        TimeRange::new(0.2, 1.0).expect("range"),
        TimeRange::new(1.5, 2.2).expect("range"),
    ];
    let finals = segment_final_paths(&input, &dir.0, "mp4", 2);
    let temps: Vec<_> = finals
        .iter()
        .enumerate()
        .map(|(i, f)| (dir.path(&format!("part{i}.tmp.mp4")), f.clone()))
        .collect();
    let export = build_separate_export(
        &settings,
        &meta,
        &Capabilities::default(),
        0,
        &input,
        &temps,
        None,
    )
    .expect("build separate export");
    let job = RenderJob::spawn_outputs(
        export.commands,
        export.installs,
        export.intermediates,
        None,
        export.total_duration_sec,
        false,
    );
    let event = wait_for_event(&job);
    assert!(
        matches!(event, RenderEvent::FinishedMany { ref outputs, .. } if outputs.len() == 2),
        "{event:?}"
    );
    for (final_path, expected) in finals.iter().zip([0.8, 0.7]) {
        assert!(final_path.is_file(), "missing {}", final_path.display());
        let duration = probe_duration(final_path);
        assert!(
            (duration - expected).abs() < 0.25,
            "{final_path:?} duration {duration} vs expected {expected}"
        );
    }
}

#[test]
fn concat_export_joins_segments_into_one_valid_file() {
    if !ffmpeg_available() {
        eprintln!("skipping FFmpeg integration test: ffmpeg and ffprobe are required");
        return;
    }
    use lazyframe::ffmpeg::plan::{TimeRange, TrimMode};
    use lazyframe::ffmpeg::segments::{build_concat_export, concat_list_contents};

    let dir = TestDir::new();
    let input = dir.path("concat-source.mp4");
    generate_av_fixture(&input, 3);
    let meta = probe_file(&input).expect("probe concat source");
    let mut settings = settings_for(&meta);
    settings.trim_mode = TrimMode::Accurate;
    settings.segments = vec![
        TimeRange::new(0.2, 1.0).expect("range"),
        TimeRange::new(1.5, 2.2).expect("range"),
    ];
    let parts_dir = dir.path("parts");
    fs::create_dir_all(&parts_dir).expect("create parts dir");
    let list_path = dir.path("concat.txt");
    let parts: Vec<_> = (0..2)
        .map(|i| parts_dir.join(format!("part{i:02}.mp4")))
        .collect();
    fs::write(&list_path, concat_list_contents(&parts)).expect("write concat list");
    let final_temp = dir.path("joined.tmp.mp4");
    let final_output = dir.path("joined.mp4");
    let export = build_concat_export(
        &settings,
        &meta,
        &Capabilities::default(),
        0,
        &input,
        &parts_dir,
        "mp4",
        &list_path,
        &final_temp,
        &final_output,
        None,
    )
    .expect("build concat export");
    let job = RenderJob::spawn_outputs(
        export.commands,
        export.installs,
        export.intermediates,
        None,
        export.total_duration_sec,
        false,
    );
    let event = wait_for_event(&job);
    assert!(matches!(event, RenderEvent::Finished { .. }), "{event:?}");
    assert!(final_output.is_file());
    assert!(!parts_dir.exists(), "part directory must be cleaned up");
    let duration = probe_duration(&final_output);
    assert!((duration - 1.5).abs() < 0.35, "concat duration {duration}");
    let streams = probe(&final_output);
    let types: Vec<_> = streams["streams"]
        .as_array()
        .expect("streams")
        .iter()
        .filter_map(|s| s["codec_type"].as_str())
        .collect();
    assert!(types.contains(&"video"));
    assert!(types.contains(&"audio"));
}

#[test]
fn accurate_trim_starts_at_requested_frame_while_copy_starts_at_keyframe() {
    if !ffmpeg_available() {
        eprintln!("skipping FFmpeg integration test: ffmpeg and ffprobe are required");
        return;
    }
    use lazyframe::ffmpeg::plan::TrimMode;

    let dir = TestDir::new();
    let input = dir.path("red-then-blue.mp4");
    let generated = Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "color=c=red:s=64x64:r=10:d=1",
            "-f",
            "lavfi",
            "-i",
            "color=c=blue:s=64x64:r=10:d=1",
            "-filter_complex",
            "[0:v][1:v]concat=n=2:v=1:a=0[v]",
            "-map",
            "[v]",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-g",
            "1000",
            // scenecut would plant a fresh keyframe at the red/blue boundary and
            // ruin the point of this test: exactly one keyframe, at t=0.
            "-sc_threshold",
            "0",
        ])
        .arg(&input)
        .status()
        .expect("generate color fixture");
    assert!(generated.success());
    let meta = probe_file(&input).expect("probe color fixture");

    let mut accurate = settings_for(&meta);
    accurate.trim_mode = TrimMode::Accurate;
    accurate.start = lazyframe::ffmpeg::plan::TimestampSec(1.3);
    accurate.end = lazyframe::ffmpeg::plan::TimestampSec(1.8);
    let accurate_out = dir.path("accurate.mp4");
    let (event, _) = render_settings(&input, &accurate_out, &accurate, &meta, &dir);
    assert!(matches!(event, RenderEvent::Finished { .. }), "{event:?}");
    let (r, _, b) = first_frame_mean_rgb(&accurate_out);
    assert!(
        b > r,
        "accurate trim should start in the blue half: r={r} b={b}"
    );

    let mut fast = settings_for(&meta);
    fast.start = lazyframe::ffmpeg::plan::TimestampSec(1.3);
    fast.end = lazyframe::ffmpeg::plan::TimestampSec(1.8);
    let fast_out = dir.path("fast.mp4");
    let (event, _) = render_settings(&input, &fast_out, &fast, &meta, &dir);
    assert!(matches!(event, RenderEvent::Finished { .. }), "{event:?}");
    let (r, _, b) = first_frame_mean_rgb(&fast_out);
    assert!(
        r > b,
        "stream copy should start at the t=0 keyframe (red half): r={r} b={b}"
    );
}

#[test]
fn rotation_swaps_output_dimensions_and_subtitles_pass_through() {
    if !ffmpeg_available() {
        eprintln!("skipping FFmpeg integration test: ffmpeg and ffprobe are required");
        return;
    }
    use lazyframe::ffmpeg::plan::Rotation;

    let dir = TestDir::new();
    let input = dir.path("landscape.mp4");
    generate_video(&input, "320x180");
    let meta = probe_file(&input).expect("probe rotation source");
    let mut settings = settings_for(&meta);
    settings.rotation = Rotation::Cw90;
    let output = dir.path("rotated-out.mp4");
    let (event, _) = render_settings(&input, &output, &settings, &meta, &dir);
    assert!(matches!(event, RenderEvent::Finished { .. }), "{event:?}");
    let rendered = probe(&output);
    assert_eq!(rendered["streams"][0]["width"], 180);
    assert_eq!(rendered["streams"][0]["height"], 320);

    // subtitle passthrough into mkv, which stream-copies subrip fine.
    let sub_path = dir.path("caption.srt");
    fs::write(&sub_path, "1\n00:00:00,000 --> 00:00:00,800\nhello\n").expect("write srt");
    let with_subs = dir.path("with-subs.mkv");
    let made = Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "color=c=black:s=64x64:d=1:r=10",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=1",
            "-i",
        ])
        .arg(&sub_path)
        .args([
            "-map", "0:v:0", "-map", "1:a:0", "-map", "2:s:0", "-c:v", "libx264", "-c:a", "aac",
            "-c:s", "srt",
        ])
        .arg(&with_subs)
        .status()
        .expect("generate subtitle fixture");
    assert!(made.success());
    let sub_meta = probe_file(&with_subs).expect("probe subtitle fixture");
    let mut sub_settings = settings_for(&sub_meta);
    sub_settings.container = Container::Mkv;
    let sub_output = dir.path("subs-out.mkv");
    let (event, _) = render_settings(&with_subs, &sub_output, &sub_settings, &sub_meta, &dir);
    assert!(matches!(event, RenderEvent::Finished { .. }), "{event:?}");
    let rendered = probe(&sub_output);
    let types: Vec<_> = rendered["streams"]
        .as_array()
        .expect("streams")
        .iter()
        .filter_map(|s| s["codec_type"].as_str())
        .collect();
    assert!(
        types.contains(&"subtitle"),
        "subtitle stream missing from output: {types:?}"
    );
}

#[test]
fn preview_worker_decodes_rotated_and_plain_frames() {
    if !ffmpeg_available() {
        eprintln!("skipping FFmpeg integration test: ffmpeg and ffprobe are required");
        return;
    }
    use lazyframe::ffmpeg::plan::{Flip, Rotation};
    use lazyframe::media::preview::PreviewWorker;

    let dir = TestDir::new();
    let input = dir.path("preview-rotate.mp4");
    generate_video(&input, "320x180");
    let mut worker = PreviewWorker::spawn(input.clone(), 320, 180);

    let generation_plain = worker.request(0.0, 240, Rotation::None, Flip::None, 320, 180);
    let plain = worker
        .rx
        .recv_timeout(Duration::from_secs(10))
        .expect("plain preview frame");
    assert_eq!(plain.generation, generation_plain);
    assert!(
        plain.image.width() > plain.image.height(),
        "plain frame should stay landscape: {}x{}",
        plain.image.width(),
        plain.image.height()
    );

    let generation_rotated = worker.request(0.0, 240, Rotation::Cw90, Flip::None, 180, 320);
    let rotated = worker
        .rx
        .recv_timeout(Duration::from_secs(10))
        .expect("rotated preview frame");
    assert_eq!(rotated.generation, generation_rotated);
    assert!(
        rotated.image.height() > rotated.image.width(),
        "rotated frame should be portrait: {}x{}",
        rotated.image.width(),
        rotated.image.height()
    );
    assert_ne!(
        plain.key, rotated.key,
        "transform must be part of the cache key"
    );
}

/// mean and spread of the first frame's rgb bytes. a black or empty render has both near zero.
fn frame_stats(path: &Path) -> (f64, f64) {
    let out = Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-i"])
        .arg(path)
        .args([
            "-frames:v",
            "1",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgb24",
            "pipe:1",
        ])
        .output()
        .expect("extract frame");
    assert!(out.status.success());
    let px = out.stdout.as_chunks::<3>().0;
    assert!(!px.is_empty(), "no frame decoded from {}", path.display());
    let n = px.len() as f64;
    let mean = px
        .iter()
        .map(|p| (p[0] as f64 + p[1] as f64 + p[2] as f64) / 3.0)
        .sum::<f64>()
        / n;
    let variance = px
        .iter()
        .map(|p| {
            let v = (p[0] as f64 + p[1] as f64 + p[2] as f64) / 3.0;
            (v - mean) * (v - mean)
        })
        .sum::<f64>()
        / n;
    (mean, variance.sqrt())
}

fn assert_not_black(path: &Path, what: &str) {
    let (mean, spread) = frame_stats(path);
    assert!(
        mean > 20.0 && spread > 5.0,
        "{what} looks black or empty: mean {mean:.1} spread {spread:.1} ({})",
        path.display()
    );
}

#[test]
fn transformed_exports_are_not_black() {
    if !ffmpeg_available() {
        eprintln!("skipping FFmpeg integration test: ffmpeg and ffprobe are required");
        return;
    }
    use lazyframe::ffmpeg::plan::{AspectMode, Flip, Rotation, Scale};

    let dir = TestDir::new();
    let input = dir.path("colorful.mp4");
    generate_video(&input, "320x180");
    let meta = probe_file(&input).expect("probe transform source");

    for (tag, rotation, flip, scale, aspect) in [
        ("rotate", Rotation::Cw90, Flip::None, None, AspectMode::Fit),
        ("flip", Rotation::None, Flip::Both, None, AspectMode::Fit),
        (
            "fit",
            Rotation::None,
            Flip::None,
            Some(Scale::Exact(180, 320)),
            AspectMode::Fit,
        ),
        (
            "fill",
            Rotation::Cw90,
            Flip::Horizontal,
            Some(Scale::Exact(180, 320)),
            AspectMode::Fill,
        ),
    ] {
        let mut settings = settings_for(&meta);
        settings.rotation = rotation;
        settings.flip = flip;
        settings.scale = scale;
        settings.aspect_mode = aspect;
        let output = dir.path(&format!("transformed-{tag}.mp4"));
        let (event, _) = render_settings(&input, &output, &settings, &meta, &dir);
        assert!(
            matches!(event, RenderEvent::Finished { .. }),
            "{tag}: {event:?}"
        );
        assert_not_black(&output, tag);
    }
}

#[test]
fn separate_segment_exports_are_not_black() {
    if !ffmpeg_available() {
        eprintln!("skipping FFmpeg integration test: ffmpeg and ffprobe are required");
        return;
    }
    use lazyframe::ffmpeg::plan::TimeRange;
    use lazyframe::ffmpeg::segments::{build_separate_export, segment_final_paths};

    let dir = TestDir::new();
    let input = dir.path("segments-color.mp4");
    generate_video(&input, "320x180");
    let meta = probe_file(&input).expect("probe segment source");
    let mut settings = settings_for(&meta);
    settings.segments = vec![
        TimeRange::new(0.1, 0.6).expect("range"),
        TimeRange::new(0.7, 1.0).expect("range"),
    ];
    let finals = segment_final_paths(&input, &dir.0, "mp4", 2);
    let pairs: Vec<_> = finals
        .iter()
        .enumerate()
        .map(|(i, f)| (dir.path(&format!("seg{i}.tmp.mp4")), f.clone()))
        .collect();
    let export = build_separate_export(
        &settings,
        &meta,
        &Capabilities::default(),
        0,
        &input,
        &pairs,
        None,
    )
    .expect("build separate export");
    let job = RenderJob::spawn_outputs(
        export.commands,
        export.installs,
        export.intermediates,
        None,
        export.total_duration_sec,
        false,
    );
    let event = wait_for_event(&job);
    assert!(
        matches!(event, RenderEvent::FinishedMany { .. }),
        "{event:?}"
    );
    for path in &finals {
        assert_not_black(path, "segment part");
    }
}

#[test]
fn transformed_gif_two_pass_and_trimmed_exports_are_not_black() {
    if !ffmpeg_available() {
        eprintln!("skipping FFmpeg integration test: ffmpeg and ffprobe are required");
        return;
    }
    use lazyframe::ffmpeg::plan::{Rotation, TimestampSec};

    let dir = TestDir::new();
    let input = dir.path("combo-source.mp4");
    generate_video(&input, "320x180");
    let meta = probe_file(&input).expect("probe combo source");

    // gif carries the same transform chain through its palette graph.
    let mut gif = settings_for(&meta);
    gif.container = Container::Gif;
    gif.rotation = Rotation::Cw90;
    gif.gif_width = 120;
    let gif_out = dir.path("combo.gif");
    let (event, _) = render_settings(&input, &gif_out, &gif, &meta, &dir);
    assert!(
        matches!(event, RenderEvent::Finished { .. }),
        "gif: {event:?}"
    );
    assert_not_black(&gif_out, "gif with rotation");

    // two-pass + rotation: both passes must carry the filter chain.
    let mut two_pass = settings_for(&meta);
    two_pass.rotation = Rotation::Ccw90;
    two_pass.encoder = EncoderChoice::Specific(Encoder::X264);
    two_pass.target_mb = Some(2.0);
    let tp_out = dir.path("two-pass-rotated.mp4");
    let (event, commands) = render_settings(&input, &tp_out, &two_pass, &meta, &dir);
    assert_eq!(commands, 2);
    assert!(
        matches!(event, RenderEvent::Finished { .. }),
        "two-pass: {event:?}"
    );
    assert_not_black(&tp_out, "two-pass with rotation");

    // trim + rotation: seeking and filtering together.
    let mut trimmed = settings_for(&meta);
    trimmed.rotation = Rotation::Rot180;
    trimmed.start = TimestampSec(0.2);
    trimmed.end = TimestampSec(0.8);
    let trim_out = dir.path("trimmed-rotated.mp4");
    let (event, _) = render_settings(&input, &trim_out, &trimmed, &meta, &dir);
    assert!(
        matches!(event, RenderEvent::Finished { .. }),
        "trim: {event:?}"
    );
    assert_not_black(&trim_out, "trimmed with rotation");
}

#[test]
fn empty_or_streamless_render_is_rejected_before_install() {
    if !ffmpeg_available() {
        eprintln!("skipping FFmpeg integration test: ffmpeg and ffprobe are required");
        return;
    }
    let dir = TestDir::new();
    let temporary = dir.path("temporary.mp4");
    let output = dir.path("output.mp4");
    // `-f lavfi -i color` with a zero duration exits 0 but muxes no frames.
    let job = RenderJob::spawn(
        vec![command(vec![
            "ffmpeg".into(),
            "-hide_banner".into(),
            "-loglevel".into(),
            "error".into(),
            "-nostdin".into(),
            "-y".into(),
            "-f".into(),
            "lavfi".into(),
            "-i".into(),
            "color=c=black:s=64x64:d=0".into(),
            "-c:v".into(),
            "libx264".into(),
            temporary.to_string_lossy().into_owned(),
        ])],
        temporary.clone(),
        output.clone(),
        None,
        1.0,
    );
    let event = wait_for_event(&job);
    assert!(matches!(event, RenderEvent::Failed { .. }), "{event:?}");
    assert!(!output.exists(), "empty render must not be installed");
    assert!(!temporary.exists());
}

#[test]
fn single_frame_render_is_rejected_as_effectively_empty() {
    if !ffmpeg_available() {
        eprintln!("skipping FFmpeg integration test: ffmpeg and ffprobe are required");
        return;
    }
    let dir = TestDir::new();
    let input = dir.path("one-frame-source.mp4");
    generate_video(&input, "320x180");
    let temporary = dir.path("temporary.mp4");
    let output = dir.path("output.mp4");
    let job = RenderJob::spawn(
        vec![command(vec![
            "ffmpeg".into(),
            "-hide_banner".into(),
            "-loglevel".into(),
            "error".into(),
            "-nostdin".into(),
            "-y".into(),
            "-i".into(),
            input.to_string_lossy().into_owned(),
            "-frames:v".into(),
            "1".into(),
            "-c:v".into(),
            "libx264".into(),
            temporary.to_string_lossy().into_owned(),
        ])],
        temporary.clone(),
        output.clone(),
        None,
        1.0,
    );
    let event = wait_for_event(&job);
    assert!(matches!(event, RenderEvent::Failed { .. }), "{event:?}");
    assert!(!output.exists());
    assert!(!temporary.exists());
}

#[test]
fn confirmed_overwrite_replaces_existing_output() {
    if !ffmpeg_available() {
        eprintln!("skipping FFmpeg integration test: ffmpeg and ffprobe are required");
        return;
    }
    let dir = TestDir::new();
    let input = dir.path("overwrite-source.mp4");
    generate_video(&input, "320x180");
    let temporary = dir.path("temporary.mp4");
    let output = dir.path("existing.mp4");
    fs::write(&output, b"old garbage").expect("create existing destination");

    let make_job = |replace: bool| {
        RenderJob::spawn_outputs(
            vec![command(vec![
                "ffmpeg".into(),
                "-hide_banner".into(),
                "-loglevel".into(),
                "error".into(),
                "-nostdin".into(),
                "-y".into(),
                "-i".into(),
                input.to_string_lossy().into_owned(),
                "-t".into(),
                "0.5".into(),
                "-c:v".into(),
                "libx264".into(),
                temporary.to_string_lossy().into_owned(),
            ])],
            vec![(temporary.clone(), output.clone())],
            Vec::new(),
            None,
            0.5,
            replace,
        )
    };

    // unconfirmed: the old file survives and the job fails.
    let job = make_job(false);
    assert!(matches!(wait_for_event(&job), RenderEvent::Failed { .. }));
    assert_eq!(fs::read(&output).ok(), Some(b"old garbage".to_vec()));

    // confirmed (user pressed y): the destination is replaced with real media.
    let job = make_job(true);
    assert!(matches!(wait_for_event(&job), RenderEvent::Finished { .. }));
    let rendered = probe(&output);
    assert_eq!(rendered["streams"][0]["codec_type"], "video");
    assert_ne!(fs::read(&output).ok(), Some(b"old garbage".to_vec()));
}

#[test]
fn multi_install_rolls_back_when_a_later_install_fails() {
    if !ffmpeg_available() {
        eprintln!("skipping FFmpeg integration test: ffmpeg and ffprobe are required");
        return;
    }
    let dir = TestDir::new();
    let input = dir.path("rollback-source.mp4");
    generate_video(&input, "320x180");
    let temp1 = dir.path("temp1.mp4");
    let temp2 = dir.path("temp2.mp4");
    let final1 = dir.path("final1.mp4");
    let final2 = dir.path("final2.mp4");
    // a directory at the second destination makes the second install fail.
    fs::create_dir_all(&final2).expect("create blocking directory");

    let render_command = |temp: &Path| {
        command(vec![
            "ffmpeg".into(),
            "-hide_banner".into(),
            "-loglevel".into(),
            "error".into(),
            "-nostdin".into(),
            "-y".into(),
            "-i".into(),
            input.to_string_lossy().into_owned(),
            "-t".into(),
            "0.3".into(),
            "-c:v".into(),
            "libx264".into(),
            temp.to_string_lossy().into_owned(),
        ])
    };
    let job = RenderJob::spawn_outputs(
        vec![render_command(&temp1), render_command(&temp2)],
        vec![
            (temp1.clone(), final1.clone()),
            (temp2.clone(), final2.clone()),
        ],
        Vec::new(),
        None,
        0.6,
        false,
    );
    let event = wait_for_event(&job);
    assert!(matches!(event, RenderEvent::Failed { .. }), "{event:?}");
    assert!(!final1.exists(), "first install must be rolled back");
    assert!(!temp1.exists());
    assert!(!temp2.exists());
}

#[test]
fn failed_replace_restores_the_previous_output() {
    if !ffmpeg_available() {
        eprintln!("skipping FFmpeg integration test: ffmpeg and ffprobe are required");
        return;
    }
    let dir = TestDir::new();
    let input = dir.path("restore-source.mp4");
    generate_video(&input, "320x180");
    let temp1 = dir.path("temp1.mp4");
    let temp2 = dir.path("temp2.mp4");
    let final1 = dir.path("final1.mp4");
    let final2 = dir.path("final2.mp4");
    fs::write(&final1, b"precious old output").expect("seed old output");
    fs::create_dir_all(&final2).expect("create blocking directory");

    let render_command = |temp: &Path| {
        command(vec![
            "ffmpeg".into(),
            "-hide_banner".into(),
            "-loglevel".into(),
            "error".into(),
            "-nostdin".into(),
            "-y".into(),
            "-i".into(),
            input.to_string_lossy().into_owned(),
            "-t".into(),
            "0.3".into(),
            "-c:v".into(),
            "libx264".into(),
            temp.to_string_lossy().into_owned(),
        ])
    };
    let job = RenderJob::spawn_outputs(
        vec![render_command(&temp1), render_command(&temp2)],
        vec![
            (temp1.clone(), final1.clone()),
            (temp2.clone(), final2.clone()),
        ],
        Vec::new(),
        None,
        0.6,
        true,
    );
    let event = wait_for_event(&job);
    assert!(matches!(event, RenderEvent::Failed { .. }), "{event:?}");
    assert_eq!(
        fs::read(&final1).ok(),
        Some(b"precious old output".to_vec()),
        "previous output must be restored, not lost"
    );
    let leftovers: Vec<_> = fs::read_dir(&dir.0)
        .expect("read dir")
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.contains("lazyframe-backup"))
        .collect();
    assert!(
        leftovers.is_empty(),
        "backup files left behind: {leftovers:?}"
    );
}
