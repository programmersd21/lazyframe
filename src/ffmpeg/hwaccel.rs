// startup probe for ffmpeg/ffprobe versions, available encoders, and hardware paths.
// i detect what the local ffmpeg actually compiled in so the ui never offers a dead encoder.

use std::collections::HashSet;
use std::path::Path;
use std::process::Command;

use crate::error::AppError;
use crate::ffmpeg::plan::Encoder;

/// capabilities discovered once at startup from the installed ffmpeg binary.
#[derive(Debug, Clone)]
pub struct Capabilities {
    pub ffmpeg_version: String,
    pub encoders: HashSet<String>,
    pub has_libwebp: bool,
    pub vaapi_device: Option<String>,
    pub nvenc_preset: String,
}

impl Default for Capabilities {
    fn default() -> Self {
        let mut encoders = HashSet::new();
        encoders.insert("libx264".into());
        encoders.insert("libx265".into());
        encoders.insert("libvpx-vp9".into());
        Self {
            ffmpeg_version: "unknown".into(),
            encoders,
            has_libwebp: false,
            vaapi_device: None,
            nvenc_preset: "p5".into(),
        }
    }
}

impl Capabilities {
    /// runs `ffmpeg -version`, `ffprobe -version`, and `ffmpeg -hide_banner -encoders`.
    pub fn detect() -> Result<Self, AppError> {
        let ff_out = Command::new("ffmpeg")
            .arg("-version")
            .output()
            .map_err(|_| {
                AppError::Env(
                    "lazyframe: ffmpeg not found on path (install ffmpeg 4.4 or newer)".into(),
                )
            })?;
        if !ff_out.status.success() {
            return Err(AppError::Env("lazyframe: ffmpeg -version failed".into()));
        }

        let ffprobe_out = Command::new("ffprobe")
            .arg("-version")
            .output()
            .map_err(|_| {
                AppError::Env(
                    "lazyframe: ffprobe not found on path (usually ships with ffmpeg)".into(),
                )
            })?;
        if !ffprobe_out.status.success() {
            return Err(AppError::Env("lazyframe: ffprobe -version failed".into()));
        }

        let version_line = String::from_utf8_lossy(&ff_out.stdout)
            .lines()
            .next()
            .unwrap_or("")
            .to_string();
        check_min_version(&version_line)?;

        let enc_out = Command::new("ffmpeg")
            .args(["-hide_banner", "-encoders"])
            .output()
            .map_err(|e| AppError::Env(format!("lazyframe: could not list encoders: {e}")))?;
        let enc_text = String::from_utf8_lossy(&enc_out.stdout);
        let mut encoders = HashSet::new();
        for line in enc_text.lines() {
            // encoder rows look like ` V..... libx264  libx264 H.264 ...`.
            let trimmed = line.trim_start();
            let mut parts = trimmed.split_whitespace();
            if let (Some(flags), Some(name)) = (parts.next(), parts.next())
                && flags.len() == 6
                && (flags.starts_with('V') || flags.starts_with('A'))
            {
                encoders.insert(name.to_string());
            }
        }

        let has_libwebp = encoders.contains("libwebp");
        let vaapi_device = find_vaapi_device();
        let nvenc_preset = if encoders.contains("h264_nvenc") {
            detect_nvenc_preset()
        } else {
            "p5".into()
        };

        Ok(Self {
            ffmpeg_version: version_line,
            encoders,
            has_libwebp,
            vaapi_device,
            nvenc_preset,
        })
    }

    /// returns the software and detected hardware video encoders available on this machine.
    pub fn available_encoders(&self) -> Vec<Encoder> {
        let candidates = [
            Encoder::X264,
            Encoder::X265,
            Encoder::Vp9,
            Encoder::H264Nvenc,
            Encoder::H264Qsv,
            Encoder::H264Vaapi,
            Encoder::H264Videotoolbox,
        ];
        candidates
            .into_iter()
            .filter(|e| {
                if *e == Encoder::H264Vaapi && self.vaapi_device.is_none() {
                    return false;
                }
                self.encoders.contains(e.ffmpeg_name())
            })
            .collect()
    }
}

fn check_min_version(first_line: &str) -> Result<(), AppError> {
    // typical line: `ffmpeg version 7.1 ...` or `ffmpeg version n9.1 ...`.
    let token = first_line
        .split_whitespace()
        .nth(2)
        .unwrap_or("")
        .trim_start_matches('n');
    let mut nums = token.split('.');
    let parsed = nums
        .next()
        .and_then(|s| s.parse::<u32>().ok())
        .zip(nums.next().and_then(|s| s.parse::<u32>().ok()));
    let Some((maj, min)) = parsed else {
        return Err(AppError::Env(format!(
            "lazyframe: could not parse ffmpeg version from `{first_line}`"
        )));
    };
    if maj < 4 || (maj == 4 && min < 4) {
        return Err(AppError::Env(format!(
            "lazyframe: ffmpeg {maj}.{min} is too old, need 4.4 or newer"
        )));
    }
    Ok(())
}

fn find_vaapi_device() -> Option<String> {
    for n in 128..136 {
        let path = format!("/dev/dri/renderD{n}");
        if Path::new(&path).exists() {
            return Some(path);
        }
    }
    None
}

fn detect_nvenc_preset() -> String {
    let Ok(out) = Command::new("ffmpeg")
        .args(["-hide_banner", "-h", "encoder=h264_nvenc"])
        .output()
    else {
        return "medium".into();
    };
    let text = String::from_utf8_lossy(&out.stdout);
    if text.contains("p5") {
        "p5".into()
    } else {
        "medium".into()
    }
}
