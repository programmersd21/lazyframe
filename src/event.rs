// single source of truth for keybindings. both dispatch and the ? help overlay read this table.

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::action::{Action, Focus};

/// One entry displayed in the help overlay and `docs/keybindings.md`.
#[derive(Debug, Clone, Copy)]
pub struct KeyHelp {
    pub scope: &'static str,
    pub key: &'static str,
    pub desc: &'static str,
}

/// canonical help table for every keybinding in lazyframe.
pub const KEYMAP_HELP: &[KeyHelp] = &[
    KeyHelp {
        scope: "global",
        key: "1 / 2 / 3",
        desc: "focus preview, settings, timeline",
    },
    KeyHelp {
        scope: "global",
        key: "tab / shift+tab",
        desc: "cycle focus",
    },
    KeyHelp {
        scope: "global",
        key: "i / o",
        desc: "set in or out at playhead",
    },
    KeyHelp {
        scope: "global",
        key: "I / O",
        desc: "reset in or out to start or end",
    },
    KeyHelp {
        scope: "global",
        key: "[ / ]",
        desc: "jump prev or next keyframe",
    },
    KeyHelp {
        scope: "global",
        key: "home / end",
        desc: "jump to in or out",
    },
    KeyHelp {
        scope: "global",
        key: "y",
        desc: "copy ffmpeg command",
    },
    KeyHelp {
        scope: "global",
        key: "enter",
        desc: "start render",
    },
    KeyHelp {
        scope: "global",
        key: "x",
        desc: "cancel render",
    },
    KeyHelp {
        scope: "global",
        key: "u / ctrl+r",
        desc: "undo, redo",
    },
    KeyHelp {
        scope: "global",
        key: "t",
        desc: "next theme",
    },
    KeyHelp {
        scope: "global",
        key: "p",
        desc: "play / pause preview with audio",
    },
    KeyHelp {
        scope: "global",
        key: "v",
        desc: "inspect ffmpeg command",
    },
    KeyHelp {
        scope: "global",
        key: "?",
        desc: "toggle help overlay",
    },
    KeyHelp {
        scope: "global",
        key: "q / ctrl+c",
        desc: "quit",
    },
    KeyHelp {
        scope: "preview",
        key: "h / l",
        desc: "scrub frame or pan crop",
    },
    KeyHelp {
        scope: "preview",
        key: "H / L",
        desc: "scrub 5s or resize crop",
    },
    KeyHelp {
        scope: "preview",
        key: "k / j",
        desc: "pan crop up or down",
    },
    KeyHelp {
        scope: "preview",
        key: "K / J",
        desc: "resize crop up or down",
    },
    KeyHelp {
        scope: "preview",
        key: "c / r / z",
        desc: "toggle crop, aspect, reset",
    },
    KeyHelp {
        scope: "preview",
        key: "g",
        desc: "grab frame at playhead",
    },
    KeyHelp {
        scope: "timeline",
        key: "h / l",
        desc: "scrub one frame",
    },
    KeyHelp {
        scope: "timeline",
        key: "H / L",
        desc: "scrub coarse step",
    },
    KeyHelp {
        scope: "timeline",
        key: "s / space",
        desc: "toggle snap, jump in/out",
    },
    KeyHelp {
        scope: "timeline",
        key: "a / A",
        desc: "add segment, update selected segment",
    },
    KeyHelp {
        scope: "timeline",
        key: ", / .",
        desc: "select previous / next segment",
    },
    KeyHelp {
        scope: "timeline",
        key: "< / >",
        desc: "move selected segment earlier / later",
    },
    KeyHelp {
        scope: "timeline",
        key: "X / C",
        desc: "remove selected segment, toggle concat export",
    },
    KeyHelp {
        scope: "timeline",
        key: "f",
        desc: "toggle filmstrip thumbnails",
    },
    KeyHelp {
        scope: "settings",
        key: "j / k",
        desc: "move row",
    },
    KeyHelp {
        scope: "settings",
        key: "h / l",
        desc: "change value",
    },
    KeyHelp {
        scope: "settings",
        key: "H / L",
        desc: "coarse change",
    },
    KeyHelp {
        scope: "settings",
        key: "n",
        desc: "type exact value",
    },
    KeyHelp {
        scope: "settings",
        key: "d / m",
        desc: "cycle size preset, strip meta",
    },
    KeyHelp {
        scope: "settings",
        key: "e / a / f",
        desc: "encode, audio, more tab",
    },
    KeyHelp {
        scope: "settings · more",
        key: "P / R",
        desc: "save profile as, rename active profile",
    },
    KeyHelp {
        scope: "settings · more",
        key: "D / X",
        desc: "duplicate profile, delete user profile",
    },
    KeyHelp {
        scope: "settings · more",
        key: "W / U",
        desc: "export profiles to path, import profiles from path",
    },
    KeyHelp {
        scope: "mouse",
        key: "click / drag",
        desc: "focus pane, scrub, pick setting",
    },
    KeyHelp {
        scope: "mouse",
        key: "scroll",
        desc: "scrub frames or move rows",
    },
];

