// state machine for lazyframe. keep mutations boring, reversible, and allergic to hidden global state.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

mod editing;
mod input;
mod playback;
mod render;
mod segments;
mod state;

pub use state::{App, EditPurpose, Prompt, RenderOutcome, RenderProgress, Toast};

use ratatui_image::picker::Picker;
use ratatui_image::protocol::StatefulProtocol;

use crate::action::{Action, Focus, SettingsTab};
use crate::clipboard;
use crate::config::Config;
use crate::error::PlanError;
use crate::ffmpeg::args::{FfmpegCommand, RenderSpec};
use crate::ffmpeg::hwaccel::Capabilities;
use crate::ffmpeg::plan::{
    Container, CropBox, EncodePlan, Encoder, EncoderChoice, Scale, Settings, TimestampSec,
    resolve_plan,
};
use crate::ffmpeg::probe::MediaMeta;
use crate::ffmpeg::quote::join_argv;
use crate::media::cache::{FrameCache, FrameKey};
use crate::media::keyframes::{next_keyframe, prev_keyframe, snap_before};
use crate::media::overlay::apply_crop_overlay;
use crate::media::preview::{MAX_PREVIEW_PX_W, MIN_PREVIEW_PX_W, PreviewWorker};
use crate::theme::{Palette, ThemeKind};
use crate::timecode::format_filename;
use crate::ui::layout::PaneLayout;

/// maximum undo depth so a long session does not eat unbounded memory.
const MAX_UNDO: usize = 128;

/// crop aspect ratio presets cycled with `r`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AspectRatio {
    Free,
    R16x9,
    R9x16,
    R1x1,
    R4x3,
}

impl AspectRatio {
    pub fn next(self) -> Self {
        match self {
            AspectRatio::Free => AspectRatio::R16x9,
            AspectRatio::R16x9 => AspectRatio::R9x16,
            AspectRatio::R9x16 => AspectRatio::R1x1,
            AspectRatio::R1x1 => AspectRatio::R4x3,
            AspectRatio::R4x3 => AspectRatio::Free,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            AspectRatio::Free => "free",
            AspectRatio::R16x9 => "16:9",
            AspectRatio::R9x16 => "9:16",
            AspectRatio::R1x1 => "1:1",
            AspectRatio::R4x3 => "4:3",
        }
    }

    pub fn ratio(self) -> Option<f64> {
        match self {
            AspectRatio::Free => None,
            AspectRatio::R16x9 => Some(16.0 / 9.0),
            AspectRatio::R9x16 => Some(9.0 / 16.0),
            AspectRatio::R1x1 => Some(1.0),
            AspectRatio::R4x3 => Some(4.0 / 3.0),
        }
    }
}

impl App {
    /// builds an `App` for the given probed media file. workers and picker are attached by `main.rs`.
    pub fn new(input_path: PathBuf, meta: MediaMeta, caps: Capabilities, config: Config) -> Self {
        let (status_tx, background_rx) = mpsc::channel();
        let file_name = input_path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| input_path.to_string_lossy().into_owned());
        let theme = ThemeKind::from_config(&config.theme);
        let settings = config.initial_settings(meta.duration_sec);

