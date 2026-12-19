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
                || "╭╮╰╯│─├┤┬┴┼┌┐└┘┣┫┃▸▶·▁▂▃▄▅▆▇█>[]|=-:$.~/_+(),'?".contains(ch);
            assert!(allowed, "disallowed glyph: {ch:?}");
        }
    }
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