/// modal flags that change how keys are interpreted. bundled so adding a new
/// overlay does not turn `map_key` into a wall of positional booleans.
#[derive(Debug, Clone, Copy, Default)]
pub struct ModalState {
    pub editing: bool,
    pub help_open: bool,
    pub command_open: bool,
    pub prompt_active: bool,
    pub profile_picker_open: bool,
}

/// maps a crossterm key event plus current focus/modal state to an `Action`.
pub fn map_key(key: KeyEvent, focus: Focus, crop_on: bool, modal: ModalState) -> Option<Action> {
    let ModalState {
        editing,
        help_open,
        command_open,
        prompt_active,
        profile_picker_open,
    } = modal;
    let key = normalize_shifted_ascii_letter(key);
    if editing {
        return match key.code {
            KeyCode::Enter => Some(Action::EditConfirm),
            KeyCode::Esc => Some(Action::EditCancel),
            KeyCode::Backspace => Some(Action::EditBackspace),
            KeyCode::Char(c) => Some(Action::EditChar(c)),
            _ => None,
        };
    }

    if prompt_active {
        return match key.code {
            KeyCode::Char('y') | KeyCode::Char('Y') => Some(Action::ConfirmYes),
            KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc => Some(Action::ConfirmNo),
            _ => None,
        };
    }

    if profile_picker_open {
        return match key.code {
            KeyCode::Char('j') | KeyCode::Down => Some(Action::ProfilePickerMove(1)),
            KeyCode::Char('k') | KeyCode::Up => Some(Action::ProfilePickerMove(-1)),
            KeyCode::Enter => Some(Action::ProfilePickerApply),
            KeyCode::Esc | KeyCode::Char('q') | KeyCode::Char(' ') => {
                Some(Action::ProfilePickerClose)
            }
            _ => None,
        };
    }

    if command_open {
        return match key.code {
            KeyCode::Char('y') | KeyCode::Char('Y') => Some(Action::CopyCmd),
            KeyCode::Char('v') | KeyCode::Esc | KeyCode::Char('q') => Some(Action::CloseOverlay),
            KeyCode::Char('j') | KeyCode::Down => Some(Action::CommandScroll(1)),
            KeyCode::Char('k') | KeyCode::Up => Some(Action::CommandScroll(-1)),
            KeyCode::PageDown | KeyCode::Char(' ') => Some(Action::CommandScroll(16)),
            KeyCode::PageUp => Some(Action::CommandScroll(-16)),
            KeyCode::Home | KeyCode::Char('g') => Some(Action::CommandScroll(-100_000)),
            KeyCode::End | KeyCode::Char('G') => Some(Action::CommandScroll(100_000)),
            _ => None,
        };
    }

    if help_open {
        return match key.code {
            KeyCode::Char('?') | KeyCode::Esc | KeyCode::Char('q') => Some(Action::CloseOverlay),
            KeyCode::Char('j') | KeyCode::Down => Some(Action::HelpScroll(1)),
            KeyCode::Char('k') | KeyCode::Up => Some(Action::HelpScroll(-1)),
            KeyCode::PageDown | KeyCode::Char(' ') => Some(Action::HelpScroll(20)),
            KeyCode::PageUp => Some(Action::HelpScroll(-20)),
            KeyCode::Char('g') | KeyCode::Home => Some(Action::HelpScroll(-100_000)),
            KeyCode::Char('G') | KeyCode::End => Some(Action::HelpScroll(100_000)),
            _ => None,
        };
    }

    if key.modifiers.contains(KeyModifiers::CONTROL) {
        return match key.code {
            KeyCode::Char('c') => Some(Action::Quit),
            KeyCode::Char('r') => Some(Action::Redo),
            _ => None,
        };
    }

    // global keys valid in every pane.
    match key.code {
        KeyCode::Char('1') => return Some(Action::FocusPane(Focus::Preview)),
        KeyCode::Char('2') => return Some(Action::FocusPane(Focus::Settings)),
        KeyCode::Char('3') => return Some(Action::FocusPane(Focus::Timeline)),
        KeyCode::Tab => return Some(Action::FocusNext),
        KeyCode::BackTab => return Some(Action::FocusPrev),
        KeyCode::Char('i') => return Some(Action::SetIn),
        KeyCode::Char('o') => return Some(Action::SetOut),
        KeyCode::Char('I') => return Some(Action::ResetIn),
        KeyCode::Char('O') => return Some(Action::ResetOut),
        KeyCode::Char('[') => return Some(Action::JumpPrevKeyframe),
        KeyCode::Char(']') => return Some(Action::JumpNextKeyframe),
        KeyCode::Home => return Some(Action::JumpIn),
        KeyCode::End => return Some(Action::JumpOut),
        KeyCode::Char('y') => return Some(Action::CopyCmd),
        KeyCode::Enter => return Some(Action::StartRender),
        KeyCode::Char('x') => return Some(Action::CancelRender),
        KeyCode::Char('u') => return Some(Action::Undo),
        KeyCode::Char('t') => return Some(Action::NextTheme),
        KeyCode::Char('p') => return Some(Action::TogglePlay),
        KeyCode::Char('v') => return Some(Action::ToggleCmd),
        KeyCode::Char('?') => return Some(Action::ToggleHelp),
        KeyCode::Char('q') => return Some(Action::Quit),
        _ => {}
    }

    match focus {
        Focus::Preview => match key.code {
            KeyCode::Char('c') => Some(Action::ToggleCrop),
            KeyCode::Char('r') => Some(Action::CropCycleAspect),
            KeyCode::Char('z') => Some(Action::CropReset),
            KeyCode::Char('g') => Some(Action::GrabFrame),
            KeyCode::Char(' ') => Some(Action::TogglePlay),
            KeyCode::Char('h') if crop_on => Some(Action::CropPan(-1, 0)),
            KeyCode::Char('l') if crop_on => Some(Action::CropPan(1, 0)),
            KeyCode::Char('k') if crop_on => Some(Action::CropPan(0, -1)),
            KeyCode::Char('j') if crop_on => Some(Action::CropPan(0, 1)),
            KeyCode::Char('H') if crop_on => Some(Action::CropResize(-1, 0)),
            KeyCode::Char('L') if crop_on => Some(Action::CropResize(1, 0)),
            KeyCode::Char('K') if crop_on => Some(Action::CropResize(0, -1)),
            KeyCode::Char('J') if crop_on => Some(Action::CropResize(0, 1)),
            KeyCode::Char('h') | KeyCode::Left => Some(Action::ScrubFrames(-1)),
            KeyCode::Char('l') | KeyCode::Right => Some(Action::ScrubFrames(1)),
            KeyCode::Char('H') => Some(Action::ScrubCoarse(-1)),
            KeyCode::Char('L') => Some(Action::ScrubCoarse(1)),
            _ => None,
        },
        Focus::Timeline => match key.code {
            KeyCode::Char('h') | KeyCode::Left => Some(Action::ScrubFrames(-1)),
            KeyCode::Char('l') | KeyCode::Right => Some(Action::ScrubFrames(1)),
            KeyCode::Char('H') => Some(Action::ScrubCoarse(-1)),
            KeyCode::Char('L') => Some(Action::ScrubCoarse(1)),
            KeyCode::Char('s') => Some(Action::ToggleSnap),
            KeyCode::Char(' ') => Some(Action::JumpInOrOut),
            KeyCode::Char('a') => Some(Action::SegmentAdd),
            KeyCode::Char('A') => Some(Action::SegmentUpdateSelected),
            KeyCode::Char('X') => Some(Action::SegmentRemove),
            KeyCode::Char(',') => Some(Action::SegmentSelectPrev),
            KeyCode::Char('.') => Some(Action::SegmentSelectNext),
            KeyCode::Char('<') => Some(Action::SegmentMoveEarlier),
            KeyCode::Char('>') => Some(Action::SegmentMoveLater),
            KeyCode::Char('C') => Some(Action::SegmentToggleConcat),
            KeyCode::Char('f') => Some(Action::FilmstripToggle),
            _ => None,
        },
        Focus::Settings => match key.code {
            KeyCode::Char('j') | KeyCode::Down => Some(Action::SettingsDown),
            KeyCode::Char('k') | KeyCode::Up => Some(Action::SettingsUp),
            KeyCode::Char('h') | KeyCode::Left => Some(Action::SettingsChange(-1)),
            KeyCode::Char('l') | KeyCode::Right => Some(Action::SettingsChange(1)),
            KeyCode::Char('H') => Some(Action::SettingsChangeCoarse(-1)),
            KeyCode::Char('L') => Some(Action::SettingsChangeCoarse(1)),
            KeyCode::Char('n') => Some(Action::SettingsStartEdit),
            KeyCode::Char('d') => Some(Action::SettingsCyclePreset),
            KeyCode::Char('m') => Some(Action::SettingsToggleStripMeta),
            KeyCode::Char('e') => Some(Action::SettingsTabEncode),
            KeyCode::Char('a') => Some(Action::SettingsTabAudio),
            KeyCode::Char('f') => Some(Action::SettingsTabMore),
            KeyCode::Char(' ') => Some(Action::ProfilePickerOpen),
            KeyCode::Char('P') => Some(Action::ProfileSaveAs),
            KeyCode::Char('R') => Some(Action::ProfileRename),
            KeyCode::Char('D') => Some(Action::ProfileDuplicate),
            KeyCode::Char('X') => Some(Action::ProfileDelete),
            KeyCode::Char('W') => Some(Action::ProfileExport),
            KeyCode::Char('U') => Some(Action::ProfileImport),
            _ => None,
        },
    }
}

/// Some terminal backends report Shift+A as `Char('a') + SHIFT`, while others
/// report `Char('A')`. Normalize both forms so case-sensitive shortcuts work
/// consistently across terminals.
fn normalize_shifted_ascii_letter(mut key: KeyEvent) -> KeyEvent {
    if key.modifiers.contains(KeyModifiers::SHIFT)
        && let KeyCode::Char(ch) = key.code
        && ch.is_ascii_lowercase()
    {
        key.code = KeyCode::Char(ch.to_ascii_uppercase());
        key.modifiers.remove(KeyModifiers::SHIFT);
    }
    key
}
