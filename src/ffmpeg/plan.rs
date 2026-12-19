// domain model and pure encode planner.
// i keep resolve_plan completely free of io so every copy vs re-encode decision is unit testable.

use crate::error::PlanError;
use crate::ffmpeg::bitrate::{MIN_VIDEO_KBPS, target_video_bitrate};
use crate::ffmpeg::hwaccel::Capabilities;
use crate::ffmpeg::probe::MediaMeta;

/// always seconds, never milliseconds.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct TimestampSec(pub f64);

/// video or audio bitrate in kilobits per second.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct BitrateKbps(pub u32);

/// crop rectangle in displayed source pixel space (after rotation is applied).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CropBox {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

impl CropBox {
    /// ffmpeg dies if odd dimensions sneak into yuv420p, so i round down to even values.
    pub fn even_aligned(self) -> Self {
        Self {
            x: self.x & !1,
            y: self.y & !1,
            // minimum 2 so a degenerate box cannot produce a zero-width crop filter error.
            w: (self.w & !1).max(2),
            h: (self.h & !1).max(2),
        }
    }

    /// clamps the box inside source dimensions and aligns it to even pixels.
    pub fn clamped_to(self, src_w: u32, src_h: u32) -> Self {
        let max_w = src_w.max(2);
        let max_h = src_h.max(2);
        let w = self.w.clamp(2, max_w);
        let h = self.h.clamp(2, max_h);
        let x = self.x.min(max_w.saturating_sub(w));
        let y = self.y.min(max_h.saturating_sub(h));
        Self { x, y, w, h }.even_aligned()
    }
}

/// output container formats supported by lazyframe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Container {
    Mp4,
    Mkv,
    Webm,
    Mov,
    Gif,
    Mp3,
    Flac,
    Opus,
    M4a,
}

impl Container {
    /// all containers in cycle order for the settings pane.
    pub const ALL: [Container; 9] = [
        Container::Mp4,
        Container::Mkv,
        Container::Webm,
        Container::Mov,
        Container::Gif,
        Container::Mp3,
        Container::Flac,
        Container::Opus,
        Container::M4a,
    ];

    /// lowercase display label and file extension.
    pub fn as_str(self) -> &'static str {
        match self {
            Container::Mp4 => "mp4",
            Container::Mkv => "mkv",
            Container::Webm => "webm",
            Container::Mov => "mov",
            Container::Gif => "gif",
            Container::Mp3 => "mp3",
            Container::Flac => "flac",
            Container::Opus => "opus",
            Container::M4a => "m4a",
        }
    }

    /// parses a lowercase container name from config.
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim() {
            "mp4" => Some(Container::Mp4),
            "mkv" => Some(Container::Mkv),
            "webm" => Some(Container::Webm),
            "mov" => Some(Container::Mov),
            "gif" => Some(Container::Gif),
            "mp3" => Some(Container::Mp3),
            "flac" => Some(Container::Flac),
            "opus" => Some(Container::Opus),
            "m4a" => Some(Container::M4a),
            _ => None,
        }
    }

    /// true for containers that strip video and emit only audio.
    pub fn is_audio_only(self) -> bool {
        matches!(
            self,
            Container::Mp3 | Container::Flac | Container::Opus | Container::M4a
        )
    }

    /// whether this container accepts the source video codec without re-encoding.
    pub fn accepts_video_codec(self, codec: &str) -> bool {
        match self {
            Container::Mp4 | Container::Mov => {
                matches!(codec, "h264" | "hevc" | "h265" | "av1")
            }
            Container::Webm => matches!(codec, "vp8" | "vp9" | "av1"),
            Container::Mkv => true,
            Container::Gif
            | Container::Mp3
            | Container::Flac
            | Container::Opus
            | Container::M4a => false,
        }
    }

    /// default software encoder when re-encoding into this container.
    pub fn default_encoder(self) -> Encoder {
        match self {
            Container::Webm => Encoder::Vp9,
            _ => Encoder::X264,
        }
    }

    /// default audio codec for this container.
    pub fn default_audio_codec(self) -> AudioCodec {
        match self {
            Container::Webm | Container::Opus => AudioCodec::Opus,
            Container::Mp3 => AudioCodec::Mp3,
            Container::Flac => AudioCodec::Flac,
            Container::Mp4 | Container::Mov | Container::Mkv | Container::M4a | Container::Gif => {
                AudioCodec::Aac
            }
        }
    }
}

/// concrete video encoder chosen for encoding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Encoder {
    X264,
    X265,
    Vp9,
    H264Nvenc,
    H264Qsv,
    H264Vaapi,
    H264Videotoolbox,
}

