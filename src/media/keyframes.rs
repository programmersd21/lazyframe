// background keyframe scanner using ffprobe packet csv output.
// the ui stays interactive immediately; snapping and [ ] jumps unlock once this returns.

use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::Ordering;

use crate::media::task::BackgroundTask;

const MAX_KEYFRAMES: usize = 262_144;

/// spawns a background thread that lists keyframe timestamps (seconds) in sorted order.
pub fn spawn_keyframe_scan(path: PathBuf) -> BackgroundTask<Vec<f64>> {
    BackgroundTask::spawn(move |tx, stop, child_slot| {
        let mut out_times: Vec<f64> = Vec::new();
        let Ok(child) = Command::new("ffprobe")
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
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
        else {
            let _ = tx.send(out_times);
            return;
        };
        let Ok(mut slot) = child_slot.lock() else {
            let _ = tx.send(out_times);
            return;
        };
        *slot = Some(child);
        if stop.load(Ordering::SeqCst) {
            if let Some(child) = slot.as_mut() {
                let _ = child.kill();
            }
            return;
        }
        drop(slot);

        let stdout = child_slot
            .lock()
            .ok()
            .and_then(|mut slot| slot.as_mut().and_then(|child| child.stdout.take()));
        let Some(stdout) = stdout else {
            let _ = tx.send(out_times);
            return;
        };
        let mut stride = 1usize;
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if stop.load(Ordering::SeqCst) {
                return;
            }
            let mut parts = line.split(',');
            let (Some(pts_s), Some(flags)) = (parts.next(), parts.next()) else {
                continue;
            };
            if flags.starts_with('K')
                && let Ok(t) = pts_s.trim().parse::<f64>()
                && t.is_finite()
                && t >= 0.0
            {
                if out_times.len() < MAX_KEYFRAMES || out_times.len().is_multiple_of(stride) {
                    out_times.push(t);
                }
                if out_times.len() >= MAX_KEYFRAMES {
                    out_times = out_times.into_iter().step_by(2).collect();
                    stride = stride.saturating_mul(2);
                }
            }
        }
        let status = child_slot
            .lock()
            .ok()
            .and_then(|mut slot| slot.as_mut().and_then(|child| child.wait().ok()));
        if !status.is_some_and(|status| status.success()) {
            return;
        }
        out_times.sort_by(|a, b| a.total_cmp(b));
        out_times.dedup_by(|a, b| (*a - *b).abs() < 0.001);

        let _ = tx.send(out_times);
    })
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
