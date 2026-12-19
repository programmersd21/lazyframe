// state machine for lazyframe. keep mutations boring, reversible, and allergic to hidden global state.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use ratatui_image::picker::Picker;
use ratatui_image::protocol::StatefulProtocol;

use crate::action::{Action, Focus, SettingsTab};
use crate::clipboard;
use crate::config::Config;
use crate::error::PlanError;
use crate::ffmpeg::args::{FfmpegCommand, RenderSpec, build_commands};
use crate::ffmpeg::hwaccel::Capabilities;
use crate::ffmpeg::plan::{
    Container, CropBox, EncodePlan, Encoder, EncoderChoice, RateControl, Scale, Settings,
    TimestampSec, VideoPlan, resolve_plan,
};
use crate::ffmpeg::probe::MediaMeta;
use crate::ffmpeg::quote::join_argv;
use crate::ffmpeg::runner::{RenderEvent, RenderJob};
use crate::media::cache::{FrameCache, FrameKey};
use crate::media::keyframes::{next_keyframe, prev_keyframe, snap_before};
use crate::media::overlay::apply_crop_overlay;
use crate::media::preview::{MAX_PREVIEW_PX_W, MIN_PREVIEW_PX_W, PreviewWorker};
use crate::theme::{Palette, ThemeKind};
use crate::timecode::format_filename;
use crate::ui::layout::PaneLayout;

/// maximum undo depth so a long session does not eat unbounded memory.
const MAX_UNDO: usize = 128;

fn render_nonce() -> u128 {
    use std::time::SystemTime;
    SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0)
}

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

/// confirmation prompt shown in the hint row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Prompt {
    Overwrite(PathBuf),
    QuitDuringRender,
}

/// live render progress shown in the cmd row.
#[derive(Debug, Clone)]
pub struct RenderProgress {
    pub fraction: f64,
    pub speed: Option<String>,
    pub fps: Option<String>,
    pub size_bytes: Option<u64>,
    pub eta_secs: Option<u64>,
    pub pass: u8,
    pub passes: u8,
}

/// transient cmd-row outcome state after a render ends.
#[derive(Debug, Clone)]
pub enum RenderOutcome {
    Done {
        filename: String,
        size_bytes: u64,
        until: Instant,
    },
    Failed {
        reason: String,
        stderr_tail: Vec<String>,
    },
}

/// transient toast shown in the hint row.
#[derive(Debug, Clone)]
pub struct Toast {
    pub text: String,
    pub is_error: bool,
    pub until: Instant,
}

