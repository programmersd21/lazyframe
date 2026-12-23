// exact ffmpeg argv builder.
// i am not memorizing -filter_complex palette syntax every time i make a gif for a bug report,
// so this module owns every flag that leaves the crate.

use std::path::{Path, PathBuf};

use crate::ffmpeg::hwaccel::Capabilities;
use crate::ffmpeg::plan::{
    AudioCodec, AudioPlan, Container, EncodePlan, Encoder, Flip, RateControl, Rotation, Scale,
    VideoPlan,
};
use crate::timecode::format_ffmpeg;

/// one ffmpeg invocation produced by `build_commands`.
#[derive(Debug, Clone, PartialEq)]
pub struct FfmpegCommand {
    /// full argv including `"ffmpeg"` as element 0.
    pub argv: Vec<String>,
    /// short lowercase label shown in progress (e.g. `"pass 1/2"`).
    pub label: String,
    /// fraction of total render progress owned by this command (sums to 1.0).
    pub weight: f64,
    /// media duration this command should produce, in seconds. the runner divides
    /// progress out_time by this instead of one job-wide duration, which keeps
    /// multi-segment jobs honest (each part restarts its timestamps at zero).
    pub expected_duration_sec: f64,
}

/// concrete paths and trim bounds required to turn an `EncodePlan` into argv.
#[derive(Debug, Clone)]
pub struct RenderSpec<'a> {
    pub input: &'a Path,
    pub output: &'a Path,
    pub start_sec: f64,
    pub duration_sec: f64,
    pub source_pix_fmt: Option<&'a str>,
    pub passlog_prefix: Option<PathBuf>,
    pub caps: &'a Capabilities,
}

/// returns the platform null sink used by pass 1 of two-pass encodes.
pub fn null_device() -> &'static str {
    if cfg!(windows) { "NUL" } else { "/dev/null" }
}

/// builds one command for single-pass plans and two commands for two-pass plans.
pub fn build_commands(plan: &EncodePlan, spec: &RenderSpec<'_>) -> Vec<FfmpegCommand> {
    build_commands_with_audio_stream(plan, spec, 0)
}

/// builds commands using a zero-based audio stream ordinal while preserving `build_commands`'s
/// original public API and first-stream default.
pub fn build_commands_with_audio_stream(
    plan: &EncodePlan,
    spec: &RenderSpec<'_>,
    audio_stream: u32,
) -> Vec<FfmpegCommand> {
    let is_two_pass = matches!(
        plan.video,
        VideoPlan::Encode {
            rate: RateControl::TwoPass(_),
            ..
        }
    );

    if is_two_pass {
        let prefix = spec
            .passlog_prefix
            .as_ref()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|| "/tmp/lf2pass".to_string());
        let p1 = build_single(
            plan,
            spec,
            Some((1, &prefix)),
            0.5,
            "pass 1/2",
            audio_stream,
        );
        let p2 = build_single(
            plan,
            spec,
            Some((2, &prefix)),
            0.5,
            "pass 2/2",
            audio_stream,
        );
        vec![p1, p2]
    } else {
        vec![build_single(plan, spec, None, 1.0, "render", audio_stream)]
    }
}