impl Encoder {
    /// ffmpeg `-c:v` encoder name.
    pub fn ffmpeg_name(self) -> &'static str {
        match self {
            Encoder::X264 => "libx264",
            Encoder::X265 => "libx265",
            Encoder::Vp9 => "libvpx-vp9",
            Encoder::H264Nvenc => "h264_nvenc",
            Encoder::H264Qsv => "h264_qsv",
            Encoder::H264Vaapi => "h264_vaapi",
            Encoder::H264Videotoolbox => "h264_videotoolbox",
        }
    }

    /// short lowercase label shown in the settings pane.
    pub fn label(self) -> &'static str {
        match self {
            Encoder::X264 => "x264",
            Encoder::X265 => "x265",
            Encoder::Vp9 => "vp9",
            Encoder::H264Nvenc => "h264 nvenc",
            Encoder::H264Qsv => "h264 qsv",
            Encoder::H264Vaapi => "h264 vaapi",
            Encoder::H264Videotoolbox => "h264 vt",
        }
    }

    /// true for hardware encoders where two-pass is skipped in favor of single-pass target bitrate.
    pub fn is_hardware(self) -> bool {
        matches!(
            self,
            Encoder::H264Nvenc | Encoder::H264Qsv | Encoder::H264Vaapi | Encoder::H264Videotoolbox
        )
    }

    /// default crf when the user has not overridden quality.
    pub fn default_crf(self) -> u8 {
        match self {
            Encoder::X264 => 23,
            Encoder::X265 => 28,
            Encoder::Vp9 => 32,
            _ => 23,
        }
    }
}

/// user-editable encoder selection in settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EncoderChoice {
    Auto,
    Copy,
    Specific(Encoder),
}

impl EncoderChoice {
    /// lowercase label for the settings pane.
    pub fn label(self) -> &'static str {
        match self {
            EncoderChoice::Auto => "auto",
            EncoderChoice::Copy => "copy",
            EncoderChoice::Specific(e) => e.label(),
        }
    }

    /// parses an encoder choice from config.
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim() {
            "auto" => Some(EncoderChoice::Auto),
            "copy" => Some(EncoderChoice::Copy),
            "x264" | "libx264" => Some(EncoderChoice::Specific(Encoder::X264)),
            "x265" | "libx265" => Some(EncoderChoice::Specific(Encoder::X265)),
            "vp9" | "libvpx-vp9" => Some(EncoderChoice::Specific(Encoder::Vp9)),
            "nvenc" | "h264_nvenc" => Some(EncoderChoice::Specific(Encoder::H264Nvenc)),
            "qsv" | "h264_qsv" => Some(EncoderChoice::Specific(Encoder::H264Qsv)),
            "vaapi" | "h264_vaapi" => Some(EncoderChoice::Specific(Encoder::H264Vaapi)),
            "videotoolbox" | "h264_videotoolbox" => {
                Some(EncoderChoice::Specific(Encoder::H264Videotoolbox))
            }
            _ => None,
        }
    }
}

/// rate control strategy for video encoding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RateControl {
    Crf(u8),
    TargetBitrate(BitrateKbps),
    TwoPass(BitrateKbps),
}

/// output scale constraint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scale {
    /// fix width, let ffmpeg pick an even height (`-2`).
    Width(u32),
    /// fix height, let ffmpeg pick an even width (`-2`).
    Height(u32),
    /// exact width and height.
    Exact(u32, u32),
}

/// audio codec for re-encoding audio.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioCodec {
    Aac,
    Opus,
    Mp3,
    Flac,
}

impl AudioCodec {
    /// ffmpeg `-c:a` codec name.
    pub fn ffmpeg_name(self) -> &'static str {
        match self {
            AudioCodec::Aac => "aac",
            AudioCodec::Opus => "libopus",
            AudioCodec::Mp3 => "libmp3lame",
            AudioCodec::Flac => "flac",
        }
    }

    /// short lowercase label.
    pub fn label(self) -> &'static str {
        match self {
            AudioCodec::Aac => "aac",
            AudioCodec::Opus => "opus",
            AudioCodec::Mp3 => "mp3",
            AudioCodec::Flac => "flac",
        }
    }
}

/// resolved video plan.
#[derive(Debug, Clone, PartialEq)]
pub enum VideoPlan {
    None,
    Copy,
    Gif {
        width: Option<u32>,
        crop: Option<CropBox>,
        fps: u32,
    },
    Encode {
        encoder: Encoder,
        rate: RateControl,
        crop: Option<CropBox>,
        scale: Option<Scale>,
        fps: Option<u32>,
    },
}

