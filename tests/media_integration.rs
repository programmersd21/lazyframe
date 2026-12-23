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