/// main application state owned by the tui loop.
pub struct App {
    pub input_path: PathBuf,
    pub file_name: String,
    pub meta: MediaMeta,
    pub caps: Capabilities,
    pub config: Config,
    pub settings: Settings,
    pub plan: Result<EncodePlan, PlanError>,
    pub commands: Vec<FfmpegCommand>,
    pub prev_argv_tokens: Vec<String>,
    pub flashed_tokens: HashSet<usize>,
    pub flash_until: Option<Instant>,
    pub focus: Focus,
    pub settings_tab: SettingsTab,
    pub settings_row: usize,
    pub editing: bool,
    pub edit_buf: String,
    pub help_open: bool,
    pub show_stderr: bool,
    pub help_scroll: usize,
    pub help_max_scroll: usize,
    pub show_cmd: bool,
    pub should_quit: bool,
    pub dirty: bool,
    pub playhead: f64,
    pub playing: bool,
    pub last_play_tick: Option<Instant>,
    pub audio_child: Option<std::process::Child>,
    pub playback_stream: Option<crate::media::preview::PlaybackStream>,
    pub effects: tachyonfx::EffectManager<()>,
    pub last_frame_at: Instant,
    pub aspect: AspectRatio,
    pub theme: ThemeKind,
    pub toast: Option<Toast>,
    pub prompt: Option<Prompt>,
    pub undo_stack: Vec<Settings>,
    pub redo_stack: Vec<Settings>,
    pub keyframes: Vec<f64>,
    pub keyframes_ready: bool,
    pub kf_rx: Option<crate::media::task::BackgroundTask<Vec<f64>>>,
    pub waveform: Vec<f32>,
    pub waveform_rx: Option<crate::media::task::BackgroundTask<Vec<f32>>>,
    pub preview_worker: Option<PreviewWorker>,
    pub frame_cache: FrameCache,
    pub picker: Option<Picker>,
    pub image_state: Option<StatefulProtocol>,
    pub last_preview_px_w: u32,
    pub last_preview_req: Instant,
    pub last_layout: Option<PaneLayout>,
    pub pending_preview_at: Option<Instant>,
    pub render_job: Option<RenderJob>,
    pub render_progress: Option<RenderProgress>,
    pub render_outcome: Option<RenderOutcome>,
    pub stderr_on_exit: Option<String>,
    background_rx: mpsc::Receiver<String>,
    status_tx: mpsc::Sender<String>,
    floor_armed: bool,
    last_wheel_at: Option<Instant>,
    last_playback_reseek: Option<Instant>,
    pending_playback_reseek_at: Option<Instant>,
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
            help_open: false,
            show_stderr: false,
            help_scroll: 0,
            help_max_scroll: 0,
            show_cmd: true,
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
            self.floor_armed = false;
            self.settings.allow_floor_bitrate = false;
            self.undo_stack.push(before);
            if self.undo_stack.len() > MAX_UNDO {
                self.undo_stack.remove(0);
            }
            self.redo_stack.clear();
            self.recompute_plan(true);
            self.refresh_overlay_from_cache();
            self.dirty = true;
        }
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
            self.commands = build_commands(plan, &spec);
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
    pub fn handle_mouse(&mut self, mouse: ratatui::crossterm::event::MouseEvent) {
        use ratatui::crossterm::event::{MouseButton, MouseEventKind};

        if self.editing || self.prompt.is_some() {
            return;
        }
        if self.help_open || self.show_stderr {
            match mouse.kind {
                MouseEventKind::Down(MouseButton::Left) => {
                    self.help_open = false;
                    self.show_stderr = false;
                    self.help_scroll = 0;
                    self.dirty = true;
                }
                MouseEventKind::ScrollUp if self.help_open => {
                    self.handle_action(Action::HelpScroll(-3));
                }
                MouseEventKind::ScrollDown if self.help_open => {
                    self.handle_action(Action::HelpScroll(3));
                }
                _ => {}
            }
            return;
        }

        let Some(layout) = self.last_layout else {
            return;
        };
        let (col, row) = (mouse.column, mouse.row);
        let in_rect = |r: ratatui::layout::Rect| {
            col >= r.x && col < r.x + r.width && row >= r.y && row < r.y + r.height
        };

        match mouse.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                if in_rect(layout.timeline) {
                    self.focus = Focus::Timeline;
                    self.scrub_to_timeline_col(col, layout.timeline);
                } else if in_rect(layout.settings) {
                    self.focus = Focus::Settings;
                    // clicking the encode/audio labels on the top border switches tabs.
                    if row == layout.settings.y {
                        let rel_x = col.saturating_sub(layout.settings.x);
                        if (12..=20).contains(&rel_x) {
                            self.settings_tab = SettingsTab::Encode;
                            self.settings_row = 0;
                        } else if (21..=29).contains(&rel_x) {
                            self.settings_tab = SettingsTab::Audio;
                            self.settings_row = 0;
                        }
                    } else {
                        let inner_row = row.saturating_sub(layout.settings.y + 1) as usize;
                        if self.settings_tab == SettingsTab::Encode {
                            let mapped = match inner_row {
                                1 => Some(0),
                                2 => Some(1),
                                5 => Some(2),
                                6 => Some(3),
                                7 => Some(4),
                                8 => Some(5),
                                9 => Some(6),
                                10 => Some(7),
                                _ => None,
                            };
                            if let Some(r) = mapped {
                                if self.settings_row == r {
                                    self.handle_action(Action::SettingsChange(1));
                                } else {
                                    self.settings_row = r;
                                }
                            }
                        } else {
                            let max = self.settings_row_count().saturating_sub(1);
                            let r = inner_row.min(max);
                            if self.settings_row == r {
                                self.handle_action(Action::SettingsChange(1));
                            } else {
                                self.settings_row = r;
                            }
                        }
                    }
                    self.dirty = true;
                } else if in_rect(layout.preview) {
                    if self.focus == Focus::Preview {
                        self.handle_action(Action::TogglePlay);
                    } else {
                        self.focus = Focus::Preview;
                    }
                    self.dirty = true;
                } else if let Some(cmd_rect) = layout.cmd
                    && in_rect(cmd_rect)
                {
                    self.handle_action(Action::CopyCmd);
                }
            }
            MouseEventKind::Down(MouseButton::Right) => {
                if in_rect(layout.settings) {
                    self.focus = Focus::Settings;
                    self.handle_action(Action::SettingsChange(-1));
                }
            }
            MouseEventKind::Drag(MouseButton::Left) => {
                if in_rect(layout.timeline) {
                    self.focus = Focus::Timeline;
                    self.scrub_to_timeline_col(col, layout.timeline);
                }
            }
            MouseEventKind::ScrollUp => {
                let now = Instant::now();
                if in_rect(layout.settings) {
                    if self.wheel_allowed(now, Duration::from_millis(45)) {
                        self.focus = Focus::Settings;
                        self.handle_action(Action::SettingsUp);
                    }
                } else if self.wheel_allowed(now, self.scrub_wheel_interval()) {
                    self.handle_action(Action::ScrubFrames(-1));
                }
            }
            MouseEventKind::ScrollDown => {
                let now = Instant::now();
                if in_rect(layout.settings) {
                    if self.wheel_allowed(now, Duration::from_millis(45)) {
                        self.focus = Focus::Settings;
                        self.handle_action(Action::SettingsDown);
                    }
                } else if self.wheel_allowed(now, self.scrub_wheel_interval()) {
                    self.handle_action(Action::ScrubFrames(1));
                }
            }
            _ => {}
        }
    }

    fn wheel_allowed(&mut self, now: Instant, min_interval: Duration) -> bool {
        if let Some(last) = self.last_wheel_at
            && now.duration_since(last) < min_interval
        {
            return false;
        }
        self.last_wheel_at = Some(now);
        true
    }

    fn scrub_wheel_interval(&self) -> Duration {
        let fps = if self.meta.fps.is_finite() && self.meta.fps > 0.0 {
            self.meta.fps.clamp(1.0, 1000.0)
        } else {
            30.0
        };
        Duration::from_secs_f64((1.0 / fps).max(0.05))
    }

    fn scrub_to_timeline_col(&mut self, col: u16, rect: ratatui::layout::Rect) {
        let Some(frac) = crate::ui::timeline_pane::timeline_fraction(rect, col) else {
            return;
        };
        let target = (frac * self.meta.duration_sec).clamp(0.0, self.meta.duration_sec);
        self.set_playhead(target);
    }

    /// executes one mapped user action.
    pub fn handle_action(&mut self, action: Action) {
        match action {
            Action::FocusPane(f) => {
                if self.focus != f {
                    self.focus = f;
                    self.trigger_focus_effect();
                }
                self.dirty = true;
            }
            Action::FocusNext => {
                self.focus = self.focus.next();
                self.trigger_focus_effect();
                self.dirty = true;
            }
            Action::FocusPrev => {
                self.focus = self.focus.prev();
                self.trigger_focus_effect();
                self.dirty = true;
            }
            Action::SetIn => {
                let mut t = self.playhead;
                if self.settings.keyframe_snap
                    && self.keyframes_ready
                    && !self.keyframes.is_empty()
                    && let Some(kf) = snap_before(&self.keyframes, t)
                {
                    t = kf;
                }
                self.edit(|s| s.start = TimestampSec(t));
            }
            Action::SetOut => {
                let t = self.playhead;
                self.edit(|s| s.end = TimestampSec(t));
            }
            Action::ResetIn => self.edit(|s| s.start = TimestampSec(0.0)),
            Action::ResetOut => {
                let d = self.meta.duration_sec;
                self.edit(|s| s.end = TimestampSec(d));
            }
            Action::JumpPrevKeyframe => {
                if self.keyframes_ready
                    && let Some(kf) = prev_keyframe(&self.keyframes, self.playhead)
                {
                    self.set_playhead(kf);
                }
            }
            Action::JumpNextKeyframe => {
                if self.keyframes_ready
                    && let Some(kf) = next_keyframe(&self.keyframes, self.playhead)
                {
                    self.set_playhead(kf);
                }
            }
            Action::JumpIn => self.set_playhead(self.settings.start.0),
            Action::JumpOut => self.set_playhead(self.settings.end.0),
            Action::JumpInOrOut => {
                let to_in = (self.playhead - self.settings.start.0).abs()
                    > (self.playhead - self.settings.end.0).abs();
                let target = if to_in {
                    self.settings.start.0
                } else {
                    self.settings.end.0
                };
                self.set_playhead(target);
            }
            Action::ScrubFrames(n) => {
                let fps = self.meta.fps.max(1.0);
                self.set_playhead(self.playhead + (n as f64) / fps);
            }
            Action::ScrubCoarse(n) => {
                self.set_playhead(self.playhead + (n as f64) * self.config.coarse_step_sec);
            }
            Action::TogglePlay => {
                if self.meta.is_audio_only() && !self.meta.has_audio() {
                    self.set_toast("nothing to play", true);
                } else if self.playing {
                    self.stop_playback();
                } else {
                    self.start_playback();
                }
            }
            Action::ToggleCmd => {
                self.show_cmd = !self.show_cmd;
                self.dirty = true;
            }
            Action::ToggleSnap => {
                self.edit(|s| s.keyframe_snap = !s.keyframe_snap);
            }
            Action::ToggleCrop => self.toggle_crop(),
            Action::CropPan(dx, dy) => self.pan_crop(dx, dy),
            Action::CropResize(dw, dh) => self.resize_crop(dw, dh),
            Action::CropCycleAspect => self.cycle_crop_aspect(),
            Action::CropReset => {
                self.aspect = AspectRatio::Free;
                if self.settings.crop.is_some() {
                    let (w, h) = (self.meta.width, self.meta.height);
                    self.edit(|s| s.crop = Some(CropBox { x: 0, y: 0, w, h }.even_aligned()));
                    self.set_toast("crop reset", false);
                }
            }
            Action::GrabFrame => self.grab_frame(),
            Action::CopyCmd => {
                let text = self
                    .commands
                    .iter()
                    .map(|c| join_argv(&c.argv))
                    .collect::<Vec<_>>()
                    .join(" && ");
                if text.is_empty() {
                    self.set_toast("no command to copy", true);
                } else if clipboard::copy_text(&text) {
                    self.set_toast("copied cmd", false);
                } else {
                    self.stderr_on_exit = Some(
                        "ERROR: Cannot read 'clipboard' (this model does not support image input). Please copy the command manually.".to_string(),
                    );
                    self.set_toast("clipboard unavailable, printed on exit", true);
                }
            }
            Action::StartRender => self.request_render(),
            Action::CancelRender => {
                if let Some(job) = self.render_job.as_ref() {
                    job.cancel();
                    self.set_toast("cancelling render", false);
                }
            }
            Action::Undo => {
                if let Some(prev) = self.undo_stack.pop() {
                    let cur = std::mem::replace(&mut self.settings, prev);
                    self.redo_stack.push(cur);
                    self.recompute_plan(true);
                    self.refresh_overlay_from_cache();
                    self.dirty = true;
                } else {
                    self.set_toast("nothing to undo", false);
                }
            }
            Action::Redo => {
                if let Some(next) = self.redo_stack.pop() {
                    let cur = std::mem::replace(&mut self.settings, next);
                    self.undo_stack.push(cur);
                    self.recompute_plan(true);
                    self.refresh_overlay_from_cache();
                    self.dirty = true;
                } else {
                    self.set_toast("nothing to redo", false);
                }
            }
            Action::NextTheme => {
                self.theme = self.theme.next();
                let pal = self.palette();
                self.config.theme = self.theme.as_str().to_string();
                if let Err(error) = self.config.save_theme(self.theme.as_str()) {
                    self.set_toast(error.to_string(), true);
                }
                self.effects.add_effect(tachyonfx::fx::sweep_in(
                    tachyonfx::Motion::LeftToRight,
                    30,
                    8,
                    pal.bg,
                    (1200, tachyonfx::Interpolation::SineOut),
                ));
                self.refresh_overlay_from_cache();
                self.set_toast(format!("theme {}", self.theme.as_str()), false);
            }
            Action::ToggleHelp => {
                if matches!(self.render_outcome, Some(RenderOutcome::Failed { .. }))
                    && !self.help_open
                {
                    self.show_stderr = !self.show_stderr;
                } else {
                    self.help_open = !self.help_open;
                    if self.help_open {
                        self.help_scroll = 0;
                    }
                }
                self.dirty = true;
            }
            Action::CloseOverlay => {
                self.help_open = false;
                self.show_stderr = false;
                self.help_scroll = 0;
                self.dirty = true;
            }
            Action::HelpScroll(delta) => {
                if self.help_open {
                    let next = if delta < 0 {
                        self.help_scroll
                            .saturating_sub(delta.unsigned_abs() as usize)
                    } else {
                        self.help_scroll.saturating_add(delta as usize)
                    };
                    self.help_scroll = next.min(self.help_max_scroll);
                    self.dirty = true;
                }
            }
            Action::Quit => {
                if self.render_job.is_some() {
                    self.prompt = Some(Prompt::QuitDuringRender);
                    self.dirty = true;
                } else {
                    self.should_quit = true;
                }
            }
            Action::ConfirmYes => {
                if let Some(p) = self.prompt.take() {
                    match p {
                        Prompt::QuitDuringRender => {
                            if let Some(job) = self.render_job.take() {
                                job.cancel();
                            }
                            self.should_quit = true;
                        }
                        Prompt::Overwrite(out_path) => self.spawn_render(out_path),
                    }
                }
                self.dirty = true;
            }
            Action::ConfirmNo => {
                self.prompt = None;
                self.dirty = true;
            }
            Action::SettingsUp => {
                self.settings_row = self.settings_row.saturating_sub(1);
                self.dirty = true;
            }
            Action::SettingsDown => {
                let max = self.settings_row_count().saturating_sub(1);
                self.settings_row = (self.settings_row + 1).min(max);
                self.dirty = true;
            }
            Action::SettingsTabEncode => {
                self.settings_tab = SettingsTab::Encode;
                self.settings_row = 0;
                self.dirty = true;
            }
            Action::SettingsTabAudio => {
                self.settings_tab = SettingsTab::Audio;
                self.settings_row = 0;
                self.dirty = true;
            }
            Action::SettingsToggleStripMeta => {
                self.edit(|s| s.strip_metadata = !s.strip_metadata);
            }
            Action::SettingsCyclePreset => self.cycle_size_preset(),
            Action::SettingsChange(dir) => self.change_setting(dir, false),
            Action::SettingsChangeCoarse(dir) => self.change_setting(dir, true),
            Action::SettingsStartEdit => {
                self.editing = true;
                self.edit_buf.clear();
                self.dirty = true;
            }
            Action::EditChar(c) => {
                if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+' | ':' | ' ') {
                    self.edit_buf.push(c);
                    self.dirty = true;
                }
            }
            Action::EditBackspace => {
                self.edit_buf.pop();
                self.dirty = true;
            }
            Action::EditCancel => {
                self.editing = false;
                self.edit_buf.clear();
                self.dirty = true;
            }
            Action::EditConfirm => {
                let val = self.edit_buf.trim().to_string();
                self.editing = false;
                self.edit_buf.clear();
                self.apply_typed_value(&val);
                self.dirty = true;
            }
        }
    }

    /// advances background channels and expiry timers. called on every 16ms tick.
    pub fn tick(&mut self) {
        let now = Instant::now();

        while let Ok(message) = self.background_rx.try_recv() {
            let is_error = message.starts_with("frame grab failed:")
                || message.starts_with("frame grab failed (");
            self.set_toast(message, is_error);
        }

        if self.playing {
            let last = self.last_play_tick.unwrap_or(now);
            let dt = now.duration_since(last).as_secs_f64();
            self.last_play_tick = Some(now);
            if dt > 0.0 {
                let next = self.playhead + dt;
                if next >= self.settings.end.0 {
                    self.playhead = self.settings.start.0;
                    self.last_playback_reseek = Some(now);
                    self.pending_playback_reseek_at = None;
                    self.restart_playback_at_playhead();
                } else {
                    self.playhead = next.clamp(0.0, self.meta.duration_sec);
                }
            }
        }

        if self.playing
            && let Some(at) = self.pending_playback_reseek_at
            && now >= at
        {
            self.pending_playback_reseek_at = None;
            self.last_playback_reseek = Some(now);
            self.restart_playback_at_playhead();
        }

        let latest_frame = self.playback_stream.as_ref().and_then(|stream| {
            let mut latest = None;
            while let Ok(frame) = stream.rx.try_recv() {
                latest = Some(frame);
            }
            latest
        });
        if let Some(raw) = latest_frame
            && let Some(picker) = self.picker.as_ref()
        {
            let img = if let Some(crop) = self.settings.crop {
                apply_crop_overlay(
                    &raw,
                    crop,
                    self.meta.width,
                    self.meta.height,
                    self.palette().preview_accent_rgb,
                )
            } else {
                raw
            };
            self.image_state = Some(picker.new_resize_protocol(img));
            self.dirty = true;
        }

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
        if let Some(RenderOutcome::Done { until, .. }) = &self.render_outcome
            && now >= *until
        {
            self.render_outcome = None;
            self.dirty = true;
        }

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

        let mut finished_job = false;
        let mut cancelled_toast = false;
        if let Some(job) = &self.render_job {
            while let Ok(ev) = job.rx.try_recv() {
                match ev {
                    RenderEvent::Progress {
                        fraction,
                        speed,
                        fps,
                        size_bytes,
                        eta_secs,
                        pass,
                        passes,
                    } => {
                        self.render_progress = Some(RenderProgress {
                            fraction,
                            speed,
                            fps,
                            size_bytes,
                            eta_secs,
                            pass,
                            passes,
                        });
                    }
                    RenderEvent::Finished { output, size_bytes } => {
                        let filename = output
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_else(|| output.to_string_lossy().into_owned());
                        self.render_outcome = Some(RenderOutcome::Done {
                            filename,
                            size_bytes,
                            until: Instant::now() + Duration::from_secs(6),
                        });
                        self.render_progress = None;
                        finished_job = true;
                    }
                    RenderEvent::Cancelled => {
                        self.render_progress = None;
                        cancelled_toast = true;
                        finished_job = true;
                    }
                    RenderEvent::Failed {
                        reason,
                        stderr_tail,
                    } => {
                        self.render_outcome = Some(RenderOutcome::Failed {
                            reason,
                            stderr_tail,
                        });
                        self.render_progress = None;
                        finished_job = true;
                    }
                }
                self.dirty = true;
            }
        }
        if cancelled_toast {
            self.set_toast("render cancelled", false);
        }
        if finished_job {
            self.render_job = None;
        }
    }

    pub fn start_playback(&mut self) {
        let now = Instant::now();
        self.playing = true;
        self.last_play_tick = Some(now);
        self.pending_preview_at = None;
        self.last_playback_reseek = Some(now);
        self.pending_playback_reseek_at = None;
        self.restart_playback_at_playhead();
        self.dirty = true;
    }

    pub fn stop_playback(&mut self) {
        self.playing = false;
        self.last_play_tick = None;
        self.playback_stream = None;
        self.pending_playback_reseek_at = None;
        self.last_playback_reseek = None;
        self.pending_preview_at = None;
        self.stop_audio();
        self.request_preview_now();
        self.dirty = true;
    }

    fn can_play_video(&self) -> bool {
        !self.meta.is_audio_only() && self.picker.is_some()
    }

    fn restart_playback_at_playhead(&mut self) {
        self.restart_audio_at(self.playhead);
        if self.can_play_video() {
            self.playback_stream = Some(crate::media::preview::PlaybackStream::spawn(
                self.input_path.clone(),
                self.playhead,
                self.meta.width,
                self.meta.height,
                self.last_preview_px_w,
            ));
        } else {
            self.playback_stream = None;
        }
    }

    fn request_playback_reseek(&mut self, now: Instant) {
        const MIN_RESEEK: Duration = Duration::from_millis(120);
        let earliest = self.last_playback_reseek.map(|last| last + MIN_RESEEK);
        if let Some(at) = earliest
            && now < at
        {
            self.pending_playback_reseek_at = Some(at);
            return;
        }
        self.last_playback_reseek = Some(now);
        self.pending_playback_reseek_at = None;
        self.restart_playback_at_playhead();
    }

    fn restart_audio_at(&mut self, time_sec: f64) {
        self.stop_audio();
        if !self.meta.has_audio() || self.settings.mute {
            return;
        }
        let ss = crate::timecode::format_ffmpeg(time_sec);
        let child = std::process::Command::new("ffplay")
            .args([
                "-nodisp",
                "-autoexit",
                "-loglevel",
                "quiet",
                "-nostdin",
                "-ss",
                &ss,
            ])
            .arg(&self.input_path)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
        if let Ok(c) = child {
            self.audio_child = Some(c);
        }
    }

    fn stop_audio(&mut self) {
        if let Some(mut c) = self.audio_child.take() {
            let _ = c.kill();
            let _ = c.wait();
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

    pub fn request_preview_now(&mut self) {
        if self.meta.is_audio_only() || self.playing {
            return;
        }
        let key = FrameKey::new(self.playhead, self.last_preview_px_w);
        if self.frame_cache.get(key).is_some() {
            self.refresh_overlay_from_cache();
            self.dirty = true;
            return;
        }
        if let Some(worker) = self.preview_worker.as_mut() {
            worker.request(self.playhead, self.last_preview_px_w);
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
        let key = FrameKey::new(self.playhead, self.last_preview_px_w);
        let Some(raw) = self.frame_cache.get(key) else {
            return;
        };
        let img = if let Some(crop) = self.settings.crop {
            apply_crop_overlay(raw, crop, self.meta.width, self.meta.height, accent_rgb)
        } else {
            raw.clone()
        };
        self.image_state = Some(picker.new_resize_protocol(img));
    }

    fn toggle_crop(&mut self) {
        if self.meta.is_audio_only() {
            self.set_toast("no video stream to crop", true);
            return;
        }
        if self.settings.crop.is_some() {
            self.aspect = AspectRatio::Free;
            self.edit(|s| s.crop = None);
            self.set_toast("crop off", false);
        } else {
            let (w, h) = (self.meta.width, self.meta.height);
            self.aspect = AspectRatio::Free;
            self.edit(|s| s.crop = Some(CropBox { x: 0, y: 0, w, h }.even_aligned()));
            self.set_toast("crop on · r aspect · hjkl pan · HJKL resize", false);
        }
    }

    fn pan_crop(&mut self, dx: i32, dy: i32) {
        let Some(c) = self.settings.crop else {
            return;
        };
        let step =
            ((((self.meta.width.min(self.meta.height) as f64) * 0.01).round() as u32).max(2)) & !1;
        let (sw, sh) = (self.meta.width, self.meta.height);
        let max_x = sw.saturating_sub(c.w);
        let max_y = sh.saturating_sub(c.h);
        let nx = (c.x as i64 + dx as i64 * step as i64).clamp(0, max_x as i64) as u32;
        let ny = (c.y as i64 + dy as i64 * step as i64).clamp(0, max_y as i64) as u32;
        self.edit(|s| {
            s.crop = Some(
                CropBox {
                    x: nx,
                    y: ny,
                    w: c.w,
                    h: c.h,
                }
                .clamped_to(sw, sh),
            );
        });
    }

    fn resize_crop(&mut self, dw: i32, dh: i32) {
        let Some(c) = self.settings.crop else {
            return;
        };
        let step = (((self.meta.width.min(self.meta.height) as f64) * 0.02)
            .round()
            .max(4.0) as u32)
            & !1;
        let (sw, sh) = (self.meta.width, self.meta.height);
        let (nw, nh) = resized_crop_size(c, (sw, sh), self.aspect.ratio(), (dw, dh), step);
        self.edit(|s| {
            s.crop = Some(
                CropBox {
                    x: c.x,
                    y: c.y,
                    w: nw,
                    h: nh,
                }
                .clamped_to(sw, sh),
            );
        });
    }

    fn cycle_crop_aspect(&mut self) {
        if self.meta.is_audio_only() {
            self.set_toast("no video stream to crop", true);
            return;
        }
        self.aspect = self.aspect.next();
        let (sw, sh) = (self.meta.width, self.meta.height);
        if let Some(r) = self.aspect.ratio() {
            let crop = centered_aspect_crop(sw, sh, r);
            self.edit(|s| s.crop = Some(crop));
        }
        self.set_toast(format!("aspect {}", self.aspect.label()), false);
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
            if let Some(c) = crop {
                let c = c.even_aligned();
                cmd.args(["-vf", &format!("crop={}:{}:{}:{}", c.w, c.h, c.x, c.y)]);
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

    fn request_render(&mut self) {
        if self.render_job.is_some() {
            self.set_toast("render already running", false);
            return;
        }
        if let Err(PlanError::TargetTooSmall { min_mb }) = self.plan {
            if !self.floor_armed {
                self.floor_armed = true;
                self.set_toast(
                    format!("target too small (min ~{min_mb:.1} mb), enter again for floor"),
                    true,
                );
                return;
            }
            self.settings.allow_floor_bitrate = true;
            self.recompute_plan(false);
        }
        let out_path = self.resolve_output_path();
        if self.config.confirm_overwrite && out_path.exists() {
            self.prompt = Some(Prompt::Overwrite(out_path));
            self.dirty = true;
            return;
        }
        self.spawn_render(out_path);
    }

    fn spawn_render(&mut self, final_output: PathBuf) {
        let Ok(plan) = self.plan.clone() else {
            return;
        };
        let parent = final_output
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));
        let stem = final_output
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "out".into());
        let ext = final_output
            .extension()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.settings.container.as_str().into());
        // A per-render name prevents two app instances (or a stale crashed render) from
        // writing the same temporary file. Keep it beside the destination for atomic rename.
        let temp_output = parent.join(format!(
            ".{stem}.lazyframe-{}-{}.part.{ext}",
            std::process::id(),
            render_nonce()
        ));

        let is_two_pass = matches!(
            plan.video,
            VideoPlan::Encode {
                rate: RateControl::TwoPass(_),
                ..
            }
        );
        let passlog_dir = if is_two_pass {
            let dir = std::env::temp_dir().join(format!("lazyframe-2pass-{}", std::process::id()));
            let _ = std::fs::create_dir_all(&dir);
            Some(dir)
        } else {
            None
        };
        let passlog_prefix = passlog_dir.as_ref().map(|d| d.join("lf2pass"));

        let spec = RenderSpec {
            input: &self.input_path,
            output: &temp_output,
            start_sec: self.settings.start.0,
            duration_sec: self.settings.duration_sec(),
            source_pix_fmt: self.meta.pix_fmt.as_deref(),
            passlog_prefix,
            caps: &self.caps,
        };
        let cmds = build_commands(&plan, &spec);
        self.render_outcome = None;
        self.render_progress = Some(RenderProgress {
            fraction: 0.0,
            speed: None,
            fps: None,
            size_bytes: None,
            eta_secs: None,
            pass: 1,
            passes: cmds.len() as u8,
        });
        self.render_job = Some(RenderJob::spawn(
            cmds,
            temp_output,
            final_output,
            passlog_dir,
            self.settings.duration_sec(),
        ));
        self.dirty = true;
    }

    pub fn settings_row_count(&self) -> usize {
        match self.settings_tab {
            SettingsTab::Encode => 8,
            SettingsTab::Audio => 5,
        }
    }

    pub fn active_preset_label(&self) -> Option<&str> {
        let target = self.settings.target_mb?;
        self.config
            .presets
            .iter()
            .find(|p| (p.mb - target).abs() < 0.05)
            .map(|p| p.label.as_str())
    }

    fn cycle_size_preset(&mut self) {
        if self.config.presets.is_empty() {
            self.set_toast("no size presets configured", true);
            return;
        }
        let current = self.settings.target_mb.and_then(|target| {
            self.config
                .presets
                .iter()
                .position(|preset| (preset.mb - target).abs() < 0.05)
        });
        let next = match current {
            Some(i) if i + 1 < self.config.presets.len() => Some(i + 1),
            Some(_) => None,
            None => Some(0),
        };
        let chosen = next.and_then(|i| {
            self.config
                .presets
                .get(i)
                .map(|preset| (preset.label.clone(), preset.mb))
        });
        let next_mb = chosen.as_ref().map(|(_, mb)| *mb);
        self.edit(|s| s.target_mb = next_mb);
        if let Some((label, mb)) = chosen {
            self.set_toast(format!("size preset {label} · {mb:.1}mb"), false);
        } else {
            self.set_toast("size preset off", false);
        }
    }

    fn change_setting(&mut self, dir: i32, coarse: bool) {
        match self.settings_tab {
            SettingsTab::Encode => match self.settings_row {
                0 => {
                    let cur = Container::ALL
                        .iter()
                        .position(|c| *c == self.settings.container)
                        .unwrap_or(0) as i32;
                    let len = Container::ALL.len() as i32;
                    let next = Container::ALL[(cur + dir).rem_euclid(len) as usize];
                    self.edit(|s| s.container = next);
                }
                1 => {
                    let mut choices = vec![EncoderChoice::Auto, EncoderChoice::Copy];
                    for e in self.caps.available_encoders() {
                        choices.push(EncoderChoice::Specific(e));
                    }
                    let cur = choices
                        .iter()
                        .position(|c| *c == self.settings.encoder)
                        .unwrap_or(0) as i32;
                    let next = choices[(cur + dir).rem_euclid(choices.len() as i32) as usize];
                    self.edit(|s| s.encoder = next);
                }
                2 => {
                    const RES: [Option<u32>; 7] = [
                        None,
                        Some(2160),
                        Some(1440),
                        Some(1080),
                        Some(720),
                        Some(480),
                        Some(360),
                    ];
                    let cur_h = match self.settings.scale {
                        Some(Scale::Height(h)) => Some(h),
                        _ => None,
                    };
                    let cur = RES.iter().position(|r| *r == cur_h).unwrap_or(0) as i32;
                    let next = RES[(cur + dir).rem_euclid(RES.len() as i32) as usize];
                    self.edit(|s| s.scale = next.map(Scale::Height));
                }
                3 => {
                    const FPS: [Option<u32>; 7] = [
                        None,
                        Some(60),
                        Some(30),
                        Some(24),
                        Some(15),
                        Some(12),
                        Some(10),
                    ];
                    let cur = FPS
                        .iter()
                        .position(|f| *f == self.settings.fps)
                        .unwrap_or(0) as i32;
                    let next = FPS[(cur + dir).rem_euclid(FPS.len() as i32) as usize];
                    self.edit(|s| s.fps = next);
                }
                4 => self.toggle_crop(),
                5 => {
                    let step = if coarse { 5.0 } else { 0.5 };
                    self.edit(|s| {
                        let base = s.target_mb.unwrap_or(10.0);
                        let v = base + (dir as f64) * step;
                        s.target_mb = if v <= 0.1 {
                            None
                        } else {
                            Some((v * 10.0).round() / 10.0)
                        };
                    });
                }
                6 => {
                    let step = if coarse { 5 } else { 1 };
                    self.edit(|s| {
                        let base = s.crf.unwrap_or(Encoder::X264.default_crf()) as i32;
                        s.crf = Some((base + dir * step).clamp(0, 51) as u8);
                    });
                }
                7 => {
                    self.edit(|s| s.strip_metadata = !s.strip_metadata);
                }
                _ => {}
            },
            SettingsTab::Audio => match self.settings_row {
                0 => self.edit(|s| s.mute = !s.mute),
                1 => {
                    const BR: [u32; 7] = [64, 96, 128, 160, 192, 256, 320];
                    let cur = BR
                        .iter()
                        .position(|b| *b == self.settings.audio_bitrate_kbps)
                        .unwrap_or(2) as i32;
                    let next = BR[(cur + dir).rem_euclid(BR.len() as i32) as usize];
                    self.edit(|s| s.audio_bitrate_kbps = next);
                }
                2 => {
                    let step = if coarse { 3.0 } else { 0.5 };
                    self.edit(|s| s.gain_db = (s.gain_db + (dir as f32) * step).clamp(-20.0, 20.0));
                }
                3 => {
                    let step = if coarse { 1.0 } else { 0.25 };
                    self.edit(|s| s.fade_in = (s.fade_in + (dir as f64) * step).clamp(0.0, 30.0));
                }
                4 => {
                    let step = if coarse { 1.0 } else { 0.25 };
                    self.edit(|s| s.fade_out = (s.fade_out + (dir as f64) * step).clamp(0.0, 30.0));
                }
                _ => {}
            },
        }
    }

    fn apply_typed_value(&mut self, raw: &str) {
        let val = raw.trim();
        if val.is_empty() {
            return;
        }
        let lower = val.to_ascii_lowercase();
        let applied = match self.settings_tab {
            SettingsTab::Encode => match self.settings_row {
                0 => {
                    if let Some(container) = Container::parse(&lower) {
                        self.edit(|s| s.container = container);
                        true
                    } else {
                        false
                    }
                }
                1 => {
                    let normalized = lower.replace(' ', "_");
                    if let Some(choice) =
                        EncoderChoice::parse(&lower).or_else(|| EncoderChoice::parse(&normalized))
                    {
                        self.edit(|s| s.encoder = choice);
                        true
                    } else {
                        false
                    }
                }
                2 => {
                    if let Some(scale) = parse_scale_typed(&lower) {
                        self.edit(|s| s.scale = scale);
                        true
                    } else {
                        false
                    }
                }
                3 => {
                    if let Ok(fps) = val.parse::<u32>()
                        && (1..=240).contains(&fps)
                    {
                        self.edit(|s| s.fps = Some(fps));
                        true
                    } else {
                        false
                    }
                }
                4 => {
                    let (sw, sh) = (self.meta.width, self.meta.height);
                    if let Some(crop) = parse_crop_typed(&lower, sw, sh) {
                        self.edit(|s| s.crop = crop);
                        true
                    } else {
                        false
                    }
                }
                5 => {
                    if matches!(lower.as_str(), "off" | "none" | "auto") {
                        self.edit(|s| s.target_mb = None);
                        true
                    } else if let Ok(mb) = val.parse::<f64>()
                        && mb.is_finite()
                        && (0.1..=1_000_000.0).contains(&mb)
                    {
                        self.edit(|s| s.target_mb = Some(mb));
                        true
                    } else {
                        false
                    }
                }
                6 => {
                    if let Ok(crf) = val.parse::<u8>()
                        && crf <= 51
                    {
                        self.edit(|s| s.crf = Some(crf));
                        true
                    } else {
                        false
                    }
                }
                7 => {
                    if let Some(value) = parse_bool_typed(&lower) {
                        self.edit(|s| s.strip_metadata = value);
                        true
                    } else {
                        false
                    }
                }
                _ => false,
            },
            SettingsTab::Audio => match self.settings_row {
                0 => {
                    if let Some(value) = parse_bool_typed(&lower) {
                        self.edit(|s| s.mute = value);
                        true
                    } else {
                        false
                    }
                }
                1 => {
                    if let Ok(kbps) = val.parse::<u32>()
                        && (1..=512).contains(&kbps)
                    {
                        self.edit(|s| s.audio_bitrate_kbps = kbps);
                        true
                    } else {
                        false
                    }
                }
                2 => {
                    if let Ok(db) = val.parse::<f32>()
                        && db.is_finite()
                    {
                        self.edit(|s| s.gain_db = db.clamp(-20.0, 20.0));
                        true
                    } else {
                        false
                    }
                }
                3 => {
                    if let Ok(sec) = val.parse::<f64>()
                        && sec.is_finite()
                    {
                        self.edit(|s| s.fade_in = sec.clamp(0.0, 30.0));
                        true
                    } else {
                        false
                    }
                }
                4 => {
                    if let Ok(sec) = val.parse::<f64>()
                        && sec.is_finite()
                    {
                        self.edit(|s| s.fade_out = sec.clamp(0.0, 30.0));
                        true
                    } else {
                        false
                    }
                }
                _ => false,
            },
        };
        if !applied {
            self.set_toast(format!("invalid value `{val}`"), true);
        }
    }
}

