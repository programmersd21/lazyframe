// latest-wins background preview frame decoder using ffmpeg image2pipe.
// holding h/l must never spawn a pileup of ffmpeg processes, so a single worker owns the slot.

use std::io::Read;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::thread;
use std::time::Duration;

use image::DynamicImage;

use crate::media::cache::FrameKey;
use crate::timecode::format_ffmpeg;

/// request sent from the ui to the preview worker.
#[derive(Debug, Clone)]
pub struct PreviewRequest {
    pub generation: u64,
    pub time_sec: f64,
    pub px_w: u32,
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
}

impl PreviewWorker {
    /// spawns the preview decoder thread for `path`.
    pub fn spawn(path: PathBuf) -> Self {
        let shared = Arc::new(SharedSlot {
            pending: Mutex::new(None),
            cv: Condvar::new(),
            shutdown: Mutex::new(false),
        });
        let (tx, rx) = mpsc::channel();
        let shared_bg = Arc::clone(&shared);

        thread::spawn(move || {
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

                if let Some(image) = decode_frame(&path, req.time_sec, req.px_w, &shared_bg) {
                    let key = FrameKey::new(req.time_sec, req.px_w);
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
        }
    }

    /// submits a request, overwriting any older pending request.
    pub fn request(&mut self, time_sec: f64, px_w: u32) -> u64 {
        let clamped_w = px_w.clamp(64, 960);
        let req_gen = self.next_gen;
        self.next_gen = self.next_gen.saturating_add(1);
        if let Ok(mut slot) = self.shared.pending.lock() {
            *slot = Some(PreviewRequest {
                generation: req_gen,
                time_sec: time_sec.max(0.0),
                px_w: clamped_w,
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
        self.shared.cv.notify_all();
    }
}

fn decode_frame(
    path: &PathBuf,
    time_sec: f64,
    px_w: u32,
    shared: &SharedSlot,
) -> Option<DynamicImage> {
    let ss = format_ffmpeg(time_sec);
    let vf = format!("scale={px_w}:-2");
    // -ss before -i keeps scrubbing responsive without decoding from frame 0.
    let mut child = Command::new("ffmpeg")
        .args(["-hide_banner", "-v", "error", "-ss", &ss, "-i"])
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
    let mut bytes = Vec::with_capacity(64 * 1024);
    let reader_handle = thread::spawn(move || {
        let _ = stdout.read_to_end(&mut bytes);
        bytes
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
                let data = reader_handle.join().ok()?;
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

/// continuous rawvideo playback stream that pre-builds `StatefulProtocol` on a background thread.
pub struct PlaybackStream {
    pub rx: mpsc::Receiver<ratatui_image::protocol::StatefulProtocol>,
    stop: Arc<std::sync::atomic::AtomicBool>,
    child: Arc<Mutex<Option<Child>>>,
}

impl PlaybackStream {
    /// spawns `ffmpeg -re -ss <start> -i <path> -vf scale=w:h,fps=15 -f rawvideo -pix_fmt rgb24 pipe:1`.
    pub fn spawn(
        path: PathBuf,
        start_sec: f64,
        src_w: u32,
        src_h: u32,
        px_w: u32,
        picker: ratatui_image::picker::Picker,
    ) -> Self {
        let (tx, rx) = mpsc::channel();
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let child_slot: Arc<Mutex<Option<Child>>> = Arc::new(Mutex::new(None));

        let w = px_w.clamp(320, 800) & !1;
        let h = if src_w > 0 && src_h > 0 {
            (((w as f64 * src_h as f64) / src_w as f64).round() as u32 & !1).max(2)
        } else {
            (w * 9 / 16) & !1
        };
        let frame_bytes = (w as usize) * (h as usize) * 3;

        let stop_bg = Arc::clone(&stop);
        let child_bg = Arc::clone(&child_slot);
        let ss = format_ffmpeg(start_sec);
        let vf = format!("scale={w}:{h},fps=15");

        thread::spawn(move || {
            let Ok(mut child) = Command::new("ffmpeg")
                .args(["-hide_banner", "-v", "error", "-re", "-ss", &ss, "-i"])
                .arg(&path)
                .args(["-vf", &vf, "-f", "rawvideo", "-pix_fmt", "rgb24", "pipe:1"])
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
            else {
                return;
            };

            let Some(mut stdout) = child.stdout.take() else {
                let _ = child.kill();
                let _ = child.wait();
                return;
            };

            if let Ok(mut slot) = child_bg.lock() {
                *slot = Some(child);
            }

            let mut buf = vec![0u8; frame_bytes];
            while !stop_bg.load(std::sync::atomic::Ordering::Relaxed) {
                if stdout.read_exact(&mut buf).is_err() {
                    break;
                }
                if let Some(rgb) = image::RgbImage::from_raw(w, h, buf.clone()) {
                    let proto = picker.new_resize_protocol(DynamicImage::ImageRgb8(rgb));
                    if tx.send(proto).is_err() {
                        break;
                    }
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
        }
    }
}

impl Drop for PlaybackStream {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
        if let Ok(mut slot) = self.child.lock()
            && let Some(mut c) = slot.take()
        {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}
