use std::path::Path;

use lazyframe::ffmpeg::args::{RenderSpec, build_commands};
use lazyframe::ffmpeg::hwaccel::Capabilities;
use lazyframe::ffmpeg::plan::{
    AudioPlan, Container, CropBox, Encoder, EncoderChoice, Scale, Settings, TimestampSec,
    VideoPlan, resolve_plan,
};
use lazyframe::ffmpeg::probe::MediaMeta;

fn sample_meta() -> MediaMeta {
    MediaMeta {
        duration_sec: 60.0,
        size_bytes: 50 * 1024 * 1024,
        width: 1920,
        height: 1080,
        fps: 30.0,
        vfr_or_unknown: false,
        rotation: 0,
        video_codec: Some("h264".into()),
        pix_fmt: Some("yuv420p".into()),
        video_bitrate_kbps: Some(6500),
        audio_codec: Some("aac".into()),
        sample_rate: Some(48000),
        channels: Some(2),
        audio_bitrate_kbps: Some(128),
        format_name: "mov,mp4".into(),
        streams: Vec::new(),
    }
}

fn base_settings() -> Settings {
    Settings {
        start: TimestampSec(10.0),
        end: TimestampSec(20.0),
        container: Container::Mp4,
        encoder: EncoderChoice::Auto,
        scale: None,
        fps: None,
        crop: None,
        target_mb: None,
        crf: None,
        audio_bitrate_kbps: 128,
        mute: false,
        gain_db: 0.0,
        fade_in: 0.0,
        fade_out: 0.0,
        strip_metadata: false,
        keyframe_snap: true,
        headroom: 0.03,
        gif_fps: 15,
        gif_width: 480,
        allow_floor_bitrate: false,
        segments: Vec::new(),
        segment_concat: false,
        trim_mode: lazyframe::ffmpeg::plan::TrimMode::Fast,
        rotation: lazyframe::ffmpeg::plan::Rotation::None,
        flip: lazyframe::ffmpeg::plan::Flip::None,
        keep_subtitles: true,
        loudnorm: false,
        aspect_mode: lazyframe::ffmpeg::plan::AspectMode::Fit,
    }
}

fn render_argv(settings: &Settings, meta: &MediaMeta) -> Vec<Vec<String>> {
    let caps = Capabilities::default();
    let plan = resolve_plan(settings, meta, &caps).expect("plan");
    let spec = RenderSpec {
        input: Path::new("in.mp4"),
        output: Path::new("out.mp4"),
        start_sec: settings.start.0,
        duration_sec: settings.duration_sec(),
        source_pix_fmt: meta.pix_fmt.as_deref(),
        passlog_prefix: Some("/tmp/lf-test".into()),
        caps: &caps,
    };
    build_commands(&plan, &spec)
        .into_iter()
        .map(|c| c.argv)
        .collect()
}

#[test]
fn stream_copy_is_default_when_no_edits() {
    let s = base_settings();
    let m = sample_meta();
    let plan = resolve_plan(&s, &m, &Capabilities::default()).expect("plan");
    assert!(plan.is_stream_copy());
    let cmds = render_argv(&s, &m);
    assert_eq!(cmds.len(), 1);
    assert!(cmds[0].windows(2).any(|w| w == ["-c:v", "copy"]));
    assert!(cmds[0].windows(2).any(|w| w == ["-c:a", "copy"]));
}

#[test]
fn selected_audio_stream_is_mapped_explicitly() {
    let settings = base_settings();
    let mut meta = sample_meta();
    meta.streams = vec![
        lazyframe::ffmpeg::probe::MediaStream {
            index: 0,
            kind: "audio".into(),
            codec: Some("aac".into()),
            language: None,
            title: None,
            default: true,
        },
        lazyframe::ffmpeg::probe::MediaStream {
            index: 1,
            kind: "audio".into(),
            codec: Some("aac".into()),
            language: None,
            title: None,
            default: false,
        },
    ];
    let plan = resolve_plan(&settings, &meta, &Capabilities::default()).expect("plan");
    let caps = Capabilities::default();
    let spec = RenderSpec {
        input: Path::new("in.mp4"),
        output: Path::new("out.mp4"),
        start_sec: 10.0,
        duration_sec: 10.0,
        source_pix_fmt: meta.pix_fmt.as_deref(),
        passlog_prefix: None,
        caps: &caps,
    };
    let commands = lazyframe::ffmpeg::args::build_commands_with_audio_stream(&plan, &spec, 1)
        .into_iter()
        .map(|command| command.argv)
        .collect::<Vec<_>>();
    assert!(
        commands[0]
            .windows(2)
            .any(|args| args == ["-map", "0:a:1?"])
    );
}

