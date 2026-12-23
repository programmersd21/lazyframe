use super::*;
use crate::ffmpeg::plan::{TimeRange, TimestampSec};
use crate::media::filmstrip::{FILMSTRIP_SAMPLES, sample_time};

// segment list editing and filmstrip state progression.
// segments live inside Settings so undo covers them; the selection cursor is app
// state because loading a segment into start/end is navigation, not an edit recipe.

impl App {
    fn current_range(&self) -> Option<TimeRange> {
        TimeRange::new(self.settings.start.0, self.settings.end.0)
    }

    fn segment_conflict(&self, candidate: TimeRange, exclude: Option<usize>) -> bool {
        self.settings
            .segments
            .iter()
            .enumerate()
            .any(|(i, seg)| Some(i) != exclude && seg.overlaps(candidate))
    }

    pub(super) fn add_segment(&mut self) {
        let Some(range) = self.current_range() else {
            self.set_toast("trim range too short for a segment", true);
            return;
        };
        if range.validate(self.meta.duration_sec).is_err() {
            self.set_toast("segment outside file bounds", true);
            return;
        }
        if self.segment_conflict(range, None) {
            self.set_toast("segment overlaps an existing one", true);
            return;
        }
        self.edit(|s| s.segments.push(range));
        self.selected_segment = Some(self.settings.segments.len() - 1);
        self.set_toast(
            format!(
                "segment {} added · {:.1}s",
                self.settings.segments.len(),
                range.duration_sec()
            ),
            false,
        );
    }

    pub(super) fn update_segment(&mut self) {
        let Some(selected) = self.selected_segment else {
            self.set_toast("no segment selected · ,/. picks one", true);
            return;
        };
        let Some(range) = self.current_range() else {
            self.set_toast("trim range too short for a segment", true);
            return;
        };
        if range.validate(self.meta.duration_sec).is_err() {
            self.set_toast("segment outside file bounds", true);
            return;
        }
        if self.segment_conflict(range, Some(selected)) {
            self.set_toast("segment overlaps an existing one", true);
            return;
        }
        self.edit(|s| {
            if let Some(slot) = s.segments.get_mut(selected) {
                *slot = range;
            }
        });
        self.set_toast(
            format!(
                "segment {} updated · {:.1}s",
                selected + 1,
                range.duration_sec()
            ),
            false,
        );
    }

    pub(super) fn remove_segment(&mut self) {
        let Some(selected) = self.selected_segment else {
            self.set_toast("no segment selected · ,/. picks one", true);
            return;
        };
        self.edit(|s| {
            if selected < s.segments.len() {
                s.segments.remove(selected);
            }
        });
        self.selected_segment = if self.settings.segments.is_empty() {
            None
        } else {
            Some(selected.min(self.settings.segments.len() - 1))
        };
        self.set_toast("segment removed", false);
    }

    pub(super) fn select_segment(&mut self, delta: i32) {
        let len = self.settings.segments.len();
        if len == 0 {
            self.set_toast("no segments yet · a adds the current range", true);
            return;
        }
        let current = self.selected_segment.unwrap_or(0) as i32;
        let next = (current + delta).rem_euclid(len as i32) as usize;
        self.selected_segment = Some(next);
        let range = self.settings.segments[next];
        self.edit(|s| {
            s.start = TimestampSec(range.start_sec());
            s.end = TimestampSec(range.end_sec());
        });
        self.set_playhead(range.start_sec());
        self.set_toast(
            format!(
                "segment {}/{} · {:.1}s–{:.1}s · A saves edits here",
                next + 1,
                len,
                range.start_sec(),
                range.end_sec()
            ),
            false,
        );
    }

    pub(super) fn move_segment(&mut self, delta: i32) {
        let Some(selected) = self.selected_segment else {
            self.set_toast("no segment selected · ,/. picks one", true);
            return;
        };
        let target = selected as i32 + delta;
        if target < 0 || target as usize >= self.settings.segments.len() {
            self.set_toast("segment already at the edge", true);
            return;
        }
        let target = target as usize;
        self.edit(|s| s.segments.swap(selected, target));
        self.selected_segment = Some(target);
        self.set_toast(format!("segment moved to position {}", target + 1), false);
    }

    pub(super) fn toggle_segment_concat(&mut self) {
        self.edit(|s| s.segment_concat = !s.segment_concat);
        self.set_toast(
            if self.settings.segment_concat {
                "segments export: one concatenated file"
            } else {
                "segments export: separate files"
            },
            false,
        );
    }

