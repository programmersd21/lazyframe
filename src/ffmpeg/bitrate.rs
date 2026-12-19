// pure bitrate math for target file size exports.
// i use binary mb (1024 * 1024 bytes) because discord and most uploaders measure limits that way.

use crate::error::PlanError;
use crate::ffmpeg::plan::BitrateKbps;

/// lowest video bitrate i will compute before warning the user that the output will turn to soup.
pub const MIN_VIDEO_KBPS: u32 = 64;

/// outcome of computing a target video bitrate from a requested file size in mb.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BitrateCalc {
    /// computed video bitrate in kbps (at least `MIN_VIDEO_KBPS`).
    pub video_kbps: BitrateKbps,
    /// true when the computed bitrate exceeded the source video bitrate and was capped.
    pub capped_to_source: bool,
}

/// computes video kbps to hit `target_mb` over `duration_sec`, reserving `headroom` and audio bits.
pub fn target_video_bitrate(
    target_mb: f64,
    duration_sec: f64,
    audio_kbps: u32,
    headroom: f64,
    source_video_kbps: Option<u32>,
) -> Result<BitrateCalc, PlanError> {
    if !duration_sec.is_finite()
        || duration_sec <= 0.0
        || !target_mb.is_finite()
        || !headroom.is_finite()
    {
        return Err(PlanError::InvalidDuration);
    }

    let safe_headroom = headroom.clamp(0.0, 0.5);
    // 1024 * 1024 bytes per mb, times 8 bits per byte.
    let total_bits = target_mb.max(0.0) * 1024.0 * 1024.0 * 8.0;
    // muxing overhead tax so a 9.5mb target does not land at 10.02mb and get bounced.
    let overhead_bits = total_bits * safe_headroom;
    let audio_bits = (audio_kbps as f64) * 1000.0 * duration_sec;
    let video_bits = total_bits - overhead_bits - audio_bits;
    let raw_kbps = video_bits / duration_sec / 1000.0;

    if raw_kbps < MIN_VIDEO_KBPS as f64 {
        let min_mb = min_target_mb(duration_sec, audio_kbps, safe_headroom);
        return Err(PlanError::TargetTooSmall { min_mb });
    }

    let mut kbps = raw_kbps.floor() as u32;
    let mut capped_to_source = false;
    // spending more bits than the source already has just inflates the file for zero quality gain.
    if let Some(src) = source_video_kbps
        && src >= MIN_VIDEO_KBPS
        && kbps > src
    {
        kbps = src;
        capped_to_source = true;
    }

    Ok(BitrateCalc {
        video_kbps: BitrateKbps(kbps),
        capped_to_source,
    })
}

/// smallest target size in mb that clears `MIN_VIDEO_KBPS` for the given duration and audio.
pub fn min_target_mb(duration_sec: f64, audio_kbps: u32, headroom: f64) -> f64 {
    let safe_headroom = headroom.clamp(0.0, 0.5);
    let needed_bits =
        ((MIN_VIDEO_KBPS as f64) + (audio_kbps as f64)) * 1000.0 * duration_sec.max(0.1);
    let total_bits = needed_bits / (1.0 - safe_headroom).max(0.5);
    total_bits / (1024.0 * 1024.0 * 8.0)
}