#[test]
fn mute_drops_audio_and_keeps_video_copy() {
    let mut s = base_settings();
    s.mute = true;
    let plan = resolve_plan(&s, &sample_meta(), &Capabilities::default()).expect("plan");
    assert_eq!(plan.video, VideoPlan::Copy);
    assert_eq!(plan.audio, AudioPlan::None);
    let cmds = render_argv(&s, &sample_meta());
    assert!(cmds[0].contains(&"-an".to_string()));
}

#[test]
fn gain_forces_audio_encode_while_keeping_video_copy() {
    let mut s = base_settings();
    s.gain_db = 3.0;
    let plan = resolve_plan(&s, &sample_meta(), &Capabilities::default()).expect("plan");
    assert_eq!(plan.video, VideoPlan::Copy);
    assert!(matches!(plan.audio, AudioPlan::Encode { .. }));
    let cmds = render_argv(&s, &sample_meta());
    assert!(cmds[0].iter().any(|t| t.contains("volume=3.0dB")));
}

#[test]
fn gif_uses_palettegen_and_ignores_target_size() {
    let mut s = base_settings();
    s.container = Container::Gif;
    s.target_mb = Some(5.0);
    s.crop = Some(CropBox {
        x: 1,
        y: 1,
        w: 401,
        h: 301,
    });
    let plan = resolve_plan(&s, &sample_meta(), &Capabilities::default()).expect("plan");
    assert_eq!(plan.audio, AudioPlan::None);
    assert!(
        plan.note
            .as_deref()
            .unwrap_or("")
            .contains("target size ignored")
    );
    let cmds = render_argv(&s, &sample_meta());
    assert_eq!(cmds.len(), 1);
    assert!(cmds[0].iter().any(|t| t.contains("palettegen")));
    assert!(cmds[0].iter().any(|t| t == "[gif]"));
    assert!(
        cmds[0]
            .iter()
            .any(|t| t.contains("paletteuse") && t.ends_with("[gif]"))
    );
    assert!(cmds[0].iter().any(|t| t.contains("crop=400:300:0:0")));
}

#[test]
fn two_pass_x264_produces_two_commands() {
    let mut s = base_settings();
    s.target_mb = Some(9.5);
    let cmds = render_argv(&s, &sample_meta());
    assert_eq!(cmds.len(), 2);
    assert!(cmds[0].windows(2).any(|w| w == ["-pass", "1"]));
    assert!(cmds[0].contains(&"-an".to_string()));
    assert!(cmds[1].windows(2).any(|w| w == ["-pass", "2"]));
}

#[test]
fn x265_in_mp4_adds_hvc1_tag() {
    let mut s = base_settings();
    s.encoder = EncoderChoice::Specific(Encoder::X265);
    let cmds = render_argv(&s, &sample_meta());
    assert!(cmds[0].windows(2).any(|w| w == ["-tag:v", "hvc1"]));
}

#[test]
fn webm_forces_vp9_and_opus() {
    let mut s = base_settings();
    s.container = Container::Webm;
    s.encoder = EncoderChoice::Specific(Encoder::X264);
    let plan = resolve_plan(&s, &sample_meta(), &Capabilities::default()).expect("plan");
    assert!(matches!(
        plan.video,
        VideoPlan::Encode {
            encoder: Encoder::Vp9,
            ..
        }
    ));
    let cmds = render_argv(&s, &sample_meta());
    assert!(cmds[0].windows(2).any(|w| w == ["-c:v", "libvpx-vp9"]));
    assert!(cmds[0].windows(2).any(|w| w == ["-c:a", "libopus"]));
}

#[test]
fn audio_only_flac_drops_video_and_bitrate() {
    let mut s = base_settings();
    s.container = Container::Flac;
    let plan = resolve_plan(&s, &sample_meta(), &Capabilities::default()).expect("plan");
    assert_eq!(plan.video, VideoPlan::None);
    let cmds = render_argv(&s, &sample_meta());
    assert!(cmds[0].contains(&"-vn".to_string()));
    assert!(cmds[0].windows(2).any(|w| w == ["-c:a", "flac"]));
    assert!(!cmds[0].contains(&"-b:a".to_string()));
}

