// ffprobe json parser that turns a media path into `MediaMeta`.
// i swap width and height for 90/270 rotated phone clips so crop math stays in display space.

use std::path::Path;
use std::process::Command;

use serde::Deserialize;

use crate::error::AppError;

/// metadata extracted from ffprobe for one input file.
#[derive(Debug, Clone, PartialEq)]
pub struct MediaMeta {
    pub duration_sec: f64,
    pub size_bytes: u64,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub vfr_or_unknown: bool,
    pub rotation: i32,
    pub video_codec: Option<String>,
    pub pix_fmt: Option<String>,
    pub video_bitrate_kbps: Option<u32>,
    pub audio_codec: Option<String>,
    pub sample_rate: Option<u32>,
    pub channels: Option<u32>,
    pub audio_bitrate_kbps: Option<u32>,
    pub format_name: String,
    /// all streams reported by ffprobe, in file order, including streams the editor does not map.
    pub streams: Vec<MediaStream>,
}

/// stream inventory entry used to make unsupported and omitted tracks visible.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaStream {
    /// global ffprobe stream index, suitable for FFmpeg `-map 0:<index>`.
    pub index: u32,
    pub kind: String,
    pub codec: Option<String>,
    pub language: Option<String>,
    pub title: Option<String>,
    pub default: bool,
}

impl MediaMeta {
    /// true when the file has no video stream (audio-only input).
    pub fn is_audio_only(&self) -> bool {
        self.video_codec.is_none()
    }

    /// true when the file has no audio stream.
    pub fn has_audio(&self) -> bool {
        self.audio_codec.is_some()
    }
}

#[derive(Deserialize)]
struct ProbeRoot {
    format: Option<ProbeFormat>,
    #[serde(default)]
    streams: Vec<ProbeStream>,
}

#[derive(Deserialize)]
struct ProbeFormat {
    duration: Option<String>,
    size: Option<String>,
    bit_rate: Option<String>,
    format_name: Option<String>,
}

#[derive(Deserialize)]
struct ProbeStream {
    index: Option<u32>,
    codec_type: Option<String>,
    codec_name: Option<String>,
    width: Option<u32>,
    height: Option<u32>,
    avg_frame_rate: Option<String>,
    r_frame_rate: Option<String>,
    pix_fmt: Option<String>,
    bit_rate: Option<String>,
    duration: Option<String>,
    sample_rate: Option<String>,
    channels: Option<u32>,
    #[serde(default)]
    side_data_list: Vec<ProbeSideData>,
    tags: Option<ProbeTags>,
    disposition: Option<ProbeDisposition>,
}

#[derive(Deserialize)]
struct ProbeDisposition {
    default: Option<u8>,
}

#[derive(Deserialize)]
struct ProbeSideData {
    rotation: Option<i32>,
}

#[derive(Deserialize)]
struct ProbeTags {
    rotate: Option<String>,
    language: Option<String>,
    title: Option<String>,
}

