use std::path::PathBuf;

use lazyframe::action::{Action, Focus};
use lazyframe::app::App;
use lazyframe::config::Config;
use lazyframe::ffmpeg::hwaccel::Capabilities;
use lazyframe::ffmpeg::plan::{CropBox, Scale};
use lazyframe::ffmpeg::probe::MediaMeta;
use lazyframe::media::preview::{
    MAX_PREVIEW_PX_H, MAX_PREVIEW_PX_W, MIN_PREVIEW_PX_W, preview_frame_dimensions,
    preview_pixel_width,
};
use lazyframe::ui;
use lazyframe::ui::timeline_pane::{time_to_col, timeline_fraction};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::layout::Rect;

fn fake_app() -> App {
    let meta = MediaMeta {
        duration_sec: 102.0,
        size_bytes: 48 * 1024 * 1024,
        width: 1920,
        height: 1080,
        fps: 30.0,
        vfr_or_unknown: false,
        rotation: 0,
        video_codec: Some("h264".into()),
        pix_fmt: Some("yuv420p".into()),
        video_bitrate_kbps: Some(4000),
        audio_codec: Some("aac".into()),
        sample_rate: Some(48000),
        channels: Some(2),
        audio_bitrate_kbps: Some(128),
        format_name: "mp4".into(),
        streams: Vec::new(),
    };
    App::new(
        PathBuf::from("clip.mp4"),
        meta,
        Capabilities::default(),
        Config::default(),
    )
}

#[test]
fn settings_rows_are_contiguous_and_strip_meta_is_one_step_from_quality() {
    let mut app = fake_app();
    app.focus = Focus::Settings;
    assert_eq!(app.settings_row_count(), 8);

    app.settings_row = 6;
    app.handle_action(Action::SettingsDown);
    assert_eq!(app.settings_row, 7);

    let before = app.settings.strip_metadata;
    app.handle_action(Action::SettingsChange(1));
    assert_eq!(app.settings.strip_metadata, !before);
}

#[test]
fn crop_settings_row_toggles_crop_instead_of_doing_nothing() {
    let mut app = fake_app();
    app.focus = Focus::Settings;
    app.settings_row = 4;

    app.handle_action(Action::SettingsChange(1));
    assert_eq!(
        app.settings.crop,
        Some(CropBox {
            x: 0,
            y: 0,
            w: 1920,
            h: 1080
        })
    );

    app.handle_action(Action::SettingsChange(-1));
    assert_eq!(app.settings.crop, None);
}

#[test]
fn size_preset_cycle_starts_from_the_current_target_value() {
    let mut app = fake_app();
    app.settings.target_mb = Some(9.5);

    app.handle_action(Action::SettingsCyclePreset);
    assert_eq!(app.settings.target_mb, Some(15.5));

    app.settings.target_mb = Some(24.0);
    app.handle_action(Action::SettingsCyclePreset);
    assert_eq!(app.settings.target_mb, None);

    app.handle_action(Action::SettingsCyclePreset);
    assert_eq!(app.settings.target_mb, Some(9.5));
}

#[test]
fn audio_track_row_cycles_and_undoes_selection() {
    let mut app = fake_app();
    app.meta.streams = vec![
        lazyframe::ffmpeg::probe::MediaStream {
            index: 0,
            kind: "audio".into(),
            codec: Some("aac".into()),
            language: None,
            title: None,
            default: true,
        },
        lazyframe::ffmpeg::probe::MediaStream {
            index: 1,
            kind: "audio".into(),
            codec: Some("aac".into()),
            language: Some("fra".into()),
            title: Some("French".into()),
            default: false,
        },
    ];
    app.focus = Focus::Settings;
    app.settings_tab = lazyframe::action::SettingsTab::Audio;
    app.settings_row = 5;
    app.handle_action(Action::SettingsChange(1));
    assert_eq!(app.audio_stream, 1);
    app.handle_action(Action::Undo);
    assert_eq!(app.audio_stream, 0);
    app.handle_action(Action::Redo);
    assert_eq!(app.audio_stream, 1);
}

