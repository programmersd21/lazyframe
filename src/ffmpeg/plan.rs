// domain model and pure encode planner.
// i keep resolve_plan completely free of io so every copy vs re-encode decision is unit testable.

use serde::{Deserialize, Serialize};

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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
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

/// one saved trim range for multi-segment export, stored as integer milliseconds
/// so adding durations up never accumulates float error across a long segment list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimeRange {
    pub start_ms: u64,
    pub end_ms: u64,
}

impl TimeRange {
    /// shortest segment i allow. shorter than this and ffmpeg progress parsing gets silly.
    pub const MIN_MS: u64 = 100;

    /// builds a range from second timestamps, rounding to the nearest millisecond.
    pub fn new(start_sec: f64, end_sec: f64) -> Option<Self> {
        if !start_sec.is_finite() || !end_sec.is_finite() || start_sec < 0.0 || end_sec < 0.0 {
            return None;
        }
        let start_ms = (start_sec * 1000.0).round() as u64;
        let end_ms = (end_sec * 1000.0).round() as u64;
        let range = Self { start_ms, end_ms };
        range.is_valid().then_some(range)
    }

    /// true when the range is non-empty and at least `MIN_MS` long.
    pub fn is_valid(self) -> bool {
        self.end_ms > self.start_ms && self.end_ms - self.start_ms >= Self::MIN_MS
    }

    /// rejects ranges that escape the source or are too short to render.
    pub fn validate(self, source_duration_sec: f64) -> Result<(), PlanError> {
        if !self.is_valid() || !source_duration_sec.is_finite() || source_duration_sec <= 0.0 {
            return Err(PlanError::InvalidDuration);
        }
        let source_ms = (source_duration_sec * 1000.0).round() as u64;
        // i allow the end to round up to the exact source length, anything past it is a bug.
        if self.end_ms > source_ms {
            return Err(PlanError::InvalidDuration);
        }
        Ok(())
    }

    /// start in seconds for ffmpeg `-ss` and the timeline.
    pub fn start_sec(self) -> f64 {
        self.start_ms as f64 / 1000.0
    }

    /// end in seconds; the exclusive out-point of the range.
    pub fn end_sec(self) -> f64 {
        self.end_ms as f64 / 1000.0
    }

    /// duration in seconds, exact to the millisecond.
    pub fn duration_sec(self) -> f64 {
        (self.end_ms - self.start_ms) as f64 / 1000.0
    }

    /// true when the two ranges share any time. touching endpoints (end == start) are fine,
    /// adjacent segments should concatenate cleanly without a gap or a double frame.
    pub fn overlaps(self, other: Self) -> bool {
        self.start_ms < other.end_ms && other.start_ms < self.end_ms
    }
}

/// start/end pair derived from the primary trim points in `Settings`.
pub fn primary_range(settings: &Settings) -> Option<TimeRange> {
    TimeRange::new(settings.start.0, settings.end.0)
}

/// effective export ranges: the saved segment list when the user built one,
/// otherwise the single primary trim. segments stay in user order so reorder
/// keys mean something; overlap is rejected at edit time, not silently merged here.
pub fn effective_ranges(settings: &Settings) -> Vec<TimeRange> {
    if settings.segments.is_empty() {
        primary_range(settings).map(|r| vec![r]).unwrap_or_default()
    } else {
        settings.segments.clone()
    }
}

/// how trims get cut. fast keeps stream copy when possible; accurate always re-encodes
/// so the out-point lands on the requested frame instead of the nearest keyframe.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TrimMode {
    Fast,
    Accurate,
}

impl TrimMode {
    /// next mode for the settings row cycle.
    pub fn next(self) -> Self {
        match self {
            TrimMode::Fast => TrimMode::Accurate,
            TrimMode::Accurate => TrimMode::Fast,
        }
    }

    /// lowercase label for the settings pane and config.
    pub fn label(self) -> &'static str {
        match self {
            TrimMode::Fast => "fast",
            TrimMode::Accurate => "accurate",
        }
    }

    /// parses a trim mode name from config or a typed settings value.
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim() {
            "fast" | "copy" => Some(TrimMode::Fast),
            "accurate" | "frame" => Some(TrimMode::Accurate),
            _ => None,
        }
    }
}

