use lazyframe::error::PlanError;
use lazyframe::ffmpeg::bitrate::{MIN_VIDEO_KBPS, target_video_bitrate};

#[test]
fn discord_preset_known_value() {
    let calc = target_video_bitrate(9.5, 58.6, 128, 0.03, None).expect("calc");
    // ~9.5mb * 0.97 = 77.32Mbits / 58.6s = 1319kbps - 128kbps = ~1191kbps.
    assert!(calc.video_kbps.0 >= 1180 && calc.video_kbps.0 <= 1200);
    assert!(!calc.capped_to_source);
}

#[test]
fn caps_at_source_bitrate() {
    let calc = target_video_bitrate(24.0, 10.0, 128, 0.03, Some(1500)).expect("calc");
    assert_eq!(calc.video_kbps.0, 1500);
    assert!(calc.capped_to_source);
}

#[test]
fn target_too_small_returns_min_mb() {
    let err = target_video_bitrate(0.1, 60.0, 128, 0.03, None).unwrap_err();
    assert!(matches!(err, PlanError::TargetTooSmall { min_mb } if min_mb > 1.0));
}

#[test]
fn zero_duration_errors() {
    let err = target_video_bitrate(9.5, 0.0, 128, 0.03, None).unwrap_err();
    assert_eq!(err, PlanError::InvalidDuration);
}

#[test]
fn muted_audio_allows_smaller_target() {
    let calc = target_video_bitrate(1.0, 60.0, 0, 0.03, None).expect("calc");
    assert!(calc.video_kbps.0 >= MIN_VIDEO_KBPS);
}