#[test]
fn mixed_audio_and_settings_edits_undo_and_redo_in_order() {
    let mut app = fake_app();
    app.meta.streams = vec![
        lazyframe::ffmpeg::probe::MediaStream {
            index: 0,
            kind: "audio".into(),
            codec: Some("aac".into()),
            language: None,
            title: None,
            default: true,
        },
        lazyframe::ffmpeg::probe::MediaStream {
            index: 1,
            kind: "audio".into(),
            codec: Some("aac".into()),
            language: None,
            title: None,
            default: false,
        },
    ];
    app.focus = Focus::Settings;
    app.settings_tab = lazyframe::action::SettingsTab::Audio;
    app.settings_row = 5;
    app.handle_action(Action::SettingsChange(1));
    app.settings_row = 1;
    app.handle_action(Action::SettingsChange(1));
    assert_eq!(app.audio_stream, 1);
    assert_eq!(app.settings.audio_bitrate_kbps, 160);
    app.handle_action(Action::Undo);
    assert_eq!(app.settings.audio_bitrate_kbps, 128);
    assert_eq!(app.audio_stream, 1);
    app.handle_action(Action::Undo);
    assert_eq!(app.audio_stream, 0);
    app.handle_action(Action::Redo);
    assert_eq!(app.audio_stream, 1);
    app.handle_action(Action::Redo);
    assert_eq!(app.settings.audio_bitrate_kbps, 160);
}

#[test]
fn undo_history_is_bounded_across_mixed_edits() {
    let mut app = fake_app();
    app.meta.streams = vec![
        lazyframe::ffmpeg::probe::MediaStream {
            index: 0,
            kind: "audio".into(),
            codec: Some("aac".into()),
            language: None,
            title: None,
            default: true,
        },
        lazyframe::ffmpeg::probe::MediaStream {
            index: 1,
            kind: "audio".into(),
            codec: Some("aac".into()),
            language: None,
            title: None,
            default: false,
        },
    ];
    app.focus = Focus::Settings;
    app.settings_tab = lazyframe::action::SettingsTab::Audio;
    for step in 0..260 {
        if step % 2 == 0 {
            app.settings_row = 5;
            app.handle_action(Action::SettingsChange(1));
        } else {
            app.settings_row = 1;
            app.handle_action(Action::SettingsChange(if step % 4 == 1 { 1 } else { -1 }));
        }
    }
    for _ in 0..128 {
        app.handle_action(Action::Undo);
    }
    app.handle_action(Action::Undo);
    assert!(
        app.toast
            .as_ref()
            .is_some_and(|toast| toast.text == "nothing to undo")
    );
    for _ in 0..128 {
        app.handle_action(Action::Redo);
    }
    app.handle_action(Action::Redo);
    assert!(
        app.toast
            .as_ref()
            .is_some_and(|toast| toast.text == "nothing to redo")
    );
}

#[test]
fn typed_settings_support_scale_crop_container_and_reject_garbage() {
    let mut app = fake_app();
    app.focus = Focus::Settings;

    app.settings_row = 0;
    app.handle_action(Action::SettingsStartEdit);
    for ch in "mkv".chars() {
        app.handle_action(Action::EditChar(ch));
    }
    app.handle_action(Action::EditConfirm);
    assert_eq!(app.settings.container.as_str(), "mkv");

    app.settings_row = 2;
    app.handle_action(Action::SettingsStartEdit);
    for ch in "1280x720".chars() {
        app.handle_action(Action::EditChar(ch));
    }
    app.handle_action(Action::EditConfirm);
    assert_eq!(app.settings.scale, Some(Scale::Exact(1280, 720)));

    app.settings_row = 4;
    app.handle_action(Action::SettingsStartEdit);
    for ch in "640x360+100+50".chars() {
        app.handle_action(Action::EditChar(ch));
    }
    app.handle_action(Action::EditConfirm);
    assert_eq!(
        app.settings.crop,
        Some(CropBox {
            x: 100,
            y: 50,
            w: 640,
            h: 360
        })
    );

    app.settings_row = 3;
    app.handle_action(Action::SettingsStartEdit);
    for ch in "999".chars() {
        app.handle_action(Action::EditChar(ch));
    }
    app.handle_action(Action::EditConfirm);
    assert_eq!(app.settings.fps, None);
    assert!(app.toast.as_ref().is_some_and(|toast| toast.is_error));
}