impl Drop for App {
    fn drop(&mut self) {
        self.stop_audio();
    }
}

fn parse_bool_typed(value: &str) -> Option<bool> {
    match value {
        "1" | "on" | "true" | "yes" => Some(true),
        "0" | "off" | "false" | "no" => Some(false),
        _ => None,
    }
}

fn parse_scale_typed(value: &str) -> Option<Option<Scale>> {
    match value {
        "source" | "native" | "none" | "off" | "auto" => return Some(None),
        _ => {}
    }
    if let Some(height) = value.strip_suffix('p') {
        if let Ok(height) = height.parse::<u32>()
            && (2..=16384).contains(&height)
        {
            return Some(Some(Scale::Height(height)));
        }
        return None;
    }
    if let Some(width) = value.strip_suffix('w') {
        if let Ok(width) = width.parse::<u32>()
            && (2..=16384).contains(&width)
        {
            return Some(Some(Scale::Width(width)));
        }
        return None;
    }
    if let Some((width, height)) = value.split_once('x') {
        let (Ok(width), Ok(height)) = (width.parse::<u32>(), height.parse::<u32>()) else {
            return None;
        };
        if (2..=16384).contains(&width) && (2..=16384).contains(&height) {
            return Some(Some(Scale::Exact(width & !1, height & !1)));
        }
        return None;
    }
    if let Ok(height) = value.parse::<u32>()
        && (2..=16384).contains(&height)
    {
        return Some(Some(Scale::Height(height)));
    }
    None
}

