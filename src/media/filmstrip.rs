// on-demand timeline filmstrip: one background worker decodes small frames on request.
// i keep it latest-wins like the preview worker, because a strip that lags behind
// scrubbing would show thumbnails for positions nobody is looking at anymore.

use std::collections::{HashMap, VecDeque};
use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use image::DynamicImage;

use crate::ffmpeg::plan::{Flip, Rotation, transform_filters};
use crate::timecode::format_ffmpeg;

/// number of evenly spaced samples shown in the strip. eight keeps each cell
/// wide enough to read at 80 columns without decoding dozens of frames.
pub const FILMSTRIP_SAMPLES: usize = 8;
/// decode width for strip thumbnails. the strip is decorative navigation, not a preview.
pub const FILMSTRIP_PX_W: u32 = 192;

/// timestamp for sample slot `index` of `count` spread across the whole file.
/// centers land at (i + 0.5) / count so the first and last cells are not blank edge frames.
pub fn sample_time(index: usize, count: usize, duration_sec: f64) -> f64 {
    if count == 0 || !duration_sec.is_finite() || duration_sec <= 0.0 {
        return 0.0;
    }
    let frac = (index as f64 + 0.5) / count as f64;
    (frac * duration_sec).clamp(0.0, duration_sec.max(0.0))
}

/// decoded thumbnail plus the slot it belongs to.
pub struct ThumbnailResult {
    pub generation: u64,
    pub index: usize,
    pub image: DynamicImage,
}

struct PendingThumbnail {
    generation: u64,
    index: usize,
    time_sec: f64,
    rotation: Rotation,
    flip: Flip,
}

struct SharedSlot {
    pending: Mutex<Option<PendingThumbnail>>,
    cv: Condvar,
    shutdown: Mutex<bool>,
}

/// handle to the single background thumbnail decoder thread.
pub struct FilmstripWorker {
    shared: Arc<SharedSlot>,
    pub rx: mpsc::Receiver<ThumbnailResult>,
    next_gen: u64,
    worker: Option<JoinHandle<()>>,
}