#[test]
fn timeline_mouse_fraction_matches_the_rendered_axis() {
    let area = Rect::new(5, 3, 61, 5);
    let start = area.x + 3;
    let span = area.width as usize - 7;

    assert_eq!(timeline_fraction(area, start.saturating_sub(1)), Some(0.0));
    assert_eq!(timeline_fraction(area, start), Some(0.0));
    assert_eq!(timeline_fraction(area, start + span as u16), Some(1.0));
    assert_eq!(timeline_fraction(area, u16::MAX), Some(1.0));
    assert_eq!(timeline_fraction(area, start + span as u16 / 2), Some(0.5));

    assert_eq!(time_to_col(0.0, 100.0, span), 0);
    assert_eq!(time_to_col(50.0, 100.0, span), span / 2);
    assert_eq!(time_to_col(100.0, 100.0, span), span);
    assert_eq!(time_to_col(500.0, 100.0, span), span);
}

#[test]
fn preview_frame_geometry_is_shared_and_bounded() {
    let width = preview_pixel_width(120, 8);
    assert!((MIN_PREVIEW_PX_W..=MAX_PREVIEW_PX_W).contains(&width));
    assert_eq!(width % 2, 0);

    let (w, h) = preview_frame_dimensions(width, 1920, 1080);
    assert_eq!((w, h), preview_frame_dimensions(width, 1920, 1080));
    assert_eq!(w % 2, 0);
    assert_eq!(h % 2, 0);
    assert!((w as f64 / h as f64 - 16.0 / 9.0).abs() < 0.01);

    let (w, h) = preview_frame_dimensions(1, 0, 0);
    assert!(w >= MIN_PREVIEW_PX_W);
    assert!(h >= 2);

    let (_, h) = preview_frame_dimensions(MAX_PREVIEW_PX_W, 1, u32::MAX);
    assert!(h <= MAX_PREVIEW_PX_H);
}

#[test]
fn active_size_preset_is_visible_in_the_settings_pane() {
    let mut app = fake_app();
    app.focus = Focus::Settings;
    app.settings_row = 5;
    app.settings.target_mb = Some(9.5);

    let backend = TestBackend::new(100, 30);
    let mut terminal = Terminal::new(backend).expect("terminal");
    terminal
        .draw(|frame| ui::draw(frame, &mut app))
        .expect("draw");

    let buffer = terminal.backend().buffer();
    let mut text = String::new();
    for y in 0..buffer.area.height {
        for x in 0..buffer.area.width {
            text.push_str(buffer[(x, y)].symbol());
        }
    }
    assert!(text.contains("9.5mb (discord)"), "{text}");
}

#[test]
fn set_preview_px_width_caps_at_max_even_width() {
    let mut app = fake_app();
    app.set_preview_px_width(5000);
    assert_eq!(app.last_preview_px_w, MAX_PREVIEW_PX_W);
    assert_eq!(app.last_preview_px_w % 2, 0);

    assert_eq!(preview_pixel_width(200, 10), MAX_PREVIEW_PX_W);
}

#[test]
fn segment_add_select_update_remove_and_overlap_rejection() {
    use lazyframe::ffmpeg::plan::{TimeRange, TimestampSec};

    let mut app = fake_app();
    app.focus = Focus::Timeline;
    app.settings.start = TimestampSec(10.0);
    app.settings.end = TimestampSec(20.0);
    app.handle_action(Action::SegmentAdd);
    assert_eq!(app.settings.segments.len(), 1);
    assert_eq!(app.selected_segment, Some(0));

    app.settings.start = TimestampSec(30.0);
    app.settings.end = TimestampSec(40.0);
    app.handle_action(Action::SegmentAdd);
    assert_eq!(app.settings.segments.len(), 2);
    assert_eq!(app.selected_segment, Some(1));

    // selecting the first segment loads its bounds into the primary trim.
    app.handle_action(Action::SegmentSelectPrev);
    assert_eq!(app.selected_segment, Some(0));
    assert_eq!(app.settings.start.0, 10.0);
    assert_eq!(app.settings.end.0, 20.0);

    // edits via i/o stay unstaged until A writes them into the segment.
    app.settings.start = TimestampSec(12.0);
    app.settings.end = TimestampSec(18.0);
    app.handle_action(Action::SegmentUpdateSelected);
    assert_eq!(
        app.settings.segments[0],
        TimeRange::new(12.0, 18.0).expect("range")
    );

    // overlap with the second segment (30–40) is rejected and reported.
    app.settings.start = TimestampSec(35.0);
    app.settings.end = TimestampSec(45.0);
    app.handle_action(Action::SegmentUpdateSelected);
    assert_eq!(
        app.settings.segments[0],
        TimeRange::new(12.0, 18.0).expect("range")
    );
    assert!(app.toast.as_ref().is_some_and(|t| t.is_error));

    app.handle_action(Action::SegmentRemove);
    assert_eq!(app.settings.segments.len(), 1);
    app.handle_action(Action::Undo);
    assert_eq!(app.settings.segments.len(), 2);

    // reorder: move selected (index 0 after undo? selection is app state) later.
    app.selected_segment = Some(0);
    app.handle_action(Action::SegmentMoveLater);
    assert_eq!(app.selected_segment, Some(1));
    assert_eq!(app.settings.segments[1].start_sec(), 12.0);
}