/// runs ffprobe on `path` and parses the json output into `MediaMeta`.
pub fn probe_file(path: &Path) -> Result<MediaMeta, AppError> {
    if !path.exists() {
        return Err(AppError::Probe(format!(
            "file not found: {}",
            path.display()
        )));
    }
    if path.is_dir() {
        return Err(AppError::Probe(format!(
            "input is a directory: {}",
            path.display()
        )));
    }

    let child = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-print_format",
            "json",
            "-show_format",
            "-show_streams",
        ])
        .arg(path)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| AppError::Probe(format!("failed to run ffprobe: {e}")))?;
    let out = child
        .wait_with_output()
        .map_err(|e| AppError::Probe(format!("failed to read ffprobe output: {e}")))?;

    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let last = stderr
            .lines()
            .rev()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("ffprobe exited with an error");
        return Err(AppError::Probe(last.trim().to_string()));
    }

    let root: ProbeRoot = serde_json::from_slice(&out.stdout)
        .map_err(|e| AppError::Probe(format!("invalid ffprobe json: {e}")))?;

    let video = root
        .streams
        .iter()
        .find(|s| s.codec_type.as_deref() == Some("video"));
    let audio = root
        .streams
        .iter()
        .find(|s| s.codec_type.as_deref() == Some("audio"));

    let streams = root
        .streams
        .iter()
        .enumerate()
        .map(|(ordinal, stream)| MediaStream {
            index: stream.index.unwrap_or(ordinal as u32),
            kind: stream
                .codec_type
                .clone()
                .unwrap_or_else(|| "unknown".into()),
            codec: stream.codec_name.clone(),
            language: stream.tags.as_ref().and_then(|tags| tags.language.clone()),
            title: stream.tags.as_ref().and_then(|tags| tags.title.clone()),
            default: stream
                .disposition
                .as_ref()
                .and_then(|disposition| disposition.default)
                .is_some_and(|value| value != 0),
        })
        .collect();

    if video.is_none() && audio.is_none() {
        return Err(AppError::Probe("no video or audio stream found".into()));
    }

    let format = root.format.as_ref();
    let duration_sec = video
        .and_then(|v| parse_f64_opt(v.duration.as_deref()))
        .or_else(|| audio.and_then(|a| parse_f64_opt(a.duration.as_deref())))
        .or_else(|| format.and_then(|f| parse_f64_opt(f.duration.as_deref())))
        .filter(|d| *d > 0.0)
        .ok_or_else(|| AppError::Probe("could not determine duration".into()))?;

    let size_bytes = format
        .and_then(|f| f.size.as_deref())
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or_else(|| std::fs::metadata(path).map(|m| m.len()).unwrap_or(0));

    let rotation = video.map(extract_rotation).unwrap_or(0);
    let mut width = video.and_then(|v| v.width).unwrap_or(0);
    let mut height = video.and_then(|v| v.height).unwrap_or(0);
    // display space swap for portrait phone videos tagged with 90 or 270 degree rotation.
    if rotation.abs() % 180 == 90 {
        std::mem::swap(&mut width, &mut height);
    }

    let (fps, unknown_frame_rate) = video
        .and_then(|v| v.avg_frame_rate.as_deref())
        .map(parse_rational_fps)
        .unwrap_or((30.0, true));
    let vfr_or_unknown = unknown_frame_rate
        || video
            .and_then(|stream| stream.r_frame_rate.as_deref())
            .and_then(|raw| {
                let (rate, unknown) = parse_rational_fps(raw);
                (!unknown).then_some(rate)
            })
            .is_some_and(|rate| (rate - fps).abs() > 0.01);

    let audio_bitrate_kbps = audio
        .and_then(|a| parse_u64_opt(a.bit_rate.as_deref()))
        .map(|bps| (bps / 1000) as u32);

    let video_bitrate_kbps = video
        .and_then(|v| parse_u64_opt(v.bit_rate.as_deref()))
        .map(|bps| (bps / 1000) as u32)
        .or_else(|| {
            format
                .and_then(|f| parse_u64_opt(f.bit_rate.as_deref()))
                .map(|bps| {
                    let total_kbps = (bps / 1000) as u32;
                    total_kbps.saturating_sub(audio_bitrate_kbps.unwrap_or(0))
                })
        });

    Ok(MediaMeta {
        duration_sec,
        size_bytes,
        width,
        height,
        fps,
        vfr_or_unknown,
        rotation,
        video_codec: video.and_then(|v| v.codec_name.clone()),
        pix_fmt: video.and_then(|v| v.pix_fmt.clone()),
        video_bitrate_kbps,
        audio_codec: audio.and_then(|a| a.codec_name.clone()),
        sample_rate: audio
            .and_then(|a| a.sample_rate.as_deref())
            .and_then(|s| s.parse::<u32>().ok()),
        channels: audio.and_then(|a| a.channels),
        audio_bitrate_kbps,
        format_name: format
            .and_then(|f| f.format_name.clone())
            .unwrap_or_else(|| "unknown".into()),
        streams,
    })
}

fn extract_rotation(stream: &ProbeStream) -> i32 {
    for sd in &stream.side_data_list {
        if let Some(rot) = sd.rotation {
            return rot;
        }
    }
    if let Some(tags) = &stream.tags
        && let Some(rot_s) = tags.rotate.as_deref()
        && let Ok(rot) = rot_s.trim().parse::<i32>()
    {
        return rot;
    }
    0
}

fn parse_rational_fps(raw: &str) -> (f64, bool) {
    let mut parts = raw.split('/');
    if let (Some(n_s), Some(d_s)) = (parts.next(), parts.next())
        && let (Ok(n), Ok(d)) = (n_s.parse::<f64>(), d_s.parse::<f64>())
        && d > 0.0
        && n > 0.0
    {
        return (n / d, false);
    }
    (30.0, true)
}

fn parse_f64_opt(s: Option<&str>) -> Option<f64> {
    let raw = s?;
    if raw == "N/A" {
        return None;
    }
    raw.parse::<f64>().ok().filter(|v| v.is_finite())
}

fn parse_u64_opt(s: Option<&str>) -> Option<u64> {
    let raw = s?;
    if raw == "N/A" {
        return None;
    }
    raw.parse::<u64>().ok()
}
