// latest-wins background preview frame decoder using ffmpeg image2pipe.
// holding h/l must never spawn a pileup of ffmpeg processes, so a single worker owns the slot.

use std::io::Read;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use image::DynamicImage;

use crate::ffmpeg::plan::{Flip, Rotation, transform_filters};
use crate::media::cache::FrameKey;
use crate::timecode::format_ffmpeg;

/// smallest decoded preview width sent to ffmpeg.
pub const MIN_PREVIEW_PX_W: u32 = 240;
/// largest decoded preview width sent to ffmpeg.
pub const MAX_PREVIEW_PX_W: u32 = 960;
/// playback frames are sent through the terminal image protocol repeatedly;
/// cap their width to keep Kitty and other image terminals responsive.
const MAX_PLAYBACK_PX_W: u32 = 640;
/// upper bound for the decoded preview height so pathological aspect ratios
/// cannot request a multi-gigabyte frame buffer.
pub const MAX_PREVIEW_PX_H: u32 = 2160;

/// quantizes a fitted preview cell width to the even pixel width shared by the
/// paused decoder and the playback stream.
pub fn preview_pixel_width(cells_w: u16, font_w: u16) -> u32 {
    let raw = (cells_w as u32).saturating_mul(font_w.max(1) as u32);
    (raw.clamp(MIN_PREVIEW_PX_W, MAX_PREVIEW_PX_W)) & !1
}

/// frame dimensions used by every preview path so paused and playing frames
/// have identical geometry and cannot shift the terminal image placement.
pub fn preview_frame_dimensions(px_w: u32, src_w: u32, src_h: u32) -> (u32, u32) {
    let requested_w = px_w.clamp(MIN_PREVIEW_PX_W, MAX_PREVIEW_PX_W) & !1;
    if src_w == 0 || src_h == 0 {
        let h = ((requested_w * 9 / 16) & !1).max(2);
        return (requested_w.max(2), h);
    }
    let raw_h = ((requested_w as f64 * src_h as f64) / src_w as f64).round() as u32;
    if raw_h > MAX_PREVIEW_PX_H {
        let h = MAX_PREVIEW_PX_H & !1;
        let w = (((h as f64 * src_w as f64) / src_h as f64).round() as u32 & !1).max(2);
        (w, h)
    } else {
        (requested_w.max(2), (raw_h & !1).max(2))
    }
}

/// request sent from the ui to the preview worker.
#[derive(Debug, Clone)]
pub struct PreviewRequest {
    pub generation: u64,
    pub time_sec: f64,
    pub px_w: u32,
    /// user rotation/flip the decoded frame must already carry, so preview,
    /// playback, and export all draw the same rotated picture.
    pub rotation: Rotation,
    pub flip: Flip,
    /// dimensions after rotation (swapped for quarter turns); the decoder
    /// scales into this space, then the crop overlay maps onto it directly.
    pub disp_w: u32,
    pub disp_h: u32,
}

/// decoded frame returned by the preview worker.
pub struct PreviewResult {
    pub generation: u64,
    pub key: FrameKey,
    pub image: DynamicImage,
}

struct SharedSlot {
    pending: Mutex<Option<PreviewRequest>>,
    cv: Condvar,
    shutdown: Mutex<bool>,
}

/// handle to the single background preview decoder thread.
pub struct PreviewWorker {
    shared: Arc<SharedSlot>,
    pub rx: mpsc::Receiver<PreviewResult>,
    next_gen: u64,
    worker: Option<JoinHandle<()>>,
}

impl PreviewWorker {
    /// spawns the preview decoder thread for `path`. source dimensions are kept
    /// only for signature compatibility; each request carries its display dims.
    pub fn spawn(path: PathBuf, _src_w: u32, _src_h: u32) -> Self {
        let shared = Arc::new(SharedSlot {
            pending: Mutex::new(None),
            cv: Condvar::new(),
            shutdown: Mutex::new(false),
        });
        let (tx, rx) = mpsc::channel();
        let shared_bg = Arc::clone(&shared);

        let worker = thread::spawn(move || {
            loop {
                let req = {
                    let Ok(mut guard) = shared_bg.pending.lock() else {
                        break;
                    };
                    while guard.is_none() {
                        if shared_bg.shutdown.lock().is_ok_and(|s| *s) {
                            return;
                        }
                        guard = match shared_bg.cv.wait(guard) {
                            Ok(g) => g,
                            Err(_) => return,
                        };
                    }
                    guard.take()
                };

                let Some(req) = req else {
                    continue;
                };

                if let Some(image) = decode_frame(
                    &path,
                    req.time_sec,
                    req.px_w,
                    req.disp_w,
                    req.disp_h,
                    req.rotation,
                    req.flip,
                    &shared_bg,
                ) {
                    let key =
                        FrameKey::with_transform(req.time_sec, req.px_w, req.rotation, req.flip);
                    let _ = tx.send(PreviewResult {
                        generation: req.generation,
                        key,
                        image,
                    });
                }
            }
        });

        Self {
            shared,
            rx,
            next_gen: 1,
            worker: Some(worker),
        }
    }