fn build_single(
    plan: &EncodePlan,
    spec: &RenderSpec<'_>,
    pass: Option<(u8, &str)>,
    weight: f64,
    label: &str,
    audio_stream: u32,
) -> FfmpegCommand {
    let mut argv: Vec<String> = Vec::with_capacity(48);
    argv.push("ffmpeg".into());
    // hide the build banner so stderr stays readable in the tail viewer.
    argv.push("-hide_banner".into());
    argv.push("-nostdin".into());
    // overwrite our temp sibling path without prompting on stdin (which is null).
    argv.push("-y".into());

    // vaapi needs the render node opened before input/filter graph setup.
    if let VideoPlan::Encode {
        encoder: Encoder::H264Vaapi,
        ..
    } = &plan.video
    {
        let dev = spec
            .caps
            .vaapi_device
            .as_deref()
            .unwrap_or("/dev/dri/renderD128");
        argv.push("-vaapi_device".into());
        argv.push(dev.into());
    }

    // -ss before -i jumps to a keyframe instead of decoding a 2-hour lecture for a 4s clip.
    if spec.start_sec > 0.0005 {
        argv.push("-ss".into());
        argv.push(format_ffmpeg(spec.start_sec));
    }

    argv.push("-i".into());
    argv.push(spec.input.as_os_str().to_string_lossy().into_owned());

    // -t bounds the output duration relative to the seek point.
    argv.push("-t".into());
    argv.push(format_ffmpeg(spec.duration_sec.max(0.10)));

    // emit machine-readable progress lines on stdout and suppress noisy stderr stats.
    argv.push("-progress".into());
    argv.push("pipe:1".into());
    argv.push("-nostats".into());

    let is_pass1 = matches!(pass, Some((1, _)));

    // stream selection: v1 carries only the first video and optional first audio stream.
    if plan.video == VideoPlan::None {
        // drop video stream explicitly for audio-only containers.
        argv.push("-vn".into());
        argv.push("-map".into());
        argv.push(format!("0:a:{audio_stream}?"));
    } else if matches!(plan.video, VideoPlan::Gif { .. }) {
        argv.push("-map".into());
        argv.push("[gif]".into());
    } else {
        argv.push("-map".into());
        argv.push("0:v:0".into());
        if !is_pass1 {
            argv.push("-map".into());
            argv.push(format!("0:a:{audio_stream}?"));
        }
    }

    // subtitles are stream-copied only when the planner proved the container can hold them;
    // pass 1 writes to the null sink, so subtitle maps wait for the real pass.
    if !is_pass1 {
        for index in &plan.subtitles {
            argv.push("-map".into());
            argv.push(format!("0:{index}"));
        }
    }
    if plan.subtitles.is_empty() {
        argv.push("-sn".into());
    }
    argv.push("-dn".into());

    // nuke gps tags before posting phone clips; nobody on the internet needs porch coordinates.
    if plan.strip_metadata {
        argv.push("-map_metadata".into());
        argv.push("-1".into());
        argv.push("-map_chapters".into());
        argv.push("-1".into());
    }

    match &plan.video {
        VideoPlan::None => {}
        VideoPlan::Copy => {
            // copy compressed packets verbatim for near-instant lossless trims.
            argv.push("-c:v".into());
            argv.push("copy".into());
            // avoid negative timestamps after keyframe-aligned input seeks.
            argv.push("-avoid_negative_ts".into());
            argv.push("make_zero".into());
        }
        VideoPlan::Gif { width, crop, fps } => {
            let mut chain: Vec<String> = Vec::new();
            // transforms run first because crop coordinates are clamped in post-transform space.
            chain.extend(transform_filters(plan.rotation, plan.flip));
            if let Some(c) = crop {
                let c = c.even_aligned();
                chain.push(format!("crop={}:{}:{}:{}", c.w, c.h, c.x, c.y));
            }
            chain.push(format!("fps={fps}"));
            let w = width.unwrap_or(480);
            // lanczos keeps text and ui lines sharp when shrinking screen recordings.
            chain.push(format!("scale={w}:-1:flags=lanczos"));
            // split + palettegen/paletteuse gives clean gif colors instead of 256-color soup.
            let filter = format!(
                "[0:v]{},split[a][b];[a]palettegen=stats_mode=diff[p];[b][p]paletteuse=dither=bayer:bayer_scale=5[gif]",
                chain.join(",")
            );
            argv.push("-filter_complex".into());
            argv.push(filter);
            // loop forever so browsers and chat apps replay the gif.
            argv.push("-loop".into());
            argv.push("0".into());
        }
        VideoPlan::Encode {
            encoder,
            rate,
            crop,
            scale,
            fps,
        } => {
            let mut vf: Vec<String> = Vec::new();
            // rotation/flips before crop: the planner clamps crop in post-transform dimensions,
            // and ffmpeg would otherwise read old x/y against a rotated frame.
            vf.extend(transform_filters(plan.rotation, plan.flip));
            if let Some(c) = crop {
                let c = c.even_aligned();
                vf.push(format!("crop={}:{}:{}:{}", c.w, c.h, c.x, c.y));
            }
            if let Some(s) = scale {
                match s {
                    // -2 keeps the free axis even so yuv420p encoders never reject the frame.
                    Scale::Width(w) => vf.push(format!("scale={w}:-2")),
                    Scale::Height(h) => vf.push(format!("scale=-2:{h}")),
                    Scale::Exact(w, h) => vf.push(format!("scale={w}:{h}")),
                }
            }
            if let Some(f) = fps {
                vf.push(format!("fps={f}"));
            }
            if *encoder == Encoder::H264Vaapi {
                // vaapi hardware encoding expects nv12 frames uploaded to the gpu surface.
                vf.push("format=nv12".into());
                vf.push("hwupload".into());
            }
            if !vf.is_empty() {
                argv.push("-vf".into());
                argv.push(vf.join(","));
            }

            argv.push("-c:v".into());
            argv.push(encoder.ffmpeg_name().into());

            // 8-bit yuv420p keeps quicktime, discord, and browsers happy; preserve 10-bit for x265.
            let is_10bit = spec.source_pix_fmt.is_some_and(|p| p.contains("10"));
            if matches!(encoder, Encoder::X264 | Encoder::X265)
                && !(*encoder == Encoder::X265 && is_10bit)
            {
                argv.push("-pix_fmt".into());
                argv.push("yuv420p".into());
            }

            // encoder-specific speed/quality defaults.
            match encoder {
                Encoder::X264 | Encoder::X265 => {
                    argv.push("-preset".into());
                    argv.push("medium".into());
                }
                Encoder::Vp9 => {
                    // row-mt unlocks multi-threaded vp9 without killing compression.
                    argv.push("-row-mt".into());
                    argv.push("1".into());
                    argv.push("-deadline".into());
                    argv.push("good".into());
                    argv.push("-cpu-used".into());
                    argv.push("2".into());
                }
                Encoder::H264Nvenc => {
                    argv.push("-preset".into());
                    argv.push(spec.caps.nvenc_preset.clone());
                }
                Encoder::H264Qsv | Encoder::H264Vaapi | Encoder::H264Videotoolbox => {}
            }

            // quicktime refuses hevc in mp4 unless tagged hvc1.
            if *encoder == Encoder::X265 && plan.container == Container::Mp4 {
                argv.push("-tag:v".into());
                argv.push("hvc1".into());
            }

            match rate {
                RateControl::Crf(crf) => {
                    argv.push("-crf".into());
                    argv.push(crf.to_string());
                    // vp9 needs -b:v 0 to enter true constant-quality crf mode.
                    if *encoder == Encoder::Vp9 {
                        argv.push("-b:v".into());
                        argv.push("0".into());
                    }
                }
                RateControl::TargetBitrate(kbps) => {
                    let b = kbps.0;
                    let maxrate = ((b as f64) * 1.1).round() as u32;
                    let bufsize = b.saturating_mul(2);
                    argv.push("-b:v".into());
                    argv.push(format!("{b}k"));
                    argv.push("-maxrate".into());
                    argv.push(format!("{maxrate}k"));
                    argv.push("-bufsize".into());
                    argv.push(format!("{bufsize}k"));
                }
                RateControl::TwoPass(kbps) => {
                    argv.push("-b:v".into());
                    argv.push(format!("{}k", kbps.0));
                    if let Some((num, prefix)) = pass {
                        argv.push("-pass".into());
                        argv.push(num.to_string());
                        argv.push("-passlogfile".into());
                        argv.push(prefix.into());
                    }
                }
            }
        }
    }

    if is_pass1 {
        // pass 1 only gathers rate-control stats; skip audio and throw the muxed output away.
        argv.push("-an".into());
        argv.push("-f".into());
        argv.push("null".into());
        argv.push(null_device().into());
    } else {
        match &plan.audio {
            AudioPlan::None => {
                argv.push("-an".into());
            }
            AudioPlan::Copy => {
                argv.push("-c:a".into());
                argv.push("copy".into());
            }
            AudioPlan::Encode {
                codec,
                bitrate,
                gain_db,
                fade_in,
                fade_out,
                loudnorm,
            } => {
                let mut af: Vec<String> = Vec::new();
                if let Some(db) = gain_db {
                    af.push(format!("volume={db:.1}dB"));
                }
                if *loudnorm {
                    // single-pass dynamic loudnorm. measured two-pass would need a pre-analysis
                    // render; i would rather ship one honest pass than fake the numbers.
                    af.push("loudnorm=I=-16:TP=-1.5:LRA=11".into());
                }
                if let Some(d) = fade_in {
                    af.push(format!("afade=t=in:d={d:.3}"));
                }
                if let Some(d) = fade_out {
                    let st = (spec.duration_sec - d).max(0.0);
                    af.push(format!("afade=t=out:st={st:.3}:d={d:.3}"));
                }
                if !af.is_empty() {
                    argv.push("-af".into());
                    argv.push(af.join(","));
                }
                argv.push("-c:a".into());
                argv.push(codec.ffmpeg_name().into());
                // flac is lossless and ignores bitrate flags.
                if *codec != AudioCodec::Flac {
                    argv.push("-b:a".into());
                    argv.push(format!("{}k", bitrate.0));
                }
            }
        }

        if !plan.subtitles.is_empty() {
            argv.push("-c:s".into());
            argv.push("copy".into());
        }

        // faststart moves the moov atom to the front so web players start before downloading all bytes.
        if matches!(plan.container, Container::Mp4 | Container::Mov) {
            argv.push("-movflags".into());
            argv.push("+faststart".into());
        }

        argv.push(spec.output.to_string_lossy().into_owned());
    }

    FfmpegCommand {
        argv,
        label: label.to_string(),
        weight,
        expected_duration_sec: spec.duration_sec,
    }
}