/// resolved audio plan.
#[derive(Debug, Clone, PartialEq)]
pub enum AudioPlan {
    None,
    Copy,
    Encode {
        codec: AudioCodec,
        bitrate: BitrateKbps,
        gain_db: Option<f32>,
        fade_in: Option<f64>,
        fade_out: Option<f64>,
    },
}

/// complete resolved encode plan produced by `resolve_plan`.
#[derive(Debug, Clone, PartialEq)]
pub struct EncodePlan {
    pub container: Container,
    pub video: VideoPlan,
    pub audio: AudioPlan,
    pub strip_metadata: bool,
    /// optional human-readable note when the planner had to auto-correct a setting.
    pub note: Option<String>,
    /// true when a target size was capped to the source video bitrate.
    pub capped_to_source: bool,
}

impl EncodePlan {
    /// true when no video or audio re-encoding will happen.
    pub fn is_stream_copy(&self) -> bool {
        matches!(self.video, VideoPlan::Copy)
            && matches!(self.audio, AudioPlan::Copy | AudioPlan::None)
    }

    /// short mode token used by the `{mode}` output template.
    pub fn mode_token(&self) -> &'static str {
        if self.container.is_audio_only() {
            "audio"
        } else if matches!(self.video, VideoPlan::Gif { .. }) {
            "gif"
        } else if self.is_stream_copy() {
            "cut"
        } else {
            "enc"
        }
    }
}

/// user-editable settings snapshot. `Clone + PartialEq` so undo is just a stack push.
#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    pub start: TimestampSec,
    pub end: TimestampSec,
    pub container: Container,
    pub encoder: EncoderChoice,
    pub scale: Option<Scale>,
    pub fps: Option<u32>,
    pub crop: Option<CropBox>,
    pub target_mb: Option<f64>,
    pub crf: Option<u8>,
    pub audio_bitrate_kbps: u32,
    pub mute: bool,
    pub gain_db: f32,
    pub fade_in: f64,
    pub fade_out: f64,
    pub strip_metadata: bool,
    pub keyframe_snap: bool,
    pub headroom: f64,
    pub gif_fps: u32,
    pub gif_width: u32,
    /// set after user confirms rendering at the floor bitrate on a TargetTooSmall warning.
    pub allow_floor_bitrate: bool,
}

impl Settings {
    /// clamps duration above 0.10s so a fat-fingered trim cannot divide ffmpeg into orbit.
    pub fn duration_sec(&self) -> f64 {
        (self.end.0 - self.start.0).max(0.10)
    }
}