    /// submits a request, overwriting any older pending request.
    pub fn request(
        &mut self,
        time_sec: f64,
        px_w: u32,
        rotation: Rotation,
        flip: Flip,
        disp_w: u32,
        disp_h: u32,
    ) -> u64 {
        let clamped_w = px_w.clamp(MIN_PREVIEW_PX_W, MAX_PREVIEW_PX_W) & !1;
        let req_gen = self.next_gen;
        self.next_gen = self.next_gen.saturating_add(1);
        if let Ok(mut slot) = self.shared.pending.lock() {
            *slot = Some(PreviewRequest {
                generation: req_gen,
                time_sec: time_sec.max(0.0),
                px_w: clamped_w,
                rotation,
                flip,
                disp_w,
                disp_h,
            });
            self.shared.cv.notify_one();
        }
        req_gen
    }

    /// latest generation sent so the ui can ignore stale decoded frames.
    pub fn latest_generation(&self) -> u64 {
        self.next_gen.saturating_sub(1)
    }
}

impl Drop for PreviewWorker {
    fn drop(&mut self) {
        if let Ok(mut s) = self.shared.shutdown.lock() {
            *s = true;
        }
        if let Ok(mut pending) = self.shared.pending.lock() {
            *pending = None;
        }
        self.shared.cv.notify_all();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn decode_frame(
    path: &PathBuf,
    time_sec: f64,
    px_w: u32,
    disp_w: u32,
    disp_h: u32,
    rotation: Rotation,
    flip: Flip,
    shared: &SharedSlot,
) -> Option<DynamicImage> {
    let ss = format_ffmpeg(time_sec);
    let (frame_w, frame_h) = preview_frame_dimensions(px_w, disp_w, disp_h);
    // transforms first, then scale into the rotated frame size: the cached
    // image is the picture the user sees, crop overlay included.
    let mut vf_parts = transform_filters(rotation, flip);
    vf_parts.push(format!("scale={frame_w}:{frame_h}"));
    let vf = vf_parts.join(",");
    // -ss before -i keeps scrubbing responsive without decoding from frame 0.
    let mut child = Command::new("ffmpeg")
        .args(["-hide_banner", "-v", "error", "-nostdin", "-ss", &ss, "-i"])
        .arg(path)
        .args([
            "-frames:v",
            "1",
            "-vf",
            &vf,
            "-f",
            "image2pipe",
            "-vcodec",
            "png",
            "pipe:1",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;

    let mut stdout = child.stdout.take()?;
    let (frame_tx, frame_rx) = mpsc::sync_channel(1);
    let reader_handle = thread::spawn(move || {
        let mut bytes = Vec::with_capacity(64 * 1024);
        let _ = stdout.read_to_end(&mut bytes);
        let _ = frame_tx.send(bytes);
    });

    // abort the in-flight decode immediately if a newer scrub request arrived.
    loop {
        if shared.pending.lock().is_ok_and(|g| g.is_some())
            || shared.shutdown.lock().is_ok_and(|s| *s)
        {
            let _ = child.kill();
            let _ = child.wait();
            let _ = reader_handle.join();
            return None;
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                let _ = reader_handle.join();
                let data = frame_rx.try_recv().ok()?;
                if !status.success() || data.is_empty() {
                    return None;
                }
                return image::load_from_memory(&data).ok();
            }
            Ok(None) => thread::sleep(Duration::from_millis(5)),
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = reader_handle.join();
                return None;
            }
        }
    }
}

/// continuous rawvideo playback stream that decodes resized frames on a background thread.
pub struct PlaybackStream {
    pub rx: mpsc::Receiver<DynamicImage>,
    stop: Arc<std::sync::atomic::AtomicBool>,
    child: Arc<Mutex<Option<Child>>>,
    worker: Option<JoinHandle<()>>,
    spawn_gate: Arc<(Mutex<bool>, Condvar)>,
}

impl PlaybackStream {
    /// spawns `ffmpeg -re -ss <start> -i <path> -vf <transforms>,fps=8,scale=w:h -f rawvideo -pix_fmt rgb24 pipe:1`.
    /// `disp_w`/`disp_h` are post-rotation dimensions so playback matches the paused preview.
    pub fn spawn(
        path: PathBuf,
        start_sec: f64,
        disp_w: u32,
        disp_h: u32,
        px_w: u32,
        rotation: Rotation,
        flip: Flip,
    ) -> Self {
        let (tx, rx) = mpsc::sync_channel(1);
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let child_slot: Arc<Mutex<Option<Child>>> = Arc::new(Mutex::new(None));

        let (w, h) = preview_frame_dimensions(px_w.min(MAX_PLAYBACK_PX_W), disp_w, disp_h);
        let frame_bytes = (w as usize) * (h as usize) * 3;

        let stop_bg = Arc::clone(&stop);
        let child_bg = Arc::clone(&child_slot);
        let spawn_gate = Arc::new((Mutex::new(false), Condvar::new()));
        let spawn_gate_bg = Arc::clone(&spawn_gate);
        let ss = format_ffmpeg(start_sec);
        let vf = playback_filter(w, h, rotation, flip);

        let worker = thread::spawn(move || {
            let Ok(mut child) = Command::new("ffmpeg")
                .args([
                    "-hide_banner",
                    "-v",
                    "error",
                    "-nostdin",
                    "-re",
                    "-ss",
                    &ss,
                    "-i",
                ])
                .arg(&path)
                .args(["-vf", &vf, "-f", "rawvideo", "-pix_fmt", "rgb24", "pipe:1"])
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
            else {
                if let Ok(mut ready) = spawn_gate_bg.0.lock() {
                    *ready = true;
                    spawn_gate_bg.1.notify_one();
                }
                return;
            };

            let Some(mut stdout) = child.stdout.take() else {
                let _ = child.kill();
                let _ = child.wait();
                if let Ok(mut ready) = spawn_gate_bg.0.lock() {
                    *ready = true;
                    spawn_gate_bg.1.notify_one();
                }
                return;
            };

            if let Ok(mut slot) = child_bg.lock() {
                *slot = Some(child);
            }
            if let Ok(mut ready) = spawn_gate_bg.0.lock() {
                *ready = true;
                spawn_gate_bg.1.notify_one();
            }

            let mut buf = vec![0u8; frame_bytes];
            while !stop_bg.load(std::sync::atomic::Ordering::Relaxed) {
                let mut read = 0;
                while read < frame_bytes && !stop_bg.load(std::sync::atomic::Ordering::Relaxed) {
                    match stdout.read(&mut buf[read..]) {
                        Ok(0) | Err(_) => break,
                        Ok(count) => read += count,
                    }
                }
                if read != frame_bytes {
                    break;
                }
                if let Some(rgb) = image::RgbImage::from_raw(w, h, std::mem::take(&mut buf)) {
                    let frame = DynamicImage::ImageRgb8(rgb);
                    if tx
                        .try_send(frame)
                        .is_err_and(|error| matches!(error, mpsc::TrySendError::Disconnected(_)))
                    {
                        break;
                    }
                    buf = vec![0u8; frame_bytes];
                }
            }

            if let Ok(mut slot) = child_bg.lock()
                && let Some(mut c) = slot.take()
            {
                let _ = c.kill();
                let _ = c.wait();
            }
        });

        Self {
            rx,
            stop,
            child: child_slot,
            worker: Some(worker),
            spawn_gate,
        }
    }
}

fn playback_filter(width: u32, height: u32, rotation: Rotation, flip: Flip) -> String {
    let mut parts = transform_filters(rotation, flip);
    parts.push("fps=8".into());
    parts.push(format!("scale={width}:{height}"));
    parts.join(",")
}

impl Drop for PlaybackStream {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
        if let Ok(mut ready) = self.spawn_gate.0.lock() {
            while !*ready {
                ready = match self.spawn_gate.1.wait(ready) {
                    Ok(ready) => ready,
                    Err(_) => break,
                };
            }
        }
        if let Ok(mut slot) = self.child.lock()
            && let Some(mut c) = slot.take()
        {
            let _ = c.kill();
            let _ = c.wait();
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
mod playback_tests {
    use super::playback_filter;
    use crate::ffmpeg::plan::{Flip, Rotation};

    #[test]
    fn playback_reduces_frame_rate_before_scaling() {
        assert_eq!(
            playback_filter(640, 360, Rotation::None, Flip::None),
            "fps=8,scale=640:360"
        );
    }

    #[test]
    fn playback_applies_transforms_before_fps_and_scale() {
        assert_eq!(
            playback_filter(360, 640, Rotation::Cw90, Flip::Horizontal),
            "transpose=1,hflip,fps=8,scale=360:640"
        );
    }
}