#[test]
fn more_tab_rows_drive_trim_rotation_and_loudnorm() {
    use lazyframe::action::SettingsTab;
    use lazyframe::ffmpeg::plan::{Rotation, TrimMode};

    let mut app = fake_app();
    app.focus = Focus::Settings;
    app.settings_tab = SettingsTab::More;
    assert_eq!(app.settings_row_count(), 7);

    app.settings_row = 0;
    app.handle_action(Action::SettingsChange(1));
    assert_eq!(app.settings.trim_mode, TrimMode::Accurate);

    // fx layout: 0 trim mode, 1 segments, 2 rotation, 3 flip, 4 aspect, 5 subtitles, 6 profile.
    app.settings_row = 2;
    app.handle_action(Action::SettingsChange(1));
    assert_eq!(app.settings.rotation, Rotation::Cw90);
    app.handle_action(Action::SettingsChange(-1));
    assert_eq!(app.settings.rotation, Rotation::None);

    // aspect is a two-state cycle at row 4; subtitles moved to 5.
    app.settings_row = 4;
    app.handle_action(Action::SettingsChange(1));
    assert_eq!(
        app.settings.aspect_mode,
        lazyframe::ffmpeg::plan::AspectMode::Fill
    );
    app.handle_action(Action::SettingsChange(1));
    assert_eq!(
        app.settings.aspect_mode,
        lazyframe::ffmpeg::plan::AspectMode::Fit
    );

    app.settings_row = 5;
    app.handle_action(Action::SettingsChange(1));
    assert!(!app.settings.keep_subtitles);

    app.settings_tab = SettingsTab::Audio;
    assert_eq!(app.settings_row_count(), 7);
    app.settings_row = 6;
    app.handle_action(Action::SettingsChange(1));
    assert!(app.settings.loudnorm);
}

