// every user action in lazyframe. event.rs maps keys to these variants; app.rs executes them.

/// pane focus identifiers matching keys 1, 2, 3.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    Preview,
    Settings,
    Timeline,
}

impl Focus {
    /// next pane on tab.
    pub fn next(self) -> Self {
        match self {
            Focus::Preview => Focus::Settings,
            Focus::Settings => Focus::Timeline,
            Focus::Timeline => Focus::Preview,
        }
    }

    /// previous pane on shift+tab.
    pub fn prev(self) -> Self {
        match self {
            Focus::Preview => Focus::Timeline,
            Focus::Settings => Focus::Preview,
            Focus::Timeline => Focus::Settings,
        }
    }
}

/// active tab inside the settings pane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsTab {
    Encode,
    Audio,
    /// trim mode, transforms, subtitles, profiles, and segment export mode.
    More,
}

/// high-level commands emitted by the keymap table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    FocusPane(Focus),
    FocusNext,
    FocusPrev,
    SetIn,
    SetOut,
    ResetIn,
    ResetOut,
    JumpPrevKeyframe,
    JumpNextKeyframe,
    JumpIn,
    JumpOut,
    CopyCmd,
    StartRender,
    CancelRender,
    Undo,
    Redo,
    NextTheme,
    ToggleHelp,
    CloseOverlay,
    HelpScroll(i32),
    CommandScroll(i32),
    Quit,
    ScrubFrames(i32),
    ScrubCoarse(i32),
    ToggleCrop,
    CropPan(i32, i32),
    CropResize(i32, i32),
    CropCycleAspect,
    CropReset,
    GrabFrame,
    TogglePlay,
    ToggleCmd,
    ToggleSnap,
    JumpInOrOut,
    SettingsUp,
    SettingsDown,
    SettingsChange(i32),
    SettingsChangeCoarse(i32),
    SettingsStartEdit,
    SettingsCyclePreset,
    SettingsToggleStripMeta,
    SettingsTabEncode,
    SettingsTabAudio,
    SettingsTabMore,
    SegmentAdd,
    SegmentUpdateSelected,
    SegmentRemove,
    SegmentSelectPrev,
    SegmentSelectNext,
    SegmentMoveEarlier,
    SegmentMoveLater,
    SegmentToggleConcat,
    FilmstripToggle,
    ProfileSaveAs,
    ProfileRename,
    ProfileDuplicate,
    ProfileDelete,
    ProfileImport,
    ProfileExport,
    ProfilePickerOpen,
    ProfilePickerMove(i32),
    ProfilePickerApply,
    ProfilePickerClose,
    EditChar(char),
    EditBackspace,
    EditConfirm,
    EditCancel,
    ConfirmYes,
    ConfirmNo,
}
