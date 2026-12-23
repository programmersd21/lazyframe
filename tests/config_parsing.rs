use lazyframe::config::{Config, parse_str};
use lazyframe::ffmpeg::plan::Container;

#[test]
fn empty_config_uses_defaults() {
    let (cfg, warnings) = parse_str("");
    assert!(warnings.is_empty());
    assert_eq!(cfg, Config::default());
}

#[test]
fn partial_config_merges_onto_defaults() {
    let (cfg, warnings) = parse_str(
        r#"
[ui]
theme = "vesper"

[defaults]
container = "mkv"
"#,
    );
    assert!(warnings.is_empty());
    assert_eq!(cfg.theme, "vesper");
    assert_eq!(cfg.container, Container::Mkv);
    assert_eq!(cfg.audio_bitrate_kbps, 128);
}

#[test]
fn unknown_key_warns() {
    let (_cfg, warnings) = parse_str(
        r#"
[ui]
themee = "mocha"
"#,
    );
    assert_eq!(warnings.len(), 1);
    assert!(warnings[0].contains("ui.themee"));
}

#[test]
fn bad_type_warns_and_keeps_default() {
    let (cfg, warnings) = parse_str(
        r#"
[scrub]
debounce_ms = "fast"
"#,
    );
    assert_eq!(warnings.len(), 1);
    assert_eq!(cfg.scrub_debounce_ms, 70);
}

#[test]
fn image_protocol_config_supports_halfblock_and_rejects_unknown_values() {
    let (cfg, warnings) = parse_str("[ui]\nimage_protocol = 'HALFBLOCK'\n");
    assert_eq!(cfg.image_protocol, "halfblock");
    assert!(warnings.is_empty());

    let (cfg, warnings) = parse_str("[ui]\nimage_protocol = 'kittyish'\n");
    assert_eq!(cfg.image_protocol, "auto");
    assert!(warnings.iter().any(|w| w.contains("ui.image_protocol")));
}

#[test]
fn profiles_section_round_trips_through_config() {
    use lazyframe::profile::{ExportProfile, export_profiles_to_path};

    let profiles = ExportProfile::builtins();
    let path = std::env::temp_dir().join(format!(
        "lazyframe-profiles-config-test-{}.toml",
        std::process::id()
    ));
    export_profiles_to_path(&path, &profiles).expect("export profiles");
    let text = std::fs::read_to_string(&path).expect("read exported profiles");
    let _ = std::fs::remove_file(&path);

    let (cfg, warnings) = parse_str(&text);
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(cfg.profiles, profiles);
}

#[test]
fn oversized_numeric_settings_keep_defaults() {
    let (cfg, warnings) = parse_str(
        "[defaults]\naudio_bitrate_kbps = 4294967296\ngif_fps = 4294967296\ngif_width = 4294967296\n[scrub]\ndebounce_ms = 4294967296\n",
    );
    assert_eq!(cfg.audio_bitrate_kbps, 128);
    assert_eq!(cfg.gif_fps, 15);
    assert_eq!(cfg.gif_width, 480);
    assert_eq!(cfg.scrub_debounce_ms, 70);
    assert_eq!(warnings.len(), 4);
}