fn parse_crop_typed(value: &str, src_w: u32, src_h: u32) -> Option<Option<CropBox>> {
    match value {
        "off" | "none" | "no" => return Some(None),
        "full" | "on" | "yes" => {
            return Some(Some(
                CropBox {
                    x: 0,
                    y: 0,
                    w: src_w,
                    h: src_h,
                }
                .even_aligned()
                .clamped_to(src_w, src_h),
            ));
        }
        _ => {}
    }
    let (dims, pos) = match value.split_once('+') {
        Some((dims, pos)) => (dims, Some(pos)),
        None => (value, None),
    };
    let (w, h) = dims.split_once('x')?;
    let (w, h) = (w.parse::<u32>().ok()?, h.parse::<u32>().ok()?);
    let (x, y) = if let Some(pos) = pos {
        let (x, y) = pos.split_once('+')?;
        (x.parse::<u32>().ok()?, y.parse::<u32>().ok()?)
    } else {
        (0, 0)
    };
    if w < 2 || h < 2 {
        return None;
    }
    Some(Some(CropBox { x, y, w, h }.clamped_to(src_w, src_h)))
}

fn centered_aspect_crop(src_w: u32, src_h: u32, ratio: f64) -> CropBox {
    let sw = src_w.max(2);
    let sh = src_h.max(2);
    let ratio = if ratio.is_finite() && ratio > 0.0 {
        ratio
    } else {
        sw as f64 / sh as f64
    };
    let mut w = sw;
    let mut h = ((w as f64) / ratio).round().max(2.0) as u32;
    if h > sh {
        h = sh;
        w = ((h as f64) * ratio).round().max(2.0) as u32;
    }
    let w = (w & !1).clamp(2, sw);
    let h = (h & !1).clamp(2, sh);
    let x = (sw.saturating_sub(w)) / 2;
    let y = (sh.saturating_sub(h)) / 2;
    CropBox { x, y, w, h }.clamped_to(sw, sh).even_aligned()
}