    /// commands shown in the inspector/cmd row while segments exist. built with
    /// destination paths (not render temps) so what the user reads is the final shape.
    pub(super) fn segment_display_commands(
        &self,
        single_out: &Path,
    ) -> Option<Vec<crate::ffmpeg::args::FfmpegCommand>> {
        let settings = &self.settings;
        let ext = settings.container.as_str();
        let parent = single_out
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));
        if settings.segment_concat {
            let stem = single_out
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| "output".into());
            let parts_dir = parent.join(format!(".{stem}.lazyframe-parts"));
            let list_path = parts_dir.join("concat.txt");
            let export = crate::ffmpeg::segments::build_concat_export(
                settings,
                &self.meta,
                &self.caps,
                self.audio_stream,
                &self.input_path,
                &parts_dir,
                ext,
                &list_path,
                single_out,
                single_out,
                None,
            )
            .ok()?;
            Some(export.commands)
        } else {
            let finals = crate::ffmpeg::segments::segment_final_paths(
                &self.input_path,
                &parent,
                ext,
                settings.segments.len(),
            );
            let pairs: Vec<(PathBuf, PathBuf)> =
                finals.into_iter().map(|f| (f.clone(), f)).collect();
            let export = crate::ffmpeg::segments::build_separate_export(
                settings,
                &self.meta,
                &self.caps,
                self.audio_stream,
                &self.input_path,
                &pairs,
                None,
            )
            .ok()?;
            Some(export.commands)
        }
    }

    pub(super) fn toggle_filmstrip(&mut self) {
        if self.meta.is_audio_only() {
            self.set_toast("filmstrip needs a video stream", true);
            return;
        }
        if self.picker.is_none() {
            self.set_toast("filmstrip needs image preview (not --no-preview)", true);
            return;
        }
        self.filmstrip_enabled = !self.filmstrip_enabled;
        if self.filmstrip_enabled {
            // a fresh enable is a fresh chance: forget which samples failed last time.
            self.filmstrip_failed.iter_mut().for_each(|f| *f = false);
            // rebuild visible cells from anything already cached this session.
            for idx in 0..FILMSTRIP_SAMPLES {
                if let (Some(picker), Some(img)) =
                    (self.picker.as_ref(), self.filmstrip_cache.get(idx).cloned())
                {
                    self.filmstrip_cells[idx] = Some(picker.new_resize_protocol(img));
                }
            }
            self.set_toast("filmstrip on", false);
        } else {
            self.filmstrip_pending = None;
            self.set_toast("filmstrip off", false);
        }
        self.dirty = true;
    }

    /// filmstrip progression: drain finished thumbnails, then queue the next
    /// missing sample. one in flight at a time keeps the worker's latest-wins
    /// slot from discarding work the strip is about to need.
    pub(super) fn tick_filmstrip(&mut self) {
        if !self.filmstrip_enabled || self.meta.is_audio_only() {
            return;
        }
        let mut results = Vec::new();
        let mut latest_generation = 0u64;
        if let Some(worker) = self.filmstrip_worker.as_ref() {
            latest_generation = worker.latest_generation();
            while let Ok(result) = worker.rx.try_recv() {
                if result.generation == latest_generation {
                    results.push(result);
                }
            }
        }
        let mut got = false;
        for result in results {
            let idx = result.index;
            if idx >= FILMSTRIP_SAMPLES {
                continue;
            }
            self.filmstrip_cache.insert(idx, result.image);
            if let (Some(picker), Some(img)) =
                (self.picker.as_ref(), self.filmstrip_cache.get(idx).cloned())
            {
                self.filmstrip_cells[idx] = Some(picker.new_resize_protocol(img));
            }
            if matches!(self.filmstrip_pending, Some((_, pending_idx)) if pending_idx == idx) {
                self.filmstrip_pending = None;
                self.filmstrip_pending_since = None;
            }
            got = true;
        }
        if got {
            self.dirty = true;
        }

        // a decode that never answers (corrupt input, exotic codec) must not stall
        // the strip: after a few seconds the sample is marked failed for this enable.
        let pending_expired = matches!(
            (self.filmstrip_pending, self.filmstrip_pending_since),
            (Some(_), Some(since)) if since.elapsed() > Duration::from_secs(5)
        );
        if pending_expired
            && let Some((_, idx)) = self.filmstrip_pending
            && let Some(failed) = self.filmstrip_failed.get_mut(idx)
        {
            *failed = true;
            self.filmstrip_pending = None;
            self.filmstrip_pending_since = None;
        }

        let pending_live = matches!(
            self.filmstrip_pending,
            Some((generation, _)) if generation == latest_generation && latest_generation > 0
        );
        if !pending_live {
            self.filmstrip_pending = None;
            self.filmstrip_pending_since = None;
            if let Some(worker) = self.filmstrip_worker.as_mut() {
                for idx in 0..FILMSTRIP_SAMPLES {
                    let failed = self.filmstrip_failed.get(idx).copied().unwrap_or(false);
                    if !failed && self.filmstrip_cache.get(idx).is_none() {
                        let time = sample_time(idx, FILMSTRIP_SAMPLES, self.meta.duration_sec);
                        let generation =
                            worker.request(idx, time, self.settings.rotation, self.settings.flip);
                        self.filmstrip_pending = Some((generation, idx));
                        self.filmstrip_pending_since = Some(Instant::now());
                        break;
                    }
                }
            }
        }
    }
}