/// pure planner: the single place that decides copy versus re-encode.
pub fn resolve_plan(
    settings: &Settings,
    meta: &MediaMeta,
    _caps: &Capabilities,
) -> Result<EncodePlan, PlanError> {
    if !settings.start.0.is_finite()
        || !settings.end.0.is_finite()
        || settings.end.0 <= settings.start.0
        || !settings.duration_sec().is_finite()
        || !settings.headroom.is_finite()
        || !settings.gain_db.is_finite()
        || !settings.fade_in.is_finite()
        || !settings.fade_out.is_finite()
        || settings.target_mb.is_some_and(|value| !value.is_finite())
    {
        return Err(PlanError::InvalidDuration);
    }

    let mut note: Option<String> = None;
    let mut capped_to_source = false;

    // audio-only containers always drop video.
    if settings.container.is_audio_only() {
        let audio = resolve_audio(settings, meta, settings.container, &mut note);
        return Ok(EncodePlan {
            container: settings.container,
            video: VideoPlan::None,
            audio,
            strip_metadata: settings.strip_metadata,
            note,
            capped_to_source,
        });
    }

    // gif always drops audio and ignores target size.
    if settings.container == Container::Gif {
        if settings.target_mb.is_some() {
            note = Some("target size ignored for gif".to_string());
        }
        let width = match settings.scale {
            Some(Scale::Width(w)) | Some(Scale::Exact(w, _)) => Some(w),
            Some(Scale::Height(_)) => Some(settings.gif_width),
            None => Some(meta.width.min(settings.gif_width).max(2)),
        };
        let fps = settings.fps.unwrap_or(settings.gif_fps).max(1);
        let crop = settings.crop.map(|c| c.clamped_to(meta.width, meta.height));
        return Ok(EncodePlan {
            container: Container::Gif,
            video: VideoPlan::Gif { width, crop, fps },
            audio: AudioPlan::None,
            strip_metadata: settings.strip_metadata,
            note,
            capped_to_source,
        });
    }

    let wants_copy = matches!(settings.encoder, EncoderChoice::Auto | EncoderChoice::Copy);
    let no_video_edits = settings.crop.is_none()
        && settings.scale.is_none()
        && settings.fps.is_none()
        && settings.target_mb.is_none();

    let src_vcodec = meta.video_codec.as_deref().unwrap_or("");
    let muxable = !src_vcodec.is_empty() && settings.container.accepts_video_codec(src_vcodec);

    let audio = resolve_audio(settings, meta, settings.container, &mut note);

    let video = if meta.video_codec.is_none() {
        VideoPlan::None
    } else if wants_copy && no_video_edits && muxable {
        VideoPlan::Copy
    } else {
        let mut encoder = match settings.encoder {
            EncoderChoice::Auto | EncoderChoice::Copy => settings.container.default_encoder(),
            EncoderChoice::Specific(e) => e,
        };

        // enforce container and video encoder compatibility.
        if settings.container == Container::Webm && encoder != Encoder::Vp9 {
            encoder = Encoder::Vp9;
            note = Some("webm requires vp9".to_string());
        } else if matches!(settings.container, Container::Mp4 | Container::Mov)
            && encoder == Encoder::Vp9
        {
            encoder = Encoder::X264;
            note = Some("mp4/mov uses x264 instead of vp9".to_string());
        }

        if wants_copy && no_video_edits && !muxable {
            note = Some(format!(
                "{} cannot copy {}, re-encoding",
                settings.container.as_str(),
                if src_vcodec.is_empty() {
                    "source"
                } else {
                    src_vcodec
                }
            ));
        }

        let rate = if let Some(target_mb) = settings.target_mb {
            let audio_kbps = match &audio {
                AudioPlan::None => 0,
                AudioPlan::Copy => meta.audio_bitrate_kbps.unwrap_or(128),
                AudioPlan::Encode { codec, bitrate, .. } => {
                    if *codec == AudioCodec::Flac {
                        800
                    } else {
                        bitrate.0
                    }
                }
            };
            let calc = match target_video_bitrate(
                target_mb,
                settings.duration_sec(),
                audio_kbps,
                settings.headroom,
                meta.video_bitrate_kbps,
            ) {
                Ok(c) => c,
                Err(PlanError::TargetTooSmall { min_mb }) if settings.allow_floor_bitrate => {
                    note = Some(format!(
                        "clamped to {MIN_VIDEO_KBPS}kbps floor (min ~{min_mb:.1} mb)"
                    ));
                    crate::ffmpeg::bitrate::BitrateCalc {
                        video_kbps: BitrateKbps(MIN_VIDEO_KBPS),
                        capped_to_source: false,
                    }
                }
                Err(e) => return Err(e),
            };
            if calc.capped_to_source {
                capped_to_source = true;
                note = Some("capped at source bitrate".to_string());
            }
            if encoder.is_hardware() {
                RateControl::TargetBitrate(calc.video_kbps)
            } else {
                RateControl::TwoPass(calc.video_kbps)
            }
        } else {
            let crf = settings.crf.unwrap_or_else(|| encoder.default_crf());
            RateControl::Crf(crf)
        };

        let crop = settings.crop.map(|c| c.clamped_to(meta.width, meta.height));
        VideoPlan::Encode {
            encoder,
            rate,
            crop,
            scale: settings.scale,
            fps: settings.fps,
        }
    };

    Ok(EncodePlan {
        container: settings.container,
        video,
        audio,
        strip_metadata: settings.strip_metadata,
        note,
        capped_to_source,
    })
}

fn resolve_audio(
    settings: &Settings,
    meta: &MediaMeta,
    container: Container,
    _note: &mut Option<String>,
) -> AudioPlan {
    if settings.mute || meta.audio_codec.is_none() {
        return AudioPlan::None;
    }

    let has_gain = settings.gain_db.abs() > 0.01;
    let has_fade_in = settings.fade_in > 0.01;
    let has_fade_out = settings.fade_out > 0.01;
    let needs_filter = has_gain || has_fade_in || has_fade_out;

    let src_acodec = meta.audio_codec.as_deref().unwrap_or("");
    let target_codec = container.default_audio_codec();
    let codec_compatible = match container {
        Container::Mp4 | Container::Mov | Container::M4a => src_acodec == "aac",
        Container::Webm | Container::Opus => src_acodec == "opus",
        Container::Mp3 => src_acodec == "mp3",
        Container::Flac => src_acodec == "flac",
        Container::Mkv => true,
        Container::Gif => false,
    };

    if !container.is_audio_only() && !needs_filter && codec_compatible {
        return AudioPlan::Copy;
    }

    AudioPlan::Encode {
        codec: target_codec,
        bitrate: BitrateKbps(settings.audio_bitrate_kbps),
        gain_db: has_gain.then_some(settings.gain_db),
        fade_in: has_fade_in.then_some(settings.fade_in),
        fade_out: has_fade_out.then_some(settings.fade_out),
    }
}