impl FilmstripWorker {
    /// spawns the decoder thread for `path`.
    pub fn spawn(path: PathBuf) -> Self {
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
                if let Some(image) =
                    decode_thumbnail(&path, req.time_sec, req.rotation, req.flip, &shared_bg)
                {
                    let _ = tx.send(ThumbnailResult {
                        generation: req.generation,
                        index: req.index,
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

    /// queues a thumbnail request, replacing any older pending one.
    pub fn request(&mut self, index: usize, time_sec: f64, rotation: Rotation, flip: Flip) -> u64 {
        let generation = self.next_gen;
        self.next_gen = self.next_gen.saturating_add(1);
        if let Ok(mut slot) = self.shared.pending.lock() {
            *slot = Some(PendingThumbnail {
                generation,
                index,
                time_sec: time_sec.max(0.0),
                rotation,
                flip,
            });
            self.shared.cv.notify_one();
        }
        generation
    }

    /// latest generation sent, so the ui can drop stale results.
    pub fn latest_generation(&self) -> u64 {
        self.next_gen.saturating_sub(1)
    }
}

impl Drop for FilmstripWorker {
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

fn decode_thumbnail(
    path: &PathBuf,
    time_sec: f64,
    rotation: Rotation,
    flip: Flip,
    shared: &SharedSlot,
) -> Option<DynamicImage> {
    let ss = format_ffmpeg(time_sec);
    // thumbnails carry the same transforms as the preview so the strip never
    // shows a different orientation than the frame the user is editing.
    let mut vf_parts = transform_filters(rotation, flip);
    vf_parts.push(format!("scale={FILMSTRIP_PX_W}:-2"));
    let vf = vf_parts.join(",");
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
    let (tx, rx) = mpsc::sync_channel(1);
    let reader = thread::spawn(move || {
        let mut bytes = Vec::with_capacity(32 * 1024);
        let _ = stdout.read_to_end(&mut bytes);
        let _ = tx.send(bytes);
    });

    // abort as soon as a newer request lands, same contract as the preview decoder.
    loop {
        if shared.pending.lock().is_ok_and(|g| g.is_some())
            || shared.shutdown.lock().is_ok_and(|s| *s)
        {
            let _ = child.kill();
            let _ = child.wait();
            let _ = reader.join();
            return None;
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                let _ = reader.join();
                let data = rx.try_recv().ok()?;
                if !status.success() || data.is_empty() {
                    return None;
                }
                return image::load_from_memory(&data).ok();
            }
            Ok(None) => thread::sleep(Duration::from_millis(5)),
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = reader.join();
                return None;
            }
        }
    }
}

struct ThumbEntry {
    image: DynamicImage,
    bytes: usize,
}

/// bounded cache keyed by sample slot. the strip has a fixed slot count, so this is
/// less an lru than a safety bound against pathological slot counts later.
pub struct ThumbnailCache {
    max_frames: usize,
    max_bytes: usize,
    cur_bytes: usize,
    entries: HashMap<usize, ThumbEntry>,
    order: VecDeque<usize>,
}

impl Default for ThumbnailCache {
    fn default() -> Self {
        Self::new(32, 48 * 1024 * 1024)
    }
}

impl ThumbnailCache {
    /// creates a cache with explicit frame and byte limits.
    pub fn new(max_frames: usize, max_bytes: usize) -> Self {
        Self {
            max_frames: max_frames.max(1),
            max_bytes: max_bytes.max(1),
            cur_bytes: 0,
            entries: HashMap::new(),
            order: VecDeque::new(),
        }
    }

    /// fetches a thumbnail and promotes it to most-recently-used.
    pub fn get(&mut self, index: usize) -> Option<&DynamicImage> {
        if !self.entries.contains_key(&index) {
            return None;
        }
        self.order.retain(|k| *k != index);
        self.order.push_back(index);
        self.entries.get(&index).map(|e| &e.image)
    }

    /// inserts a thumbnail, evicting least-recently-used entries until both budgets hold.
    pub fn insert(&mut self, index: usize, image: DynamicImage) {
        let bytes = (image.width() as usize)
            .saturating_mul(image.height() as usize)
            .saturating_mul(4);
        if let Some(old) = self.entries.remove(&index) {
            self.cur_bytes = self.cur_bytes.saturating_sub(old.bytes);
            self.order.retain(|k| *k != index);
        }
        if bytes > self.max_bytes {
            return;
        }
        while self.entries.len() >= self.max_frames || self.cur_bytes + bytes > self.max_bytes {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            if let Some(evicted) = self.entries.remove(&oldest) {
                self.cur_bytes = self.cur_bytes.saturating_sub(evicted.bytes);
            }
        }
        self.cur_bytes += bytes;
        self.entries.insert(index, ThumbEntry { image, bytes });
        self.order.push_back(index);
    }

    /// number of cached thumbnails.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// true when no thumbnails are cached.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// drops everything; used when rotation/flip changes make cached thumbs stale.
    pub fn clear(&mut self) {
        self.entries.clear();
        self.order.clear();
        self.cur_bytes = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_times_are_centered_and_bounded() {
        assert_eq!(sample_time(0, 8, 80.0), 5.0);
        assert_eq!(sample_time(7, 8, 80.0), 75.0);
        assert_eq!(sample_time(0, 0, 80.0), 0.0);
        assert!(sample_time(3, 8, f64::NAN) == 0.0);
    }

    #[test]
    fn thumbnail_cache_evicts_oldest() {
        let mut cache = ThumbnailCache::new(2, 1024 * 1024);
        let img = DynamicImage::new_rgba8(8, 8);
        cache.insert(0, img.clone());
        cache.insert(1, img.clone());
        assert!(cache.get(0).is_some());
        cache.insert(2, img);
        assert!(cache.get(0).is_some());
        assert!(cache.get(1).is_none());
        assert!(cache.get(2).is_some());
    }
}
