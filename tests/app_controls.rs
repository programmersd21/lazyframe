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
