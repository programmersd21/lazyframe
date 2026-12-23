// bounded lru cache for decoded preview frames.
// crop is intentionally excluded from the key so panning a crop box never refetches from ffmpeg.

use std::collections::{HashMap, VecDeque};

use image::DynamicImage;

/// maximum number of decoded frames kept in memory.
pub const MAX_CACHE_FRAMES: usize = 48;
/// maximum total raw pixel bytes kept in memory (96 mb).
pub const MAX_CACHE_BYTES: usize = 96 * 1024 * 1024;

/// cache key bucketed at 100ms precision and target preview width.
/// the transform bits matter because rotating a frame changes the picture itself;
/// without them the cache would happily serve yesterday's unrotated frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FrameKey {
    pub bucket_100ms: u64,
    pub px_w: u32,
    pub transform: u8,
}

impl FrameKey {
    /// builds an untransformed key from timestamp in seconds and preview pixel width.
    pub fn new(time_sec: f64, px_w: u32) -> Self {
        let bucket_100ms = (time_sec.max(0.0) * 10.0).round() as u64;
        Self {
            bucket_100ms,
            px_w,
            transform: 0,
        }
    }

    /// builds a key for a rotated/flipped preview frame.
    pub fn with_transform(
        time_sec: f64,
        px_w: u32,
        rotation: crate::ffmpeg::plan::Rotation,
        flip: crate::ffmpeg::plan::Flip,
    ) -> Self {
        use crate::ffmpeg::plan::{Flip, Rotation};
        let rot_bits = match rotation {
            Rotation::None => 0u8,
            Rotation::Cw90 => 1,
            Rotation::Rot180 => 2,
            Rotation::Ccw90 => 3,
        };
        let flip_bits = match flip {
            Flip::None => 0u8,
            Flip::Horizontal => 1,
            Flip::Vertical => 2,
            Flip::Both => 3,
        };
        let bucket_100ms = (time_sec.max(0.0) * 10.0).round() as u64;
        Self {
            bucket_100ms,
            px_w,
            transform: (rot_bits << 2) | flip_bits,
        }
    }
}

struct CacheEntry {
    image: DynamicImage,
    bytes: usize,
}

/// bounded lru frame cache enforcing both frame-count and byte-budget caps.
pub struct FrameCache {
    max_frames: usize,
    max_bytes: usize,
    cur_bytes: usize,
    entries: HashMap<FrameKey, CacheEntry>,
    order: VecDeque<FrameKey>,
}

impl Default for FrameCache {
    fn default() -> Self {
        Self::new(MAX_CACHE_FRAMES, MAX_CACHE_BYTES)
    }
}

impl FrameCache {
    /// creates a cache with explicit frame and byte limits (used directly by unit tests).
    pub fn new(max_frames: usize, max_bytes: usize) -> Self {
        Self {
            max_frames: max_frames.max(1),
            max_bytes: max_bytes.max(1),
            cur_bytes: 0,
            entries: HashMap::new(),
            order: VecDeque::new(),
        }
    }

    /// fetches a frame and promotes it to most-recently-used.
    pub fn get(&mut self, key: FrameKey) -> Option<&DynamicImage> {
        if !self.entries.contains_key(&key) {
            return None;
        }
        self.promote(key);
        self.entries.get(&key).map(|e| &e.image)
    }

    /// inserts a frame, evicting least-recently-used entries until both budgets hold.
    pub fn insert(&mut self, key: FrameKey, image: DynamicImage) {
        let bytes = estimate_bytes(&image);
        if let Some(old) = self.entries.remove(&key) {
            self.cur_bytes = self.cur_bytes.saturating_sub(old.bytes);
            self.order.retain(|k| *k != key);
        }

        // a single frame larger than the whole budget should not thrash existing cache state.
        if bytes > self.max_bytes {
            return;
        }

        while self.entries.len() >= self.max_frames || self.cur_bytes + bytes > self.max_bytes {
            if let Some(oldest) = self.order.pop_front() {
                if let Some(evicted) = self.entries.remove(&oldest) {
                    self.cur_bytes = self.cur_bytes.saturating_sub(evicted.bytes);
                }
            } else {
                break;
            }
        }

        self.cur_bytes += bytes;
        self.entries.insert(key, CacheEntry { image, bytes });
        self.order.push_back(key);
    }

    /// number of cached frames.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// true when no frames are cached.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// approximate total bytes currently held by cached frames.
    pub fn bytes(&self) -> usize {
        self.cur_bytes
    }

    fn promote(&mut self, key: FrameKey) {
        self.order.retain(|k| *k != key);
        self.order.push_back(key);
    }
}

fn estimate_bytes(img: &DynamicImage) -> usize {
    (img.width() as usize)
        .saturating_mul(img.height() as usize)
        .saturating_mul(4)
}