#[test]
fn profile_cycle_save_duplicate_rename_delete_round_trip() {
    use lazyframe::action::SettingsTab;

    // keep profile persistence inside a temp config home for this test.
    let root =
        std::env::temp_dir().join(format!("lazyframe-profile-app-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("create config home");
    // SAFETY: this test binary does not read XDG_CONFIG_HOME from other threads
    // concurrently; the only consumer is save_profiles below on this thread.
    unsafe {
        std::env::set_var("XDG_CONFIG_HOME", &root);
    }

    let mut app = fake_app();
    app.focus = Focus::Settings;
    app.settings_tab = SettingsTab::More;
    app.settings_row = 6;
    app.handle_action(Action::SettingsChange(1));
    // first cycle from no active profile lands on the first builtin, youtube.
    assert_eq!(app.settings.scale, Some(Scale::Exact(1920, 1080)));
    assert_eq!(app.active_profile.as_deref(), Some("youtube"));

    // resolution builtins are all present and named by their height cap.
    let names: Vec<String> = app.all_profiles().into_iter().map(|p| p.name).collect();
    for expected in ["480p", "720p", "1080p", "2160p (4k source)", "balanced mp4"] {
        assert!(
            names.iter().any(|n| n == expected),
            "missing builtin {expected}"
        );
    }

    app.handle_action(Action::ProfileSaveAs);
    for ch in "mine".chars() {
        app.handle_action(Action::EditChar(ch));
    }
    app.handle_action(Action::EditConfirm);
    assert_eq!(app.config.profiles.len(), 1);
    assert_eq!(app.config.profiles[0].name, "mine");
    assert_eq!(app.active_profile.as_deref(), Some("mine"));

    app.handle_action(Action::ProfileDuplicate);
    assert_eq!(app.config.profiles.len(), 2);
    assert_eq!(app.active_profile.as_deref(), Some("mine copy"));

    app.handle_action(Action::ProfileRename);
    for _ in 0..20 {
        app.handle_action(Action::EditBackspace);
    }
    for ch in "renamed".chars() {
        app.handle_action(Action::EditChar(ch));
    }
    app.handle_action(Action::EditConfirm);
    assert_eq!(app.active_profile.as_deref(), Some("renamed"));

    app.handle_action(Action::ProfileDelete);
    assert_eq!(app.config.profiles.len(), 1);
    assert_eq!(app.config.profiles[0].name, "mine");
    assert!(app.active_profile.is_none());

    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn profile_picker_opens_moves_applies_and_closes() {
    let mut app = fake_app();
    app.handle_action(Action::ProfilePickerOpen);
    assert!(app.profile_picker_open);
    // starts at the active profile, or the first one.
    assert_eq!(app.profile_picker_sel, 0);

    app.handle_action(Action::ProfilePickerMove(1));
    assert_eq!(app.profile_picker_sel, 1);
    // wraps at the edges instead of sticking.
    app.handle_action(Action::ProfilePickerMove(-5));
    let count = app.all_profiles().len();
    assert_eq!(
        app.profile_picker_sel,
        (1 - 5i32).rem_euclid(count as i32) as usize
    );

    let target = app.all_profiles()[app.profile_picker_sel].clone();
    app.handle_action(Action::ProfilePickerApply);
    assert!(!app.profile_picker_open);
    assert_eq!(app.active_profile.as_deref(), Some(target.name.as_str()));

    app.handle_action(Action::ProfilePickerOpen);
    app.handle_action(Action::ProfilePickerClose);
    assert!(!app.profile_picker_open);
}

#[test]
fn every_platform_profile_names_a_real_target() {
    let app = fake_app();
    let profiles = app.all_profiles();
    for expected in [
        "youtube",
        "youtube shorts",
        "instagram reels",
        "instagram stories",
        "instagram feed",
        "tiktok",
        "facebook reels",
        "linkedin",
        "x / twitter",
        "discord",
    ] {
        assert!(
            profiles.iter().any(|p| p.name == expected),
            "missing platform profile {expected}"
        );
    }
    // vertical targets crop, landscape targets letterbox - never stretch.
    let shorts = profiles
        .iter()
        .find(|p| p.name == "youtube shorts")
        .expect("shorts");
    assert_eq!(
        shorts.aspect_mode,
        lazyframe::ffmpeg::plan::AspectMode::Fill
    );
    let youtube = profiles
        .iter()
        .find(|p| p.name == "youtube")
        .expect("youtube");
    assert_eq!(
        youtube.aspect_mode,
        lazyframe::ffmpeg::plan::AspectMode::Fit
    );
    for profile in &profiles {
        assert!(
            profile.validate().is_ok(),
            "invalid builtin: {}",
            profile.name
        );
    }
}

#[test]
fn filmstrip_toggle_without_picker_reports_error() {
    let mut app = fake_app();
    app.handle_action(Action::FilmstripToggle);
    assert!(!app.filmstrip_enabled);
    assert!(
        app.toast
            .as_ref()
            .is_some_and(|t| t.is_error && t.text.contains("image preview"))
    );
}

#[test]
fn timeline_and_settings_keys_map_to_new_actions() {
    use lazyframe::event::map_key;
    use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    let timeline = |code| {
        map_key(
            KeyEvent::new(code, KeyModifiers::NONE),
            Focus::Timeline,
            false,
            lazyframe::event::ModalState::default(),
        )
    };
    assert_eq!(timeline(KeyCode::Char('a')), Some(Action::SegmentAdd));
    assert_eq!(
        timeline(KeyCode::Char('A')),
        Some(Action::SegmentUpdateSelected)
    );
    assert_eq!(timeline(KeyCode::Char('X')), Some(Action::SegmentRemove));
    assert_eq!(
        timeline(KeyCode::Char(',')),
        Some(Action::SegmentSelectPrev)
    );
    assert_eq!(
        timeline(KeyCode::Char('.')),
        Some(Action::SegmentSelectNext)
    );
    assert_eq!(
        timeline(KeyCode::Char('<')),
        Some(Action::SegmentMoveEarlier)
    );
    assert_eq!(timeline(KeyCode::Char('>')), Some(Action::SegmentMoveLater));
    assert_eq!(
        timeline(KeyCode::Char('C')),
        Some(Action::SegmentToggleConcat)
    );
    assert_eq!(timeline(KeyCode::Char('f')), Some(Action::FilmstripToggle));

    let settings = |code| {
        map_key(
            KeyEvent::new(code, KeyModifiers::NONE),
            Focus::Settings,
            false,
            lazyframe::event::ModalState::default(),
        )
    };
    assert_eq!(settings(KeyCode::Char('f')), Some(Action::SettingsTabMore));
    assert_eq!(settings(KeyCode::Char('P')), Some(Action::ProfileSaveAs));
    assert_eq!(settings(KeyCode::Char('W')), Some(Action::ProfileExport));
    assert_eq!(settings(KeyCode::Char('U')), Some(Action::ProfileImport));
}

#[test]
fn frame_key_distinguishes_transforms() {
    use lazyframe::ffmpeg::plan::{Flip, Rotation};
    use lazyframe::media::cache::FrameKey;

    let plain = FrameKey::new(1.0, 640);
    let rotated = FrameKey::with_transform(1.0, 640, Rotation::Cw90, Flip::None);
    let flipped = FrameKey::with_transform(1.0, 640, Rotation::None, Flip::Horizontal);
    assert_eq!(plain.transform, 0);
    assert_ne!(plain, rotated);
    assert_ne!(plain, flipped);
    assert_ne!(rotated, flipped);
}

#[test]
fn segment_exports_drive_the_planned_command_list() {
    use lazyframe::ffmpeg::plan::TimestampSec;

    let mut app = fake_app();
    app.settings.start = TimestampSec(1.0);
    app.settings.end = TimestampSec(2.0);
    app.handle_action(Action::SegmentAdd);
    app.settings.start = TimestampSec(5.0);
    app.settings.end = TimestampSec(6.0);
    app.handle_action(Action::SegmentAdd);
    app.recompute_plan(false);

    // two segments, separate files: one command per segment, each writing a part file.
    assert_eq!(app.commands.len(), 2, "{:?}", app.commands);
    let text = app.command_text();
    assert!(text.contains("_part01."), "{text}");
    assert!(text.contains("_part02."), "{text}");

    // concat mode adds the join command and targets the normal output name.
    app.handle_action(Action::SegmentToggleConcat);
    app.recompute_plan(false);
    assert_eq!(app.commands.len(), 3, "{:?}", app.commands);
    assert!(
        app.commands
            .last()
            .is_some_and(|c| c.label.contains("concat"))
    );
}

#[test]
fn fx_tab_mouse_hits_the_right_rows_for_subtitles_and_profile() {
    use lazyframe::action::SettingsTab;
    use lazyframe::ui::layout::PaneLayout;
    use ratatui::crossterm::event::{KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
    use ratatui::layout::Rect;

    let mut app = fake_app();
    app.focus = Focus::Settings;
    app.settings_tab = SettingsTab::More;
    let settings = Rect::new(10, 2, 34, 18);
    app.last_layout = Some(PaneLayout {
        title: Rect::new(0, 0, 80, 1),
        // keep the other panes narrow: clicks on the settings pane must not
        // land inside an overlapping fake rect.
        preview: Rect::new(0, 3, 8, 10),
        timeline: Rect::new(0, 14, 8, 5),
        settings,
        cmd: Some(Rect::new(0, 20, 80, 1)),
        hint: Rect::new(0, 21, 80, 1),
    });
    let click = |row: u16| MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: 20,
        row,
        modifiers: KeyModifiers::NONE,
    };

    // sections: trim header 0, two rows, divider, transform header 4, three rows,
    // divider, output header 8, aspect 9, subtitles 10, divider, profile header 12, profile 13.
    let subtitles_row = settings.y + 1 + 10;
    app.handle_mouse(click(subtitles_row));
    assert_eq!(app.settings_row, 5, "first click selects the subtitles row");
    let before = app.settings.keep_subtitles;
    app.handle_mouse(click(subtitles_row));
    assert_eq!(
        app.settings.keep_subtitles, !before,
        "second click toggles it"
    );

    let profile_row = settings.y + 1 + 13;
    app.handle_mouse(click(profile_row));
    assert_eq!(app.settings_row, 6);
    app.handle_mouse(click(profile_row));
    assert!(app.profile_picker_open, "second click opens the picker");

    // a click inside the picker must never apply a profile blindly.
    let active = app.active_profile.clone();
    app.handle_mouse(click(10));
    assert!(!app.profile_picker_open);
    assert_eq!(app.active_profile, active);
}