fn resized_crop_size(
    crop: CropBox,
    source: (u32, u32),
    ratio: Option<f64>,
    delta: (i32, i32),
    step: u32,
) -> (u32, u32) {
    let (src_w, src_h) = source;
    let (dw, dh) = delta;
    let (cur_w, cur_h) = (crop.w, crop.h);
    let max_w = src_w.max(2);
    let max_h = src_h.max(2);
    let step = step.max(2);
    let adjust = |current: u32, delta: i32| -> u32 {
        (current as i64 + delta as i64 * step as i64).clamp(2, u32::MAX as i64) as u32
    };
    let mut w = adjust(cur_w, dw);
    let mut h = adjust(cur_h, dh);
    if let Some(ratio) = ratio.filter(|ratio| ratio.is_finite() && *ratio > 0.0) {
        if dw != 0 || dh == 0 {
            h = ((w as f64) / ratio).round().max(2.0) as u32;
        } else {
            w = ((h as f64) * ratio).round().max(2.0) as u32;
        }
        if w > max_w || h > max_h {
            let scale = (max_w as f64 / w as f64).min(max_h as f64 / h as f64);
            w = ((w as f64) * scale).round().max(2.0) as u32;
            h = ((h as f64) * scale).round().max(2.0) as u32;
        }
    }
    let w = (w & !1).clamp(2, max_w & !1).max(2);
    let h = (h & !1).clamp(2, max_h & !1).max(2);
    (w, h)
}