/// what happens when the target box (Scale::Exact) does not match the source aspect.
/// there is deliberately no stretch option: distorting footage silently is never right,
/// so the only choices are letterboxing or cropping.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AspectMode {
    /// preserve the whole frame, pad with black bars (contain).
    Fit,
    /// fill the box edge to edge, center-cropping the overflow (cover).
    Fill,
}

impl AspectMode {
    /// next mode for the settings row cycle.
    pub fn next(self) -> Self {
        match self {
            AspectMode::Fit => AspectMode::Fill,
            AspectMode::Fill => AspectMode::Fit,
        }
    }

    /// lowercase label for the settings pane.
    pub fn label(self) -> &'static str {
        match self {
            AspectMode::Fit => "fit",
            AspectMode::Fill => "fill",
        }
    }

    /// parses an aspect mode name from config or a typed settings value.
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim() {
            "fit" | "pad" | "contain" | "bars" => Some(AspectMode::Fit),
            "fill" | "crop" | "cover" => Some(AspectMode::Fill),
            _ => None,
        }
    }
}

/// user-selected video rotation applied on top of whatever the container metadata says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Rotation {
    None,
    Cw90,
    Rot180,
    Ccw90,
}

impl Rotation {
    /// next rotation for the settings row cycle.
    pub fn next(self) -> Self {
        match self {
            Rotation::None => Rotation::Cw90,
            Rotation::Cw90 => Rotation::Rot180,
            Rotation::Rot180 => Rotation::Ccw90,
            Rotation::Ccw90 => Rotation::None,
        }
    }

    /// previous rotation, the inverse of `next`.
    pub fn prev(self) -> Self {
        match self {
            Rotation::None => Rotation::Ccw90,
            Rotation::Cw90 => Rotation::None,
            Rotation::Rot180 => Rotation::Cw90,
            Rotation::Ccw90 => Rotation::Rot180,
        }
    }

    /// lowercase label for the settings pane.
    pub fn label(self) -> &'static str {
        match self {
            Rotation::None => "0°",
            Rotation::Cw90 => "90° cw",
            Rotation::Rot180 => "180°",
            Rotation::Ccw90 => "90° ccw",
        }
    }

    /// parses a rotation name from config or a typed settings value.
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim() {
            "0" | "none" | "off" => Some(Rotation::None),
            "90" | "cw90" | "90cw" => Some(Rotation::Cw90),
            "180" => Some(Rotation::Rot180),
            "270" | "ccw90" | "90ccw" => Some(Rotation::Ccw90),
            _ => None,
        }
    }

    /// true for quarter turns, which swap width and height.
    pub fn swaps_dimensions(self) -> bool {
        matches!(self, Rotation::Cw90 | Rotation::Ccw90)
    }
}

/// mirror flips applied after rotation in the filter chain.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Flip {
    None,
    Horizontal,
    Vertical,
    Both,
}

impl Flip {
    /// next flip for the settings row cycle.
    pub fn next(self) -> Self {
        match self {
            Flip::None => Flip::Horizontal,
            Flip::Horizontal => Flip::Vertical,
            Flip::Vertical => Flip::Both,
            Flip::Both => Flip::None,
        }
    }

    /// previous flip, the inverse of `next`.
    pub fn prev(self) -> Self {
        match self {
            Flip::None => Flip::Both,
            Flip::Horizontal => Flip::None,
            Flip::Vertical => Flip::Horizontal,
            Flip::Both => Flip::Vertical,
        }
    }

    /// lowercase label for the settings pane.
    pub fn label(self) -> &'static str {
        match self {
            Flip::None => "none",
            Flip::Horizontal => "horiz",
            Flip::Vertical => "vert",
            Flip::Both => "both",
        }
    }

    /// parses a flip name from config or a typed settings value.
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim() {
            "none" | "off" => Some(Flip::None),
            "h" | "horizontal" | "hflip" => Some(Flip::Horizontal),
            "v" | "vertical" | "vflip" => Some(Flip::Vertical),
            "both" => Some(Flip::Both),
            _ => None,
        }
    }
}