        let mut app = Self {
            input_path,
            file_name,
            meta,
            caps,
            config,
            settings,
            audio_stream: 0,
            plan: Err(PlanError::InvalidDuration),
            commands: Vec::new(),
            prev_argv_tokens: Vec::new(),
            flashed_tokens: HashSet::new(),
            flash_until: None,
            focus: Focus::Preview,
            settings_tab: SettingsTab::Encode,
            settings_row: 0,
            editing: false,
            edit_buf: String::new(),
            edit_purpose: EditPurpose::SettingsValue,
            selected_segment: None,
            active_profile: None,
            profile_picker_open: false,
            profile_picker_sel: 0,
            filmstrip_enabled: false,
            filmstrip_worker: None,
            filmstrip_cache: crate::media::filmstrip::ThumbnailCache::default(),
            filmstrip_cells: (0..crate::media::filmstrip::FILMSTRIP_SAMPLES)
                .map(|_| None)
                .collect(),
            filmstrip_pending: None,
            filmstrip_pending_since: None,
            filmstrip_failed: vec![false; crate::media::filmstrip::FILMSTRIP_SAMPLES],
            help_open: false,
            show_stderr: false,
            help_scroll: 0,
            help_max_scroll: 0,
            show_cmd: true,
            command_open: false,
            command_scroll: 0,
            command_max_scroll: 0,
            should_quit: false,
            dirty: true,
            playhead: 0.0,
            playing: false,
            last_play_tick: None,
            audio_child: None,
            playback_stream: None,
            effects: {
                let mut mgr = tachyonfx::EffectManager::default();
                let pal = theme.palette();
                mgr.add_effect(tachyonfx::fx::fade_from(
                    pal.bg,
                    pal.bg,
                    (420, tachyonfx::Interpolation::QuadOut),
                ));
                mgr
            },
            last_frame_at: Instant::now(),
            aspect: AspectRatio::Free,
            theme,
            toast: None,
            prompt: None,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            undo_history: Vec::new(),
            redo_history: Vec::new(),
            keyframes: Vec::new(),
            keyframes_ready: false,
            kf_rx: None,
            waveform: Vec::new(),
            waveform_rx: None,
            preview_worker: None,
            frame_cache: FrameCache::default(),
            picker: None,
            image_state: None,
            last_preview_px_w: 640,
            last_preview_req: Instant::now(),
            last_layout: None,
            pending_preview_at: None,
            render_job: None,
            render_progress: None,
            render_outcome: None,
            stderr_on_exit: None,
            background_rx,
            status_tx,
            floor_armed: false,
            last_wheel_at: None,
            last_playback_reseek: None,
            pending_playback_reseek_at: None,
        };
        app.recompute_plan(false);
        app
    }

    /// current resolved color palette.
    pub fn palette(&self) -> Palette {
        self.theme.palette()
    }

    /// displays a transient toast message in the hint row.
    pub fn set_toast(&mut self, text: impl Into<String>, is_error: bool) {
        self.toast = Some(Toast {
            text: text.into(),
            is_error,
            until: Instant::now() + Duration::from_secs(3),
        });
        self.dirty = true;
    }

    /// applies a reversible edit to `Settings`, pushing onto the undo stack if it changed.
    pub fn edit<F: FnOnce(&mut Settings)>(&mut self, f: F) {
        let before = self.settings.clone();
        f(&mut self.settings);
        // clamp trim bounds to file duration and minimum 0.10s gap.
        self.settings.start.0 = self.settings.start.0.clamp(0.0, self.meta.duration_sec);
        self.settings.end.0 = self.settings.end.0.clamp(0.0, self.meta.duration_sec);
        if self.settings.end.0 - self.settings.start.0 < 0.10 {
            if self.settings.start.0 + 0.10 <= self.meta.duration_sec {
                self.settings.end.0 = self.settings.start.0 + 0.10;
            } else {
                self.settings.start.0 = (self.settings.end.0 - 0.10).max(0.0);
            }
        }
        if self.settings != before {
            let prev_rotation = before.rotation;
            let prev_flip = before.flip;
            self.floor_armed = false;
            self.settings.allow_floor_bitrate = false;
            // a manual tweak means the working settings no longer match the applied
            // profile; claiming otherwise in the pane would just confuse people.
            self.active_profile = None;
            self.undo_history.push(state::EditSnapshot {
                settings: before.clone(),
                audio_stream: self.audio_stream,
            });
            self.undo_stack.push(before);
            if self.undo_history.len() > MAX_UNDO {
                self.undo_history.remove(0);
            }
            self.redo_stack.clear();
            self.redo_history.clear();
            self.recompute_plan(true);
            self.refresh_preview_for_transforms(prev_rotation, prev_flip);
            self.refresh_overlay_from_cache();
            self.dirty = true;
        }
    }

    /// when rotation/flip changed, the cached frame is simply the wrong picture:
    /// drop filmstrip state and fetch a fresh transformed preview right away so
    /// the pane updates in the same beat as the settings row.
    pub(crate) fn refresh_preview_for_transforms(
        &mut self,
        prev_rotation: crate::ffmpeg::plan::Rotation,
        prev_flip: crate::ffmpeg::plan::Flip,
    ) {
        if prev_rotation == self.settings.rotation && prev_flip == self.settings.flip {
            return;
        }
        self.filmstrip_cache.clear();
        self.filmstrip_cells = (0..crate::media::filmstrip::FILMSTRIP_SAMPLES)
            .map(|_| None)
            .collect();
        self.filmstrip_pending = None;
        self.filmstrip_pending_since = None;
        self.filmstrip_failed.iter_mut().for_each(|f| *f = false);
        self.image_state = None;
        self.request_preview_now();
        self.dirty = true;
    }

    /// recomputes `plan` and `commands` and diffs argv tokens to highlight changes.
    pub fn recompute_plan(&mut self, highlight_diff: bool) {
        self.plan = resolve_plan(&self.settings, &self.meta, &self.caps);
        let out_path = self.resolve_output_path();
        if let Ok(plan) = &self.plan {
            let spec = RenderSpec {
                input: &self.input_path,
                output: &out_path,
                start_sec: self.settings.start.0,
                duration_sec: self.settings.duration_sec(),
                source_pix_fmt: self.meta.pix_fmt.as_deref(),
                passlog_prefix: None,
                caps: &self.caps,
            };
            self.commands = if self.settings.segments.is_empty() {
                crate::ffmpeg::args::build_commands_with_audio_stream(
                    plan,
                    &spec,
                    self.audio_stream,
                )
            } else {
                // display must show the real job: every segment command, in export order.
                // paths here are the destination names; the render itself writes temps
                // beside them and installs on success, exactly like the inspector shows.
                self.segment_display_commands(&out_path).unwrap_or_else(|| {
                    crate::ffmpeg::args::build_commands_with_audio_stream(
                        plan,
                        &spec,
                        self.audio_stream,
                    )
                })
            };
            let display_argv = self
                .commands
                .last()
                .map(|c| c.argv.clone())
                .unwrap_or_default();
            if highlight_diff && !self.prev_argv_tokens.is_empty() {
                let mut changed = HashSet::new();
                for (i, tok) in display_argv.iter().enumerate() {
                    if self.prev_argv_tokens.get(i) != Some(tok) {
                        changed.insert(i);
                    }
                }
                if !changed.is_empty() {
                    self.flashed_tokens = changed;
                    self.flash_until =
                        Some(Instant::now() + Duration::from_millis(self.config.diff_highlight_ms));
                }
            }
            self.prev_argv_tokens = display_argv;
        } else {
            self.commands.clear();
        }
    }

    /// resolves the final output path from the configured template without overwriting input.
    pub fn resolve_output_path(&self) -> PathBuf {
        let stem = self
            .input_path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "output".into());
        let mode = self
            .plan
            .as_ref()
            .map(EncodePlan::mode_token)
            .unwrap_or("enc");
        let size = match self.settings.target_mb {
            Some(mb) if self.settings.container != Container::Gif => format!("{mb:.1}mb"),
            _ => String::new(),
        };
        let ext = self.settings.container.as_str();

        let raw_name = self
            .config
            .output_template
            .replace("{stem}", &stem)
            .replace("{mode}", mode)
            .replace("{size}", &size)
            .replace("{ext}", ext);

        // collapse repeated underscores and trim stray underscores before the dot.
        let mut collapsed = String::with_capacity(raw_name.len());
        let mut prev_us = false;
        for ch in raw_name.chars() {
            if ch == '_' {
                if !prev_us {
                    collapsed.push(ch);
                }
                prev_us = true;
            } else {
                collapsed.push(ch);
                prev_us = false;
            }
        }
        let cleaned = collapsed.replace("_.", ".");

        let base_dir = if !self.config.output_dir.is_empty() {
            PathBuf::from(&self.config.output_dir)
        } else {
            self.input_path
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .map(Path::to_path_buf)
                .unwrap_or_else(|| PathBuf::from("."))
        };

        let candidate = base_dir.join(&cleaned);
        if candidate == self.input_path {
            let fallback = format!("{stem}_out.{ext}");
            base_dir.join(fallback)
        } else {
            candidate
        }
    }

    /// handles global mouse clicks, drags, and scroll events using the last rendered layout.
    /// advances background channels and expiry timers. called on every 16ms tick.
    pub fn tick(&mut self) {
        let now = Instant::now();

        while let Ok(message) = self.background_rx.try_recv() {
            let is_error = message.starts_with("frame grab failed:")
                || message.starts_with("frame grab failed (");
            self.set_toast(message, is_error);
        }

        self.tick_playback(now);

        if let Some(t) = &self.toast
            && now >= t.until
        {
            self.toast = None;
            self.dirty = true;
        }
        if let Some(until) = self.flash_until
            && now >= until
        {
            self.flash_until = None;
            self.flashed_tokens.clear();
            self.dirty = true;
        }
        self.tick_render(now);

        if let Some(scan) = &self.kf_rx
            && let Ok(list) = scan.rx.try_recv()
        {
            self.keyframes = list;
            self.keyframes_ready = true;
            self.kf_rx = None;
            self.dirty = true;
        }

        if let Some(scan) = &self.waveform_rx
            && let Ok(peaks) = scan.rx.try_recv()
        {
            self.waveform = peaks;
            self.waveform_rx = None;
            self.dirty = true;
        }

        self.tick_filmstrip();

        if let Some(at) = self.pending_preview_at
            && now >= at
        {
            self.pending_preview_at = None;
            self.request_preview_now();
        }

        let mut got_preview = false;
        if let Some(worker) = &self.preview_worker {
            while let Ok(res) = worker.rx.try_recv() {
                if res.generation == worker.latest_generation() {
                    self.frame_cache.insert(res.key, res.image);
                    got_preview = true;
                }
            }
        }
        if got_preview && !self.playing {
            self.refresh_overlay_from_cache();
            self.dirty = true;
        }
    }

    fn trigger_focus_effect(&mut self) {
        let pal = self.palette();
        let rect = match (self.last_layout, self.focus) {
            (Some(l), Focus::Preview) => Some(l.preview),
            (Some(l), Focus::Settings) => Some(l.settings),
            (Some(l), Focus::Timeline) => Some(l.timeline),
            (None, _) => None,
        };
        if let Some(area) = rect {
            self.effects.add_effect(
                tachyonfx::fx::fade_from(
                    pal.overlay_bg,
                    pal.bg,
                    (180, tachyonfx::Interpolation::QuadOut),
                )
                .with_area(area),
            );
        }
    }

    /// records the preview width chosen by the pane layout. the paused worker
    /// and playback stream both quantize to this same even width.
    pub fn set_preview_px_width(&mut self, px_w: u32) {
        let px_w = px_w.clamp(MIN_PREVIEW_PX_W, MAX_PREVIEW_PX_W) & !1;
        if px_w == self.last_preview_px_w {
            return;
        }
        self.last_preview_px_w = px_w;
        if !self.playing {
            self.pending_preview_at =
                Some(Instant::now() + Duration::from_millis(self.config.scrub_debounce_ms));
        }
        self.dirty = true;
    }

    pub fn set_playhead(&mut self, t: f64) {
        let clamped = t.clamp(0.0, self.meta.duration_sec);
        if (clamped - self.playhead).abs() > 0.0001 {
            self.playhead = clamped;
            let now = Instant::now();
            if self.playing {
                self.pending_preview_at = None;
                self.request_playback_reseek(now);
            } else {
                self.pending_preview_at =
                    Some(now + Duration::from_millis(self.config.scrub_debounce_ms));
            }
            self.dirty = true;
        }
    }

    /// cache key for the frame at the playhead under current transform settings.
    fn playhead_frame_key(&self) -> FrameKey {
        FrameKey::with_transform(
            self.playhead,
            self.last_preview_px_w,
            self.settings.rotation,
            self.settings.flip,
        )
    }

    pub fn request_preview_now(&mut self) {
        if self.meta.is_audio_only() || self.playing {
            return;
        }
        let key = self.playhead_frame_key();
        if self.frame_cache.get(key).is_some() {
            self.refresh_overlay_from_cache();
            self.dirty = true;
            return;
        }
        let (disp_w, disp_h) =
            crate::ffmpeg::plan::transformed_dimensions(&self.meta, self.settings.rotation);
        if let Some(worker) = self.preview_worker.as_mut() {
            worker.request(
                self.playhead,
                self.last_preview_px_w,
                self.settings.rotation,
                self.settings.flip,
                disp_w,
                disp_h,
            );
        }
    }

    fn refresh_overlay_from_cache(&mut self) {
        if self.meta.is_audio_only() || self.playing {
            return;
        }
        let Some(picker) = self.picker.as_ref() else {
            return;
        };
        let accent_rgb = self.palette().preview_accent_rgb;
        let key = self.playhead_frame_key();
        let Some(raw) = self.frame_cache.get(key) else {
            return;
        };
        // cached frames are post-transform, so the crop overlay maps in display space.
        let (disp_w, disp_h) =
            crate::ffmpeg::plan::transformed_dimensions(&self.meta, self.settings.rotation);
        let img = if let Some(crop) = self.settings.crop {
            apply_crop_overlay(raw, crop, disp_w, disp_h, accent_rgb)
        } else {
            raw.clone()
        };
        self.image_state = Some(picker.new_resize_protocol(img));
    }

    fn grab_frame(&mut self) {
        if self.meta.is_audio_only() {
            self.set_toast("no video stream to grab", true);
            return;
        }
        let stem = self
            .input_path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "frame".into());
        let ext = if self.config.frame_grab_format == "webp" && self.caps.has_libwebp {
            "webp"
        } else {
            "png"
        };
        let out_name = format!("{stem}_{}.{ext}", format_filename(self.playhead));
        let out_path = self
            .input_path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."))
            .join(&out_name);
        let input = self.input_path.clone();
        let ss = crate::timecode::format_ffmpeg(self.playhead);
        let crop = self.settings.crop;
        let rotation = self.settings.rotation;
        let flip = self.settings.flip;
        let (disp_w, disp_h) = crate::ffmpeg::plan::transformed_dimensions(&self.meta, rotation);
        let tx = self.status_tx.clone();
        std::thread::spawn(move || {
            let mut cmd = std::process::Command::new("ffmpeg");
            cmd.args([
                "-hide_banner",
                "-v",
                "error",
                "-nostdin",
                "-n",
                "-ss",
                &ss,
                "-i",
            ])
            .arg(&input)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped());
            // a grab should look like the preview it came from: transforms, then crop.
            let mut vf_parts = crate::ffmpeg::plan::transform_filters(rotation, flip);
            if let Some(c) = crop {
                let c = c.clamped_to(disp_w, disp_h).even_aligned();
                vf_parts.push(format!("crop={}:{}:{}:{}", c.w, c.h, c.x, c.y));
            }
            if !vf_parts.is_empty() {
                let vf = vf_parts.join(",");
                cmd.args(["-vf", &vf]);
            }
            let result = cmd.args(["-frames:v", "1"]).arg(&out_path).output();
            let message = match result {
                Ok(output) if output.status.success() => format!("saved {}", out_path.display()),
                Ok(output) => {
                    let detail = String::from_utf8_lossy(&output.stderr);
                    let detail = detail.lines().rev().find(|line| !line.trim().is_empty());
                    match detail {
                        Some(line) => format!("frame grab failed: {}", line.trim()),
                        None => format!("frame grab failed (ffmpeg exit {})", output.status),
                    }
                }
                Err(error) => format!("frame grab failed: {error}"),
            };
            let _ = tx.send(message);
        });
        self.set_toast(format!("saving {out_name}"), false);
    }

    pub fn command_text(&self) -> String {
        self.commands
            .iter()
            .map(|command| format!("{}:\n{}", command.label, join_argv(&command.argv)))
            .collect::<Vec<_>>()
            .join("\n\n")
    }
}
