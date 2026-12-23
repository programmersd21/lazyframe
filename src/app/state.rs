use super::*;
use crate::ffmpeg::runner::RenderJob;
use std::sync::mpsc;

/// confirmation prompt shown in the hint row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Prompt {
    /// one (single export) or several (separate segment exports) destinations.
    Overwrite(Vec<PathBuf>),
    QuitDuringRender,
}

/// what the inline text editor is currently collecting. the settings-value case
/// predates profiles; the rest exist so name/path prompts share one input path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditPurpose {
    SettingsValue,
    ProfileSaveName,
    ProfileRename,
    ProfileImportPath,
    ProfileExportPath,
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

#[derive(Clone)]
pub(crate) struct EditSnapshot {
    pub settings: Settings,
    pub audio_stream: u32,
}

/// main application state owned by the tui loop.
pub struct App {
    pub input_path: PathBuf,
    pub file_name: String,
    pub meta: MediaMeta,
    pub caps: Capabilities,
    pub config: Config,
    pub settings: Settings,
    /// zero-based ordinal among input audio streams, owned separately from public Settings.
    pub audio_stream: u32,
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
    pub edit_purpose: EditPurpose,
    /// index into `settings.segments` loaded into start/end, if any.
    pub selected_segment: Option<usize>,
    /// name of the last applied profile. cleared when a manual edit diverges from it.
    pub active_profile: Option<String>,
    /// profile picker overlay state: open flag and selected index into `all_profiles`.
    pub profile_picker_open: bool,
    pub profile_picker_sel: usize,
    pub filmstrip_enabled: bool,
    pub filmstrip_worker: Option<crate::media::filmstrip::FilmstripWorker>,
    pub filmstrip_cache: crate::media::filmstrip::ThumbnailCache,
    /// rendered thumbnail protocols per sample slot, rebuilt as results arrive.
    pub filmstrip_cells: Vec<Option<StatefulProtocol>>,
    /// (generation, sample index) currently being decoded, if any.
    pub filmstrip_pending: Option<(u64, usize)>,
    /// when the pending sample was requested; a decode that never answers must
    /// not stall the strip on corrupt media forever.
    pub filmstrip_pending_since: Option<Instant>,
    /// sample slots whose decode timed out; not retried again this enable.
    pub filmstrip_failed: Vec<bool>,
    pub help_open: bool,
    pub show_stderr: bool,
    pub help_scroll: usize,
    pub help_max_scroll: usize,
    pub show_cmd: bool,
    pub command_open: bool,
    pub command_scroll: usize,
    pub command_max_scroll: usize,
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
    pub(crate) undo_history: Vec<EditSnapshot>,
    pub(crate) redo_history: Vec<EditSnapshot>,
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
    pub(super) background_rx: mpsc::Receiver<String>,
    pub(super) status_tx: mpsc::Sender<String>,
    pub(super) floor_armed: bool,
    pub(super) last_wheel_at: Option<Instant>,
    pub(super) last_playback_reseek: Option<Instant>,
    pub(super) pending_playback_reseek_at: Option<Instant>,
}
