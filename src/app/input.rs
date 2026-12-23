use super::*;

impl App {
    pub fn handle_mouse(&mut self, mouse: ratatui::crossterm::event::MouseEvent) {
        use ratatui::crossterm::event::{MouseButton, MouseEventKind};

        if self.editing || self.prompt.is_some() {
            return;
        }
        if self.profile_picker_open {
            // without mapping clicks to list rows, a stray click must never apply a
            // profile the pointer was not on: click dismisses, keys and wheel act.
            match mouse.kind {
                MouseEventKind::Down(MouseButton::Left) => {
                    self.handle_action(Action::ProfilePickerClose)
                }
                MouseEventKind::ScrollUp => self.handle_action(Action::ProfilePickerMove(-1)),
                MouseEventKind::ScrollDown => self.handle_action(Action::ProfilePickerMove(1)),
                _ => {}
            }
            return;
        }
        if self.help_open || self.show_stderr || self.command_open {
            match mouse.kind {
                MouseEventKind::Down(MouseButton::Left) => {
                    self.help_open = false;
                    self.show_stderr = false;
                    self.command_open = false;
                    self.help_scroll = 0;
                    self.command_scroll = 0;
                    self.dirty = true;
                }
                MouseEventKind::ScrollUp if self.help_open => {
                    self.handle_action(Action::HelpScroll(-3));
                }
                MouseEventKind::ScrollDown if self.help_open => {
                    self.handle_action(Action::HelpScroll(3));
                }
                MouseEventKind::ScrollUp if self.command_open => {
                    self.handle_action(Action::CommandScroll(-3));
                }
                MouseEventKind::ScrollDown if self.command_open => {
                    self.handle_action(Action::CommandScroll(3));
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
                        // title starts one column in from the pane's left corner:
                        // " 2 settings  encode  audio  fx "
                        if (15..=21).contains(&rel_x) {
                            self.settings_tab = SettingsTab::Encode;
                            self.settings_row = 0;
                        } else if (23..=28).contains(&rel_x) {
                            self.settings_tab = SettingsTab::Audio;
                            self.settings_row = 0;
                        } else if (30..=32).contains(&rel_x) {
                            self.settings_tab = SettingsTab::More;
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
                        } else if self.settings_tab == SettingsTab::More {
                            // fx rows sit under section headers; map clicks through them,
                            // mirroring the encode tab layout above.
                            let mapped = match inner_row {
                                1 => Some(0),
                                2 => Some(1),
                                5 => Some(2),
                                6 => Some(3),
                                9 => Some(4),
                                10 => Some(5),
                                13 => Some(6),
                                _ => None,
                            };
                            if let Some(r) = mapped {
                                if self.settings_row == r {
                                    if r == 6 {
                                        // a second click on the profile row opens the
                                        // picker instead of silently cycling past names.
                                        self.handle_action(Action::ProfilePickerOpen);
                                    } else {
                                        self.handle_action(Action::SettingsChange(1));
                                    }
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
                self.command_open = !self.command_open;
                self.command_scroll = 0;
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
                if let Some(snapshot) = self.undo_history.pop() {
                    let before = self.settings.clone();
                    self.redo_history.push(crate::app::state::EditSnapshot {
                        settings: self.settings.clone(),
                        audio_stream: self.audio_stream,
                    });
                    self.settings = snapshot.settings;
                    self.audio_stream = snapshot.audio_stream;
                    self.recompute_plan(true);
                    self.refresh_preview_for_transforms(before.rotation, before.flip);
                    self.refresh_overlay_from_cache();
                    self.dirty = true;
                } else {
                    self.set_toast("nothing to undo", false);
                }
            }
            Action::Redo => {
                if let Some(snapshot) = self.redo_history.pop() {
                    let before = self.settings.clone();
                    self.undo_history.push(crate::app::state::EditSnapshot {
                        settings: self.settings.clone(),
                        audio_stream: self.audio_stream,
                    });
                    self.settings = snapshot.settings;
                    self.audio_stream = snapshot.audio_stream;
                    self.recompute_plan(true);
                    self.refresh_preview_for_transforms(before.rotation, before.flip);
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
                self.command_open = false;
                self.help_scroll = 0;
                self.command_scroll = 0;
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
            Action::CommandScroll(delta) => {
                let next = if delta < 0 {
                    self.command_scroll
                        .saturating_sub(delta.unsigned_abs() as usize)
                } else {
                    self.command_scroll.saturating_add(delta as usize)
                };
                self.command_scroll = next.min(self.command_max_scroll);
                self.dirty = true;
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
                        Prompt::Overwrite(paths) => {
                            // the prompt only appears for existing destinations, so a
                            // confirmed yes is exactly the replace_existing case.
                            if self.settings.segments.is_empty() {
                                if let Some(out_path) = paths.into_iter().next() {
                                    self.spawn_render(out_path, true);
                                }
                            } else {
                                self.spawn_segment_render(paths, true);
                            }
                        }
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
            Action::SettingsTabMore => {
                self.settings_tab = SettingsTab::More;
                self.settings_row = 0;
                self.dirty = true;
            }
            Action::SegmentAdd => self.add_segment(),
            Action::SegmentUpdateSelected => self.update_segment(),
            Action::SegmentRemove => self.remove_segment(),
            Action::SegmentSelectPrev => self.select_segment(-1),
            Action::SegmentSelectNext => self.select_segment(1),
            Action::SegmentMoveEarlier => self.move_segment(-1),
            Action::SegmentMoveLater => self.move_segment(1),
            Action::SegmentToggleConcat => self.toggle_segment_concat(),
            Action::FilmstripToggle => self.toggle_filmstrip(),
            Action::ProfileSaveAs => {
                self.editing = true;
                self.edit_purpose = EditPurpose::ProfileSaveName;
                self.edit_buf.clear();
                self.dirty = true;
            }
            Action::ProfileRename => {
                self.editing = true;
                self.edit_purpose = EditPurpose::ProfileRename;
                // prefill so renaming is backspace-and-type instead of retyping the name.
                self.edit_buf = self.active_profile.clone().unwrap_or_default();
                self.dirty = true;
            }
            Action::ProfileDuplicate => self.duplicate_active_profile(),
            Action::ProfileDelete => self.delete_active_profile(),
            Action::ProfileImport => {
                self.editing = true;
                self.edit_purpose = EditPurpose::ProfileImportPath;
                self.edit_buf.clear();
                self.dirty = true;
            }
            Action::ProfileExport => {
                self.editing = true;
                self.edit_purpose = EditPurpose::ProfileExportPath;
                self.edit_buf.clear();
                self.dirty = true;
            }
            Action::ProfilePickerOpen => {
                let profiles = self.all_profiles();
                self.profile_picker_sel = self
                    .active_profile
                    .as_deref()
                    .and_then(|name| {
                        profiles
                            .iter()
                            .position(|p| p.name.eq_ignore_ascii_case(name))
                    })
                    .unwrap_or(0);
                self.profile_picker_open = true;
                self.dirty = true;
            }
            Action::ProfilePickerMove(delta) => {
                let len = self.all_profiles().len();
                if len > 0 {
                    self.profile_picker_sel =
                        (self.profile_picker_sel as i32 + delta).rem_euclid(len as i32) as usize;
                    self.dirty = true;
                }
            }
            Action::ProfilePickerApply => {
                if let Some(profile) = self.all_profiles().get(self.profile_picker_sel).cloned() {
                    self.apply_profile(&profile);
                }
                self.profile_picker_open = false;
                self.dirty = true;
            }
            Action::ProfilePickerClose => {
                self.profile_picker_open = false;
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
                self.edit_purpose = EditPurpose::SettingsValue;
                self.edit_buf.clear();
                self.dirty = true;
            }
            Action::EditChar(c) => {
                // '/' and '_' ride along so profile paths can be typed, not just values.
                if c.is_ascii_alphanumeric()
                    || matches!(c, '.' | '-' | '+' | ':' | ' ' | '/' | '_' | '~')
                {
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
                let purpose = self.edit_purpose;
                self.editing = false;
                self.edit_buf.clear();
                self.edit_purpose = EditPurpose::SettingsValue;
                match purpose {
                    EditPurpose::SettingsValue => self.apply_typed_value(&val),
                    EditPurpose::ProfileSaveName => self.save_profile_as(&val),
                    EditPurpose::ProfileRename => self.rename_active_profile(&val),
                    EditPurpose::ProfileImportPath => self.import_profiles(&val),
                    EditPurpose::ProfileExportPath => self.export_profiles(&val),
                }
                self.dirty = true;
            }
        }
    }
}
