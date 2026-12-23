use std::path::PathBuf;

use lazyframe::app::App;
use lazyframe::config::Config;
use lazyframe::ffmpeg::hwaccel::Capabilities;
use lazyframe::ffmpeg::probe::MediaMeta;
use lazyframe::ffmpeg::quote::quote_arg;
use lazyframe::media::cache::{FrameCache, FrameKey};
use lazyframe::ui;
use ratatui::Terminal;
use ratatui::backend::TestBackend;

fn fake_app() -> App {
    let meta = MediaMeta {
        duration_sec: 102.0,
        size_bytes: 48 * 1024 * 1024,
        width: 1920,
        height: 1080,
        fps: 60.0,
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

fn buffer_text(terminal: &Terminal<TestBackend>) -> String {
    let buf = terminal.backend().buffer();
    let mut out = String::new();
    for y in 0..buf.area.height {
        for x in 0..buf.area.width {
            out.push_str(buf[(x, y)].symbol());
        }
        out.push('\n');
    }
    out
}

#[test]
fn renders_three_panes_at_100x30_and_80x24() {
    for (w, h) in [(100, 30), (80, 24)] {
        let mut app = fake_app();
        let backend = TestBackend::new(w, h);
        let mut term = Terminal::new(backend).expect("term");
        term.draw(|f| ui::draw(f, &mut app)).expect("draw");
        let text = buffer_text(&term);
        assert!(text.contains("1 preview"));
        assert!(text.contains("2 settings"));
        assert!(text.contains("3 timeline"));
        assert!(text.contains("[stream copy]"));
        for ch in text.chars() {
            let allowed = ch.is_alphanumeric()
                || ch.is_whitespace()
                || "╭╮╰╯│─├┤┬┴┼┌┐└┘┣┫┃▸▶·—▁▂▃▄▅▆▇█>[]|=-:$.~/_+(),'?".contains(ch);
            assert!(allowed, "disallowed glyph: {ch:?}");
        }
    }
}

#[test]
fn stream_copy_marks_ignored_video_controls_and_reencode_restores_them() {
    use lazyframe::action::Action;

    let mut app = fake_app();
    app.focus = lazyframe::action::Focus::Settings;
    app.settings_row = 0;
    app.effects = tachyonfx::EffectManager::default();
    let backend = TestBackend::new(80, 24);
    let mut term = Terminal::new(backend).expect("term");
    term.draw(|f| ui::draw(f, &mut app)).expect("draw");
    let copy_text = buffer_text(&term);
    assert!(copy_text.contains("source —"));
    assert!(copy_text.contains("quality"));
    assert!(copy_text.contains("pass"));
    let resolution_y = copy_text
        .lines()
        .position(|line| line.contains("source —"))
        .expect("muted resolution row") as u16;
    let resolution_line = copy_text
        .lines()
        .nth(resolution_y as usize)
        .expect("resolution row");
    let resolution_byte = resolution_line
        .find("source —")
        .expect("muted resolution value");
    let resolution_x = resolution_line[..resolution_byte].chars().count() as u16;
    assert_eq!(
        term.backend().buffer()[(resolution_x, resolution_y)].fg,
        app.palette().muted,
        "{}",
        copy_text
            .lines()
            .nth(resolution_y as usize)
            .unwrap_or_default()
    );

    app.settings_row = 2;
    app.handle_action(Action::SettingsChange(1));
    term.draw(|f| ui::draw(f, &mut app)).expect("draw");
    assert!(!buffer_text(&term).contains("source —"));
}

#[test]
fn command_bar_truncates_with_a_right_edge_ellipsis() {
    for width in [80, 100] {
        let mut app = fake_app();
        app.commands.last_mut().expect("render command").argv = vec![
            "ffmpeg".into(),
            "-vf".into(),
            format!("scale={}:{}", "1920".repeat(30), "1080".repeat(30)),
            "clip.mp4".into(),
        ];
        let backend = TestBackend::new(width, 24);
        let mut term = Terminal::new(backend).expect("term");
        term.draw(|f| ui::draw(f, &mut app)).expect("draw");
        let cmd_y = app
            .last_layout
            .and_then(|layout| layout.cmd)
            .expect("command bar")
            .y;
        let row = (0..width)
            .map(|x| term.backend().buffer()[(x, cmd_y)].symbol())
            .collect::<String>();
        assert!(row.trim_end().ends_with("..."), "{row:?}");
    }
}

#[test]
fn command_overlay_wraps_and_scrolls_at_standard_and_narrow_widths() {
    use lazyframe::action::Action;

    for width in [80, 100] {
        let mut app = fake_app();
        app.commands[0].argv = std::iter::once("ffmpeg".to_string())
            .chain((0..200).map(|idx| format!("filter-segment-{idx:03}")))
            .collect();
        app.command_open = true;
        let backend = TestBackend::new(width, 24);
        let mut term = Terminal::new(backend).expect("term");
        term.draw(|f| ui::draw(f, &mut app)).expect("draw");

        assert!(buffer_text(&term).contains("ffmpeg command"));
        assert!(app.command_max_scroll > 0);
        app.handle_action(Action::CommandScroll(16));
        assert_eq!(app.command_scroll, 16);
        app.handle_action(Action::CommandScroll(100_000));
        assert_eq!(app.command_scroll, app.command_max_scroll);
        assert!(app.command_text().contains("filter-segment-199"));
    }
}

#[test]
fn command_overlay_keys_copy_scroll_and_dismiss() {
    use lazyframe::action::{Action, Focus};
    use lazyframe::event::map_key;
    use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    let map = |code| {
        map_key(
            KeyEvent::new(code, KeyModifiers::NONE),
            Focus::Preview,
            false,
            lazyframe::event::ModalState {
                command_open: true,
                ..Default::default()
            },
        )
    };
    assert_eq!(map(KeyCode::Char('y')), Some(Action::CopyCmd));
    assert_eq!(map(KeyCode::Char('j')), Some(Action::CommandScroll(1)));
    assert_eq!(map(KeyCode::Esc), Some(Action::CloseOverlay));
    assert_eq!(map(KeyCode::Char('v')), Some(Action::CloseOverlay));
    assert_eq!(map(KeyCode::Char('q')), Some(Action::CloseOverlay));
}

#[test]
fn too_small_terminal_shows_message() {
    let mut app = fake_app();
    let backend = TestBackend::new(79, 23);
    let mut term = Terminal::new(backend).expect("term");
    term.draw(|f| ui::draw(f, &mut app)).expect("draw");
    let text = buffer_text(&term);
    assert!(text.contains("terminal too small, need 80x24"));
}

#[test]
fn quote_handles_spaces_quotes_and_unicode() {
    assert_eq!(quote_arg("clip.mp4"), "clip.mp4");
    assert_eq!(quote_arg("my clip.mp4"), "'my clip.mp4'");
    assert_eq!(quote_arg("it's.mp4"), "'it'\\''s.mp4'");
    assert_eq!(quote_arg("café.mp4"), "'café.mp4'");
}

#[test]
fn frame_cache_evicts_lru() {
    let mut cache = FrameCache::new(2, 1024 * 1024);
    let img = image::DynamicImage::new_rgba8(10, 10);
    let k1 = FrameKey::new(0.0, 100);
    let k2 = FrameKey::new(1.0, 100);
    let k3 = FrameKey::new(2.0, 100);
    cache.insert(k1, img.clone());
    cache.insert(k2, img.clone());
    assert!(cache.get(k1).is_some()); // promote k1
    cache.insert(k3, img);
    assert!(cache.get(k1).is_some());
    assert!(cache.get(k2).is_none());
    assert!(cache.get(k3).is_some());
}

#[test]
fn fx_tab_renders_grouped_sections_at_minimum_size() {
    use lazyframe::action::SettingsTab;

    let mut app = fake_app();
    app.settings_tab = SettingsTab::More;
    let backend = TestBackend::new(80, 24);
    let mut term = Terminal::new(backend).expect("term");
    term.draw(|f| ui::draw(f, &mut app)).expect("draw");
    let text = buffer_text(&term);
    for needle in [
        "trim",
        "trim mode",
        "segments",
        "transform",
        "rotation",
        "flip",
        "output",
        "aspect",
        "subtitles",
        "profile",
    ] {
        assert!(text.contains(needle), "missing {needle:?}:\n{text}");
    }
}

#[test]
fn preview_pane_shows_active_transform_indicator() {
    use lazyframe::ffmpeg::plan::Rotation;

    let mut app = fake_app();
    app.settings.rotation = Rotation::Cw90;
    let backend = TestBackend::new(100, 30);
    let mut term = Terminal::new(backend).expect("term");
    term.draw(|f| ui::draw(f, &mut app)).expect("draw");
    let text = buffer_text(&term);
    assert!(text.contains("rot 90° cw"), "{text}");
}

#[test]
fn profile_picker_renders_list_and_detail_at_minimum_size() {
    let mut app = fake_app();
    app.profile_picker_open = true;
    app.profile_picker_sel = 1;
    let backend = TestBackend::new(80, 24);
    let mut term = Terminal::new(backend).expect("term");
    term.draw(|f| ui::draw(f, &mut app)).expect("draw");
    let text = buffer_text(&term);
    assert!(text.contains("profiles"), "{text}");
    assert!(text.contains("enter apply"), "{text}");
    assert!(text.contains("youtube"), "{text}");
    assert!(text.contains("▸"), "{text}");
}
