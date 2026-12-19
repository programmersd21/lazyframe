// background audio waveform builder using ffmpeg s16le mono 8khz pipe output.
// i downsample into a fixed 4096-bucket array so the timeline redraws in constant time.

use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::Ordering;

use crate::media::task::BackgroundTask;

/// number of peak buckets stored across the full media duration.
pub const WAVEFORM_BUCKETS: usize = 4096;

/// spawns a background thread that streams mono 8khz pcm and returns normalised peaks in 0.0..=1.0.
pub fn spawn_waveform_scan(path: PathBuf, duration_sec: f64) -> BackgroundTask<Vec<f32>> {
    BackgroundTask::spawn(move |tx, stop, child_slot| {
        let mut peaks = vec![0.0f32; WAVEFORM_BUCKETS];
        let total_samples = (duration_sec.max(0.1) * 8000.0) as usize;
        if total_samples == 0 {
            let _ = tx.send(peaks);
            return;
        }

        let Ok(mut child) = Command::new("ffmpeg")
            .args(["-hide_banner", "-v", "error", "-nostdin", "-i"])
            .arg(&path)
            .args(["-vn", "-ac", "1", "-ar", "8000", "-f", "s16le", "pipe:1"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
        else {
            return;
        };

        let Ok(mut slot) = child_slot.lock() else {
            let _ = child.kill();
            let _ = child.wait();
            return;
        };
        *slot = Some(child);
        if stop.load(Ordering::SeqCst) {
            if let Some(child) = slot.as_mut() {
                let _ = child.kill();
            }
            return;
        }
        let Some(mut stdout) = slot.as_mut().and_then(|child| child.stdout.take()) else {
            if let Some(child) = slot.as_mut() {
                let _ = child.kill();
            }
            return;
        };
        drop(slot);
        let read_result = (|| {
            let mut buf = [0u8; 8192];
            let mut sample_idx: usize = 0;
            loop {
                if stop.load(Ordering::SeqCst) {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::Interrupted,
                        "waveform scan cancelled",
                    ));
                }
                let n = match stdout.read(&mut buf) {
                    Ok(0) => break,
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(e) => return Err(e),
                    Ok(n) => n,
                };
                for chunk in buf[..n].as_chunks::<2>().0 {
                    let s = i16::from_le_bytes([chunk[0], chunk[1]]);
                    let amp = (s as f32 / 32768.0).abs();
                    let bucket = (sample_idx.saturating_mul(WAVEFORM_BUCKETS) / total_samples)
                        .min(WAVEFORM_BUCKETS - 1);
                    if amp > peaks[bucket] {
                        peaks[bucket] = amp;
                    }
                    sample_idx = sample_idx.saturating_add(1);
                }
            }
            Ok::<(), std::io::Error>(())
        })();
        let status = child_slot
            .lock()
            .ok()
            .and_then(|mut slot| slot.as_mut().and_then(|child| child.wait().ok()));
        if read_result.is_err() || !status.is_some_and(|status| status.success()) {
            return;
        }

        let max_peak = peaks.iter().copied().fold(0.0f32, f32::max);
        if max_peak > 0.001 {
            for p in &mut peaks {
                // soft knee sqrt curve so quiet dialogue files stay readable on the timeline.
                *p = (*p / max_peak).sqrt().clamp(0.0, 1.0);
            }
        }

        let _ = tx.send(peaks);
    })
}

/// resamples `peaks` to `width` terminal columns by max-pooling each column span.
pub fn resample_peaks(peaks: &[f32], width: usize) -> Vec<f32> {
    if width == 0 {
        return Vec::new();
    }
    if peaks.is_empty() {
        return vec![0.0; width];
    }
    let mut out = vec![0.0f32; width];
    for (col, slot) in out.iter_mut().enumerate() {
        let start = col * peaks.len() / width;
        let end = ((col + 1) * peaks.len() / width)
            .max(start + 1)
            .min(peaks.len());
        let mut m = 0.0f32;
        for &v in &peaks[start..end] {
            if v > m {
                m = v;
            }
        }
        *slot = m;
    }
    out
}

/// maps a normalised amplitude in 0.0..=1.0 to the 8 allowlisted block characters.
pub fn amp_to_block(amp: f32) -> char {
    const BLOCKS: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
    let idx = ((amp.clamp(0.0, 1.0) * 7.0).round() as usize).min(7);
    BLOCKS[idx]
}