/// rotation/flip filter names in application order, shared by export, preview,
/// playback, frame grabs, and the filmstrip so every path draws the same picture.
/// transpose=1 is 90° clockwise and transpose=2 is 90° counter-clockwise.
pub fn transform_filters(rotation: Rotation, flip: Flip) -> Vec<String> {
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

/// display dimensions after a user rotation. crop coordinates live in this
/// post-transform space, so a quarter turn swaps the axes before clamping.
pub fn transformed_dimensions(meta: &MediaMeta, rotation: Rotation) -> (u32, u32) {
    if rotation.swaps_dimensions() {
        (meta.height, meta.width)
    } else {
        (meta.width, meta.height)
    }
}

/// output container formats supported by lazyframe.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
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

    /// whether this container can stream-copy the given subtitle codec.
    /// i only promise passthrough here; converting subrip to mov_text and friends
    /// would need its own tested path, so incompatible tracks get dropped with a note.
    pub fn accepts_subtitle_codec(self, codec: &str) -> bool {
        match self {
            Container::Mkv => !codec.is_empty(),
            Container::Mp4 | Container::Mov => matches!(codec, "mov_text" | "webvtt"),
            Container::Webm => codec == "webvtt",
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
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
        loudnorm: bool,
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
    /// global ffprobe indices of subtitle streams to stream-copy into the output.
    pub subtitles: Vec<u32>,
    /// user rotation carried through so the argv builder can emit transpose filters.
    pub rotation: Rotation,
    /// user flips carried through for the same reason.
    pub flip: Flip,
    /// trim mode the plan was resolved under, kept for notes and the command inspector.
    pub trim_mode: TrimMode,
    /// how an exact target box is reached: letterbox or center-crop, never stretch.
    pub aspect_mode: AspectMode,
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
    /// saved multi-segment ranges in user order. empty means "use start/end as the only range".
    pub segments: Vec<TimeRange>,
    /// export saved segments as separate files (false) or one concatenated file (true).
    pub segment_concat: bool,
    /// fast stream-copy trims vs accurate re-encoded trims.
    pub trim_mode: TrimMode,
    /// user video rotation on top of container display metadata.
    pub rotation: Rotation,
    /// user mirror flips.
    pub flip: Flip,
    /// stream-copy compatible subtitle tracks into the output when the container allows it.
    pub keep_subtitles: bool,
    /// single-pass loudness normalization (-16 LUFS) on the audio encode path.
    pub loudnorm: bool,
    /// how an exact target box is reached: letterbox or center-crop, never stretch.
    pub aspect_mode: AspectMode,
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
            subtitles: Vec::new(),
            rotation: settings.rotation,
            flip: settings.flip,
            trim_mode: settings.trim_mode,
            aspect_mode: settings.aspect_mode,
        });
    }

    // gif always drops audio and ignores target size.
    if settings.container == Container::Gif {
        if settings.target_mb.is_some() {
            note = Some("target size ignored for gif".to_string());
        }
        let (disp_w, disp_h) = transformed_dimensions(meta, settings.rotation);
        let width = match settings.scale {
            Some(Scale::Width(w)) | Some(Scale::Exact(w, _)) => Some(w),
            Some(Scale::Height(_)) => Some(settings.gif_width),
            None => Some(disp_w.min(settings.gif_width).max(2)),
        };
        let fps = settings.fps.unwrap_or(settings.gif_fps).max(1);
        let crop = settings.crop.map(|c| c.clamped_to(disp_w, disp_h));
        // subtitles have nowhere to live in a gif; say so instead of dropping them quietly.
        if settings.keep_subtitles
            && meta.streams.iter().any(|s| s.kind == "subtitle")
            && note.is_none()
        {
            note = Some("subtitles omitted for gif".to_string());
        }
        return Ok(EncodePlan {
            container: Container::Gif,
            video: VideoPlan::Gif { width, crop, fps },
            audio: AudioPlan::None,
            strip_metadata: settings.strip_metadata,
            note,
            capped_to_source,
            subtitles: Vec::new(),
            rotation: settings.rotation,
            flip: settings.flip,
            trim_mode: settings.trim_mode,
            aspect_mode: settings.aspect_mode,
        });
    }

    // accurate trims and user transforms both need decoded frames, so neither may stream-copy.
    let accurate = settings.trim_mode == TrimMode::Accurate;
    let has_transforms = settings.rotation != Rotation::None || settings.flip != Flip::None;
    let wants_copy = matches!(settings.encoder, EncoderChoice::Auto | EncoderChoice::Copy)
        && !accurate
        && !has_transforms;
    let no_video_edits = settings.crop.is_none()
        && settings.scale.is_none()
        && settings.fps.is_none()
        && settings.target_mb.is_none()
        && !has_transforms
        && !accurate;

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

        let (disp_w, disp_h) = transformed_dimensions(meta, settings.rotation);
        let crop = settings.crop.map(|c| c.clamped_to(disp_w, disp_h));
        VideoPlan::Encode {
            encoder,
            rate,
            crop,
            scale: settings.scale,
            fps: settings.fps,
        }
    };

    let (subtitles, dropped_subtitles) = resolve_subtitles(settings, meta, settings.container);
    // surface the aspect decision before encoding: nobody should discover black bars
    // or a cropped subject after a ten-minute export.
    if note.is_none()
        && let Some(Scale::Exact(tw, th)) = settings.scale
    {
        let (disp_w, disp_h) = transformed_dimensions(meta, settings.rotation);
        if disp_w > 0 && disp_h > 0 {
            let src_ratio = disp_w as f64 / disp_h as f64;
            let dst_ratio = tw as f64 / th as f64;
            if (src_ratio - dst_ratio).abs() / dst_ratio > 0.01 {
                note = Some(format!(
                    "aspect {:.2}:1 → {:.2}:1 {}",
                    src_ratio,
                    dst_ratio,
                    match settings.aspect_mode {
                        AspectMode::Fit => "(bars)",
                        AspectMode::Fill => "(crop)",
                    }
                ));
            }
            if tw > disp_w || th > disp_h {
                let up = "upscales beyond source";
                note = Some(match note {
                    Some(existing) => format!("{existing}; {up}"),
                    None => up.to_string(),
                });
            }
        }
    }
    if note.is_none() {
        if accurate && matches!(video, VideoPlan::Encode { .. }) {
            note = Some("accurate trim re-encodes video".to_string());
        } else if dropped_subtitles > 0 {
            note = Some(format!(
                "{dropped_subtitles} subtitle stream(s) dropped: {} cannot stream-copy them",
                settings.container.as_str()
            ));
        }
    }

    Ok(EncodePlan {
        container: settings.container,
        video,
        audio,
        strip_metadata: settings.strip_metadata,
        note,
        capped_to_source,
        subtitles,
        rotation: settings.rotation,
        flip: settings.flip,
        trim_mode: settings.trim_mode,
        aspect_mode: settings.aspect_mode,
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
    let needs_filter = has_gain || has_fade_in || has_fade_out || settings.loudnorm;
    // packet-level audio cuts land up to ~20ms off the requested boundary; in accurate
    // mode i would rather pay one audio encode than ship a trim that is quietly late.
    let accurate = settings.trim_mode == TrimMode::Accurate;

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

    if !container.is_audio_only() && !needs_filter && codec_compatible && !accurate {
        return AudioPlan::Copy;
    }

    AudioPlan::Encode {
        codec: target_codec,
        bitrate: BitrateKbps(settings.audio_bitrate_kbps),
        gain_db: has_gain.then_some(settings.gain_db),
        fade_in: has_fade_in.then_some(settings.fade_in),
        fade_out: has_fade_out.then_some(settings.fade_out),
        loudnorm: settings.loudnorm,
    }
}

/// picks subtitle streams the container can stream-copy, returning (kept indices, dropped count).
/// kept indices are global ffprobe stream indices for `-map 0:<index>`.
fn resolve_subtitles(
    settings: &Settings,
    meta: &MediaMeta,
    container: Container,
) -> (Vec<u32>, usize) {
    if !settings.keep_subtitles || container.is_audio_only() || container == Container::Gif {
        return (Vec::new(), 0);
    }
    let mut kept = Vec::new();
    let mut dropped = 0usize;
    for stream in meta.streams.iter().filter(|s| s.kind == "subtitle") {
        let codec = stream.codec.as_deref().unwrap_or("");
        if container.accepts_subtitle_codec(codec) {
            kept.push(stream.index);
        } else {
            dropped += 1;
        }
    }
    (kept, dropped)
}