#[test]
fn strip_metadata_adds_map_metadata_flags() {
    let mut s = base_settings();
    s.strip_metadata = true;
    s.scale = Some(Scale::Height(720));
    let cmds = render_argv(&s, &sample_meta());
    assert!(cmds[0].windows(2).any(|w| w == ["-map_metadata", "-1"]));
    assert!(cmds[0].windows(2).any(|w| w == ["-map_chapters", "-1"]));
}

#[test]
fn command_paths_remain_single_arguments_with_unicode_and_spaces() {
    let mut s = base_settings();
    s.encoder = EncoderChoice::Specific(Encoder::X264);
    s.scale = Some(Scale::Width(640));
    let caps = Capabilities::default();
    let plan = resolve_plan(&s, &sample_meta(), &caps).expect("plan");
    let input = Path::new("/tmp/მნიშვნელოვანი clip (final).mp4");
    let output = Path::new("/tmp/გამოტანა clip.mp4");
    let spec = RenderSpec {
        input,
        output,
        start_sec: s.start.0,
        duration_sec: s.duration_sec(),
        source_pix_fmt: Some("yuv420p"),
        passlog_prefix: None,
        caps: &caps,
    };
    let commands = build_commands(&plan, &spec);
    let argv = &commands[0].argv;
    assert!(argv.contains(&input.to_string_lossy().into_owned()));
    assert!(argv.contains(&output.to_string_lossy().into_owned()));
    assert!(argv.contains(&"-nostdin".to_string()));
}

#[test]
fn invalid_non_finite_settings_are_rejected() {
    let mut settings = base_settings();
    settings.target_mb = Some(f64::INFINITY);
    assert!(resolve_plan(&settings, &sample_meta(), &Capabilities::default()).is_err());

    settings.target_mb = None;
    settings.headroom = f64::NAN;
    assert!(resolve_plan(&settings, &sample_meta(), &Capabilities::default()).is_err());
}

#[test]
fn vaapi_adds_device_and_hwupload() {
    let mut s = base_settings();
    s.encoder = EncoderChoice::Specific(Encoder::H264Vaapi);
    let cmds = render_argv(&s, &sample_meta());
    assert!(cmds[0].contains(&"-vaapi_device".to_string()));
    assert!(cmds[0].iter().any(|t| t.contains("hwupload")));
}

#[test]
fn accurate_trim_forces_video_and_audio_encode() {
    use lazyframe::ffmpeg::plan::{AudioPlan, TrimMode, VideoPlan};
    let mut s = base_settings();
    s.trim_mode = TrimMode::Accurate;
    let plan = resolve_plan(&s, &sample_meta(), &Capabilities::default()).expect("plan");
    assert!(matches!(plan.video, VideoPlan::Encode { .. }));
    assert!(matches!(plan.audio, AudioPlan::Encode { .. }));
    assert_eq!(plan.trim_mode, TrimMode::Accurate);
    let cmds = render_argv(&s, &sample_meta());
    assert!(cmds[0].windows(2).any(|w| w == ["-c:v", "libx264"]));
}

#[test]
fn rotation_and_flip_force_encode_and_emit_filters() {
    use lazyframe::ffmpeg::plan::{Flip, Rotation, VideoPlan};
    let mut s = base_settings();
    s.rotation = Rotation::Cw90;
    s.flip = Flip::Horizontal;
    let plan = resolve_plan(&s, &sample_meta(), &Capabilities::default()).expect("plan");
    assert!(matches!(plan.video, VideoPlan::Encode { .. }));
    assert_eq!(plan.rotation, Rotation::Cw90);
    let cmds = render_argv(&s, &sample_meta());
    let vf = cmds[0]
        .windows(2)
        .find(|w| w[0] == "-vf")
        .map(|w| w[1].clone())
        .expect("-vf");
    assert!(vf.starts_with("transpose=1,hflip"), "{vf}");
}

#[test]
fn subtitle_passthrough_maps_compatible_and_notes_dropped() {
    use lazyframe::ffmpeg::probe::MediaStream;
    let mut meta = sample_meta();
    meta.streams = vec![
        MediaStream {
            index: 2,
            kind: "subtitle".into(),
            codec: Some("mov_text".into()),
            language: Some("eng".into()),
            title: None,
            default: true,
        },
        MediaStream {
            index: 3,
            kind: "subtitle".into(),
            codec: Some("hdmv_pgs_subtitle".into()),
            language: Some("jpn".into()),
            title: None,
            default: false,
        },
    ];
    let s = base_settings();
    let plan = resolve_plan(&s, &meta, &Capabilities::default()).expect("plan");
    assert_eq!(plan.subtitles, vec![2]);
    assert!(
        plan.note
            .as_deref()
            .unwrap_or("")
            .contains("subtitle stream(s) dropped"),
        "{:?}",
        plan.note
    );
    let cmds = render_argv(&s, &meta);
    assert!(cmds[0].windows(2).any(|w| w == ["-map", "0:2"]));
    assert!(cmds[0].windows(2).any(|w| w == ["-c:s", "copy"]));
    assert!(!cmds[0].contains(&"-sn".to_string()));
}