/// rotation/flip filters in application order. transpose=1 is 90° clockwise and
/// transpose=2 is 90° counter-clockwise in ffmpeg's numbering, which i verified
/// against testsrc rotations rather than trusting the man page order.
fn transform_filters(rotation: Rotation, flip: Flip) -> Vec<String> {
    let mut filters = Vec::new();
    match rotation {
        Rotation::None => {}
        Rotation::Cw90 => filters.push("transpose=1".into()),
        Rotation::Ccw90 => filters.push("transpose=2".into()),
        // two flips compose to a half turn and avoid rotate=PI timing surprises in filters.
        Rotation::Rot180 => {
            filters.push("hflip".into());
            filters.push("vflip".into());
        }
    }
    match flip {
        Flip::None => {}
        Flip::Horizontal => filters.push("hflip".into()),
        Flip::Vertical => filters.push("vflip".into()),
        Flip::Both => {
            filters.push("hflip".into());
            filters.push("vflip".into());
        }
    }
    filters
}

/// builds the concat-demuxer command that joins already-rendered segment files.
/// segments were encoded with identical settings, so stream copy is safe here;
/// `-safe 0` is required because part paths are absolute and live outside the cwd.
pub fn build_concat_command(
    list_path: &Path,
    output: &Path,
    weight: f64,
) -> FfmpegCommand {
    let mut argv: Vec<String> = Vec::with_capacity(14);
    argv.push("ffmpeg".into());
    argv.push("-hide_banner".into());
    argv.push("-nostdin".into());
    argv.push("-y".into());
    argv.push("-progress".into());
    argv.push("pipe:1".into());
    argv.push("-nostats".into());
    argv.push("-f".into());
    argv.push("concat".into());
    argv.push("-safe".into());
    argv.push("0".into());
    argv.push("-i".into());
    argv.push(list_path.to_string_lossy().into_owned());
    argv.push("-c".into());
    argv.push("copy".into());
    argv.push("-avoid_negative_ts".into());
    argv.push("make_zero".into());
    argv.push(output.to_string_lossy().into_owned());
    FfmpegCommand {
        argv,
        label: "concat segments".into(),
        weight,
        expected_duration_sec: 0.0,
    }
}
