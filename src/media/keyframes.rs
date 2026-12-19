// background keyframe scanner using ffprobe packet csv output.
// the ui stays interactive immediately; snapping and [ ] jumps unlock once this returns.

use std::path::PathBuf;
use std::process::Command;
use std::sync::mpsc;
use std::thread;

/// spawns a background thread that lists keyframe timestamps (seconds) in sorted order.
pub fn spawn_keyframe_scan(path: PathBuf) -> mpsc::Receiver<Vec<f64>> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut out_times: Vec<f64> = Vec::new();
        let Ok(out) = Command::new("ffprobe")
            .args([
                "-v",
                "error",
                "-select_streams",
                "v:0",
                "-show_entries",
                "packet=pts_time,flags",
                "-of",
                "csv=print_section=0",
            ])
            .arg(&path)
            .output()
        else {
            let _ = tx.send(out_times);
            return;
        };

        if out.status.success() {
            let text = String::from_utf8_lossy(&out.stdout);
            for line in text.lines() {
                let mut parts = line.split(',');
                let (Some(pts_s), Some(flags)) = (parts.next(), parts.next()) else {
                    continue;
                };
                if flags.starts_with('K')
                    && let Ok(t) = pts_s.trim().parse::<f64>()
                    && t.is_finite()
                    && t >= 0.0
                {
                    out_times.push(t);
                }
            }
            out_times.sort_by(|a, b| a.total_cmp(b));
            out_times.dedup_by(|a, b| (*a - *b).abs() < 0.001);
        }

        let _ = tx.send(out_times);
    });
    rx
}

/// returns the nearest keyframe at or before `t`, if any exists.
pub fn snap_before(keyframes: &[f64], t: f64) -> Option<f64> {
    let idx = keyframes.partition_point(|k| *k <= t + 0.001);
    if idx > 0 {
        Some(keyframes[idx - 1])
    } else {
        keyframes.first().copied()
    }
}

/// returns the previous keyframe strictly before `t`.
pub fn prev_keyframe(keyframes: &[f64], t: f64) -> Option<f64> {
    let idx = keyframes.partition_point(|k| *k < t - 0.01);
    if idx > 0 {
        Some(keyframes[idx - 1])
    } else {
        None
    }
}

/// returns the next keyframe strictly after `t`.
pub fn next_keyframe(keyframes: &[f64], t: f64) -> Option<f64> {
    let idx = keyframes.partition_point(|k| *k <= t + 0.01);
    keyframes.get(idx).copied()
}