#[test]
fn loudnorm_forces_audio_encode_and_filter() {
    use lazyframe::ffmpeg::plan::AudioPlan;
    let mut s = base_settings();
    s.loudnorm = true;
    let plan = resolve_plan(&s, &sample_meta(), &Capabilities::default()).expect("plan");
    assert!(matches!(
        plan.audio,
        AudioPlan::Encode { loudnorm: true, .. }
    ));
    let cmds = render_argv(&s, &sample_meta());
    assert!(cmds[0].iter().any(|t| t.contains("loudnorm=I=-16")));
}

#[test]
fn time_range_validation_and_overlap_rules() {
    use lazyframe::ffmpeg::plan::TimeRange;
    let a = TimeRange::new(1.0, 2.5).expect("range");
    assert_eq!(a.duration_sec(), 1.5);
    assert!(a.validate(10.0).is_ok());
    assert!(TimeRange::new(2.5, 2.5).is_none());
    assert!(TimeRange::new(-1.0, 2.0).is_none());
    assert!(
        TimeRange::new(9.0, 11.0)
            .expect("range")
            .validate(10.0)
            .is_err()
    );
    let touching = TimeRange::new(2.5, 4.0).expect("range");
    assert!(!a.overlaps(touching));
    let inside = TimeRange::new(2.0, 3.0).expect("range");
    assert!(a.overlaps(inside));
}

#[test]
fn exact_scale_never_stretches_fit_pads_and_fill_crops() {
    use lazyframe::ffmpeg::plan::AspectMode;

    let mut s = base_settings();
    s.scale = Some(Scale::Exact(1080, 1920));
    s.aspect_mode = AspectMode::Fit;
    let plan = resolve_plan(&s, &sample_meta(), &Capabilities::default()).expect("plan");
    // landscape source into a vertical box: the mismatch is explained up front.
    assert!(
        plan.note.as_deref().unwrap_or("").contains("aspect")
            && plan.note.as_deref().unwrap_or("").contains("(bars)"),
        "{:?}",
        plan.note
    );
    let cmds = render_argv(&s, &sample_meta());
    let vf = cmds[0]
        .windows(2)
        .find(|w| w[0] == "-vf")
        .map(|w| w[1].clone())
        .expect("-vf");
    assert!(vf.contains("force_original_aspect_ratio=decrease"), "{vf}");
    assert!(vf.contains("pad=1080:1920"), "{vf}");
    assert!(!vf.contains("force_original_aspect_ratio=increase"), "{vf}");

    s.aspect_mode = AspectMode::Fill;
    let plan = resolve_plan(&s, &sample_meta(), &Capabilities::default()).expect("plan");
    assert!(plan.note.as_deref().unwrap_or("").contains("(crop)"));
    let cmds = render_argv(&s, &sample_meta());
    let vf = cmds[0]
        .windows(2)
        .find(|w| w[0] == "-vf")
        .map(|w| w[1].clone())
        .expect("-vf");
    assert!(vf.contains("force_original_aspect_ratio=increase"), "{vf}");
    assert!(vf.contains("crop=1080:1920"), "{vf}");

    // a target bigger than the source warns about upscaling, never silently.
    s.scale = Some(Scale::Exact(3840, 2160));
    s.aspect_mode = AspectMode::Fit;
    let plan = resolve_plan(&s, &sample_meta(), &Capabilities::default()).expect("plan");
    assert!(
        plan.note
            .as_deref()
            .unwrap_or("")
            .contains("upscales beyond source"),
        "{:?}",
        plan.note
    );
}

#[test]
fn export_profiles_apply_their_aspect_policy() {
    use lazyframe::profile::ExportProfile;

    let shorts = ExportProfile::builtins()
        .into_iter()
        .find(|p| p.name == "youtube shorts")
        .expect("shorts profile");
    let mut settings = base_settings();
    shorts.apply_to(&mut settings, 1920, 1080);
    assert_eq!(settings.scale, Some(Scale::Exact(1080, 1920)));
    assert_eq!(
        settings.aspect_mode,
        lazyframe::ffmpeg::plan::AspectMode::Fill
    );
}
