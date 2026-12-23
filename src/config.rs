// configuration loader. partial toml files merge onto defaults; unknown keys warn instead of
// silently passing so a typo like `ui.themee` never leaves the user wondering why colors ignored it.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::Deserialize;

use crate::error::AppError;
use crate::ffmpeg::plan::{
    AspectMode, Container, EncoderChoice, Flip, Rotation, Settings, TimestampSec, TrimMode,
};

static CONFIG_TEMP_NONCE: AtomicU64 = AtomicU64::new(0);

/// one target-size preset shown on the `d` cycle.
#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct SizePreset {
    pub label: String,
    pub mb: f64,
}

/// complete runtime config merged from defaults and optional toml file.
#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub theme: String,
    pub image_protocol: String,
    pub diff_highlight_ms: u64,
    pub container: Container,
    pub encoder: EncoderChoice,
    pub hwaccel: String,
    pub audio_bitrate_kbps: u32,
    pub strip_metadata: bool,
    pub keyframe_snap: bool,
    pub gif_fps: u32,
    pub gif_width: u32,
    pub frame_grab_format: String,
    pub output_dir: String,
    pub output_template: String,
    pub confirm_overwrite: bool,
    pub scrub_debounce_ms: u64,
    pub coarse_step_sec: f64,
    pub headroom: f64,
    pub presets: Vec<SizePreset>,
    pub trim_mode: TrimMode,
    pub keep_subtitles: bool,
    pub loudnorm: bool,
    pub aspect_mode: AspectMode,
    pub profiles: Vec<crate::profile::ExportProfile>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            theme: "mocha".into(),
            image_protocol: "auto".into(),
            diff_highlight_ms: 1500,
            container: Container::Mp4,
            encoder: EncoderChoice::Auto,
            hwaccel: "auto".into(),
            audio_bitrate_kbps: 128,
            strip_metadata: false,
            keyframe_snap: true,
            gif_fps: 15,
            gif_width: 480,
            frame_grab_format: "png".into(),
            output_dir: String::new(),
            output_template: "{stem}_{mode}_{size}.{ext}".into(),
            confirm_overwrite: true,
            scrub_debounce_ms: 70,
            coarse_step_sec: 5.0,
            headroom: 0.03,
            trim_mode: TrimMode::Fast,
            keep_subtitles: true,
            loudnorm: false,
            aspect_mode: AspectMode::Fit,
            profiles: Vec::new(),
            presets: vec![
                SizePreset {
                    label: "discord".into(),
                    mb: 9.5,
                },
                SizePreset {
                    label: "whatsapp".into(),
                    mb: 15.5,
                },
                SizePreset {
                    label: "email".into(),
                    mb: 24.0,
                },
            ],
        }
    }
}

impl Config {
    /// resolves the default config path using `$XDG_CONFIG_HOME` or `$HOME/.config`.
    pub fn default_path() -> Option<PathBuf> {
        default_path_for(
            ConfigPlatform::current(),
            std::env::var_os("HOME").as_deref(),
            std::env::var_os("APPDATA").as_deref(),
            std::env::var_os("USERPROFILE").as_deref(),
            std::env::var_os("XDG_CONFIG_HOME").as_deref(),
        )
    }

    /// loads config from `path` (if it exists), returning the merged config and any warnings.
    pub fn load_from_path(path: Option<&Path>) -> (Self, Vec<String>) {
        let mut cfg = Self::default();
        let mut warnings = Vec::new();
        let Some(p) = path else {
            return (cfg, warnings);
        };
        if !p.exists() {
            return (cfg, warnings);
        }
        let content = match std::fs::read_to_string(p) {
            Ok(c) => c,
            Err(e) => {
                warnings.push(format!("config: could not read {}: {e}", p.display()));
                return (cfg, warnings);
            }
        };
        let (parsed, mut parse_warnings) = parse_str(&content);
        warnings.append(&mut parse_warnings);
        cfg = parsed;
        (cfg, warnings)
    }

    /// persists the selected theme to `~/.config/lazyframe/config.toml` (creating it if needed).
    pub fn save_theme(&self, theme: &str) -> Result<(), AppError> {
        let Some(path) = Self::default_path() else {
            return Ok(());
        };
        self.save_theme_to_path(theme, &path)
    }

    fn save_theme_to_path(&self, theme: &str, path: &Path) -> Result<(), AppError> {
        let path_buf = path.to_path_buf();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|source| AppError::ConfigWrite {
                path: path_buf.clone(),
                source,
            })?;
        }
        let existing = match std::fs::read_to_string(path) {
            Ok(existing) => existing,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(source) => {
                return Err(AppError::ConfigRead {
                    path: path_buf,
                    source,
                });
            }
        };
        let updated = if existing.is_empty() {
            format!("[ui]\ntheme = \"{theme}\"\n")
        } else if let Ok(mut tbl) = toml::from_str::<toml::Table>(&existing) {
            let ui = tbl
                .entry("ui")
                .or_insert_with(|| toml::Value::Table(toml::Table::new()));
            if let Some(ui_tbl) = ui.as_table_mut() {
                ui_tbl.insert("theme".into(), toml::Value::String(theme.to_string()));
            }
            toml::to_string_pretty(&tbl).map_err(|error| AppError::ConfigWrite {
                path: path_buf.clone(),
                source: std::io::Error::other(error),
            })?
        } else if !existing.trim().is_empty() {
            return Err(AppError::ConfigWrite {
                path: path_buf,
                source: std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "refusing to replace an invalid config file",
                ),
            });
        } else {
            format!("[ui]\ntheme = \"{theme}\"\n")
        };
        let nonce = CONFIG_TEMP_NONCE.fetch_add(1, Ordering::Relaxed);
        let temp_path = path.with_extension(format!("toml.{}.{}.tmp", std::process::id(), nonce));
        let result = (|| {
            use std::io::Write;
            let mut temp = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temp_path)?;
            temp.write_all(updated.as_bytes())?;
            temp.sync_all()?;
            std::fs::rename(&temp_path, path)?;
            Ok::<(), std::io::Error>(())
        })();
        if result.is_err() {
            let _ = std::fs::remove_file(&temp_path);
        }
        result.map_err(|source| AppError::ConfigWrite {
            path: path_buf,
            source,
        })
    }

    /// persists user profiles into the main config file, preserving other sections.
    /// an invalid existing file is refused rather than replaced, same as theme saves.
    pub fn save_profiles(&self) -> Result<(), AppError> {
        let Some(path) = Self::default_path() else {
            return Ok(());
        };
        self.save_profiles_to_path(&path)
    }

    fn save_profiles_to_path(&self, path: &Path) -> Result<(), AppError> {
        let path_buf = path.to_path_buf();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|source| AppError::ConfigWrite {
                path: path_buf.clone(),
                source,
            })?;
        }
        let existing = match std::fs::read_to_string(path) {
            Ok(existing) => existing,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(source) => {
                return Err(AppError::ConfigRead {
                    path: path_buf,
                    source,
                });
            }
        };
        let updated = if existing.trim().is_empty() {
            let doc =
                toml::Value::try_from(&self.profiles).map_err(|error| AppError::ConfigWrite {
                    path: path_buf.clone(),
                    source: std::io::Error::other(error),
                })?;
            let mut tbl = toml::Table::new();
            tbl.insert("profiles".into(), doc);
            toml::to_string_pretty(&tbl).map_err(|error| AppError::ConfigWrite {
                path: path_buf.clone(),
                source: std::io::Error::other(error),
            })?
        } else if let Ok(mut tbl) = toml::from_str::<toml::Table>(&existing) {
            let doc =
                toml::Value::try_from(&self.profiles).map_err(|error| AppError::ConfigWrite {
                    path: path_buf.clone(),
                    source: std::io::Error::other(error),
                })?;
            tbl.insert("profiles".into(), doc);
            toml::to_string_pretty(&tbl).map_err(|error| AppError::ConfigWrite {
                path: path_buf.clone(),
                source: std::io::Error::other(error),
            })?
        } else {
            return Err(AppError::ConfigWrite {
                path: path_buf,
                source: std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "refusing to replace an invalid config file",
                ),
            });
        };
        let nonce = CONFIG_TEMP_NONCE.fetch_add(1, Ordering::Relaxed);
        let temp_path = path.with_extension(format!("toml.{}.{}.tmp", std::process::id(), nonce));
        let result = (|| {
            use std::io::Write;
            let mut temp = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temp_path)?;
            temp.write_all(updated.as_bytes())?;
            temp.sync_all()?;
            std::fs::rename(&temp_path, path)?;
            Ok::<(), std::io::Error>(())
        })();
        if result.is_err() {
            let _ = std::fs::remove_file(&temp_path);
        }
        result.map_err(|source| AppError::ConfigWrite {
            path: path_buf,
            source,
        })
    }

    /// builds initial `Settings` from config defaults and the probed file duration.
    pub fn initial_settings(&self, duration_sec: f64) -> Settings {
        Settings {
            start: TimestampSec(0.0),
            end: TimestampSec(duration_sec.max(0.10)),
            container: self.container,
            encoder: self.encoder,
            scale: None,
            fps: None,
            crop: None,
            target_mb: None,
            crf: None,
            audio_bitrate_kbps: self.audio_bitrate_kbps,
            mute: false,
            gain_db: 0.0,
            fade_in: 0.0,
            fade_out: 0.0,
            strip_metadata: self.strip_metadata,
            keyframe_snap: self.keyframe_snap,
            headroom: self.headroom,
            gif_fps: self.gif_fps,
            gif_width: self.gif_width,
            allow_floor_bitrate: false,
            segments: Vec::new(),
            segment_concat: false,
            trim_mode: self.trim_mode,
            rotation: Rotation::None,
            flip: Flip::None,
            keep_subtitles: self.keep_subtitles,
            loudnorm: self.loudnorm,
            aspect_mode: AspectMode::Fit,
        }
    }
}

#[derive(Clone, Copy)]
enum ConfigPlatform {
    Linux,
    MacOs,
    Windows,
    Other,
}

impl ConfigPlatform {
    fn current() -> Self {
        if cfg!(target_os = "windows") {
            Self::Windows
        } else if cfg!(target_os = "macos") {
            Self::MacOs
        } else if cfg!(target_os = "linux") {
            Self::Linux
        } else {
            Self::Other
        }
    }
}

fn default_path_for(
    platform: ConfigPlatform,
    home: Option<&std::ffi::OsStr>,
    appdata: Option<&std::ffi::OsStr>,
    user_profile: Option<&std::ffi::OsStr>,
    xdg: Option<&std::ffi::OsStr>,
) -> Option<PathBuf> {
    let platform_root = match platform {
        ConfigPlatform::Windows => appdata.map(PathBuf::from).or_else(|| {
            user_profile.map(|path| PathBuf::from(path).join("AppData").join("Roaming"))
        }),
        ConfigPlatform::MacOs => home
            .map(PathBuf::from)
            .map(|root| root.join("Library").join("Application Support")),
        ConfigPlatform::Linux => xdg
            .map(PathBuf::from)
            .filter(|root| !root.as_os_str().is_empty())
            .or_else(|| home.map(PathBuf::from).map(|root| root.join(".config"))),
        ConfigPlatform::Other => home.map(PathBuf::from).map(|root| root.join(".config")),
    }?;
    Some(platform_root.join("lazyframe").join("config.toml"))
}

/// parses a toml string onto default config values, collecting warnings for unknown keys or bad types.
pub fn parse_str(input: &str) -> (Config, Vec<String>) {
    let mut cfg = Config::default();
    let mut warnings = Vec::new();

    let table: toml::Table = match toml::from_str(input) {
        Ok(t) => t,
        Err(e) => {
            warnings.push(format!("config: parse error: {e}"));
            return (cfg, warnings);
        }
    };

    for (section, val) in table {
        match section.as_str() {
            "ui" => merge_ui(&mut cfg, val, &mut warnings),
            "defaults" => merge_defaults(&mut cfg, val, &mut warnings),
            "output" => merge_output(&mut cfg, val, &mut warnings),
            "scrub" => merge_scrub(&mut cfg, val, &mut warnings),
            "size" => merge_size(&mut cfg, val, &mut warnings),
            "profiles" => merge_profiles(&mut cfg, val, &mut warnings),
            other => warnings.push(format!("config: unknown key {other}")),
        }
    }

    (cfg, warnings)
}

fn merge_profiles(cfg: &mut Config, val: toml::Value, warnings: &mut Vec<String>) {
    match val.try_into::<Vec<crate::profile::ExportProfile>>() {
        Ok(parsed) => {
            let mut kept = Vec::new();
            for profile in parsed {
                match profile.validate() {
                    Ok(()) => kept.push(profile),
                    Err(e) => warnings.push(format!("config: dropped profile: {e}")),
                }
            }
            if !kept.is_empty() {
                cfg.profiles = kept;
            }
        }
        Err(e) => warnings.push(format!("config: bad profiles: {e}")),
    }
}

fn merge_ui(cfg: &mut Config, val: toml::Value, warnings: &mut Vec<String>) {
    let Some(tbl) = val.as_table() else {
        warnings.push("config: ui must be a table".into());
        return;
    };
    for (k, v) in tbl {
        match k.as_str() {
            "theme" => match v.as_str() {
                Some(s) => cfg.theme = s.to_string(),
                None => warnings.push("config: ui.theme must be a string".into()),
            },
            "image_protocol" => match v.as_str() {
                Some(s)
                    if [
                        "auto",
                        "kitty",
                        "sixel",
                        "iterm2",
                        "halfblock",
                        "halfblocks",
                    ]
                    .contains(&s.trim().to_ascii_lowercase().as_str()) =>
                {
                    cfg.image_protocol = s.trim().to_ascii_lowercase();
                }
                Some(_) => warnings.push(
                    "config: ui.image_protocol must be auto, kitty, sixel, iterm2, or halfblock"
                        .into(),
                ),
                None => warnings.push("config: ui.image_protocol must be a string".into()),
            },
            "diff_highlight_ms" => match v.as_integer().filter(|n| *n >= 0) {
                Some(n) => cfg.diff_highlight_ms = n as u64,
                None => warnings
                    .push("config: ui.diff_highlight_ms must be a non-negative integer".into()),
            },
            other => warnings.push(format!("config: unknown key ui.{other}")),
        }
    }
}

fn merge_defaults(cfg: &mut Config, val: toml::Value, warnings: &mut Vec<String>) {
    let Some(tbl) = val.as_table() else {
        warnings.push("config: defaults must be a table".into());
        return;
    };
    for (k, v) in tbl {
        match k.as_str() {
            "container" => match v.as_str().and_then(Container::parse) {
                Some(c) => cfg.container = c,
                None => warnings.push("config: defaults.container is invalid".into()),
            },
            "encoder" => match v.as_str().and_then(EncoderChoice::parse) {
                Some(e) => cfg.encoder = e,
                None => warnings.push("config: defaults.encoder is invalid".into()),
            },
            "hwaccel" => match v.as_str() {
                Some(s) => cfg.hwaccel = s.to_string(),
                None => warnings.push("config: defaults.hwaccel must be a string".into()),
            },
            "audio_bitrate_kbps" => match v.as_integer().filter(|n| (1..=512).contains(n)) {
                Some(n) => cfg.audio_bitrate_kbps = n as u32,
                None => warnings
                    .push("config: defaults.audio_bitrate_kbps must be between 1 and 512".into()),
            },
            "strip_metadata" => match v.as_bool() {
                Some(b) => cfg.strip_metadata = b,
                None => warnings.push("config: defaults.strip_metadata must be a bool".into()),
            },
            "keyframe_snap" => match v.as_bool() {
                Some(b) => cfg.keyframe_snap = b,
                None => warnings.push("config: defaults.keyframe_snap must be a bool".into()),
            },
            "gif_fps" => match v.as_integer().filter(|n| (1..=60).contains(n)) {
                Some(n) => cfg.gif_fps = n as u32,
                None => warnings.push("config: defaults.gif_fps must be between 1 and 60".into()),
            },
            "gif_width" => match v.as_integer().filter(|n| (2..=7680).contains(n)) {
                Some(n) => cfg.gif_width = n as u32,
                None => {
                    warnings.push("config: defaults.gif_width must be between 2 and 7680".into())
                }
            },
            "frame_grab_format" => match v.as_str() {
                Some(s) => cfg.frame_grab_format = s.to_string(),
                None => warnings.push("config: defaults.frame_grab_format must be a string".into()),
            },
            "trim_mode" => match v.as_str().and_then(TrimMode::parse) {
                Some(mode) => cfg.trim_mode = mode,
                None => warnings.push("config: defaults.trim_mode must be fast or accurate".into()),
            },
            "keep_subtitles" => match v.as_bool() {
                Some(b) => cfg.keep_subtitles = b,
                None => warnings.push("config: defaults.keep_subtitles must be a bool".into()),
            },
            "loudnorm" => match v.as_bool() {
                Some(b) => cfg.loudnorm = b,
                None => warnings.push("config: defaults.loudnorm must be a bool".into()),
            },
            "aspect_mode" => match v.as_str().and_then(AspectMode::parse) {
                Some(mode) => cfg.aspect_mode = mode,
                None => warnings.push("config: defaults.aspect_mode must be fit or fill".into()),
            },
            other => warnings.push(format!("config: unknown key defaults.{other}")),
        }
    }
}

fn merge_output(cfg: &mut Config, val: toml::Value, warnings: &mut Vec<String>) {
    let Some(tbl) = val.as_table() else {
        warnings.push("config: output must be a table".into());
        return;
    };
    for (k, v) in tbl {
        match k.as_str() {
            "dir" => match v.as_str() {
                Some(s) => cfg.output_dir = s.to_string(),
                None => warnings.push("config: output.dir must be a string".into()),
            },
            "template" => match v.as_str() {
                Some(s) => cfg.output_template = s.to_string(),
                None => warnings.push("config: output.template must be a string".into()),
            },
            "confirm_overwrite" => match v.as_bool() {
                Some(b) => cfg.confirm_overwrite = b,
                None => warnings.push("config: output.confirm_overwrite must be a bool".into()),
            },
            other => warnings.push(format!("config: unknown key output.{other}")),
        }
    }
}

fn merge_scrub(cfg: &mut Config, val: toml::Value, warnings: &mut Vec<String>) {
    let Some(tbl) = val.as_table() else {
        warnings.push("config: scrub must be a table".into());
        return;
    };
    for (k, v) in tbl {
        match k.as_str() {
            "debounce_ms" => match v.as_integer().filter(|n| (0..=5000).contains(n)) {
                Some(n) => cfg.scrub_debounce_ms = n as u64,
                None => {
                    warnings.push("config: scrub.debounce_ms must be between 0 and 5000".into())
                }
            },
            "coarse_step_sec" => match v.as_float().or_else(|| v.as_integer().map(|i| i as f64)) {
                Some(f) if f.is_finite() && (0.0..=3600.0).contains(&f) && f > 0.0 => {
                    cfg.coarse_step_sec = f
                }
                _ => {
                    warnings.push("config: scrub.coarse_step_sec must be between 0 and 3600".into())
                }
            },
            other => warnings.push(format!("config: unknown key scrub.{other}")),
        }
    }
}

fn merge_size(cfg: &mut Config, val: toml::Value, warnings: &mut Vec<String>) {
    let Some(tbl) = val.as_table() else {
        warnings.push("config: size must be a table".into());
        return;
    };
    for (k, v) in tbl {
        match k.as_str() {
            "headroom" => match v.as_float().or_else(|| v.as_integer().map(|i| i as f64)) {
                Some(f) if (0.0..=0.5).contains(&f) => cfg.headroom = f,
                _ => warnings.push("config: size.headroom must be between 0.0 and 0.5".into()),
            },
            "presets" => match v.as_array() {
                Some(arr) => {
                    let mut parsed = Vec::new();
                    for item in arr {
                        match item.clone().try_into::<SizePreset>() {
                            Ok(p) if p.mb.is_finite() && p.mb > 0.0 && p.mb <= 1_000_000.0 => {
                                parsed.push(p)
                            }
                            Ok(_) => {
                                warnings.push("config: size.presets mb must be positive".into())
                            }
                            Err(e) => warnings.push(format!("config: bad size preset: {e}")),
                        }
                    }
                    if !parsed.is_empty() {
                        cfg.presets = parsed;
                    }
                }
                None => warnings.push("config: size.presets must be an array".into()),
            },
            other => warnings.push(format!("config: unknown key size.{other}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Config, ConfigPlatform, default_path_for};
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEST_ID: AtomicU64 = AtomicU64::new(0);

    #[test]
    fn default_config_path_uses_linux_xdg_or_home_convention() {
        assert_eq!(
            default_path_for(
                ConfigPlatform::Linux,
                Some(std::ffi::OsStr::new("/home/test")),
                None,
                None,
                Some(std::ffi::OsStr::new("/tmp/config"))
            ),
            Some(std::path::PathBuf::from(
                "/tmp/config/lazyframe/config.toml"
            ))
        );
        assert_eq!(
            default_path_for(
                ConfigPlatform::Linux,
                Some(std::ffi::OsStr::new("/home/test")),
                None,
                None,
                None
            ),
            Some(std::path::PathBuf::from(
                "/home/test/.config/lazyframe/config.toml"
            ))
        );
    }

    #[test]
    fn default_config_path_uses_platform_specific_locations() {
        assert_eq!(
            default_path_for(
                ConfigPlatform::Windows,
                None,
                Some(std::ffi::OsStr::new("C:\\Users\\test\\AppData\\Roaming")),
                None,
                Some(std::ffi::OsStr::new("C:\\xdg"))
            ),
            Some(
                std::path::PathBuf::from("C:\\Users\\test\\AppData\\Roaming")
                    .join("lazyframe")
                    .join("config.toml")
            )
        );
        assert_eq!(
            default_path_for(
                ConfigPlatform::MacOs,
                Some(std::ffi::OsStr::new("/Users/test")),
                None,
                None,
                Some(std::ffi::OsStr::new("/xdg"))
            ),
            Some(std::path::PathBuf::from(
                "/Users/test/Library/Application Support/lazyframe/config.toml"
            ))
        );
    }

    fn config_path() -> (std::path::PathBuf, std::path::PathBuf) {
        let root = std::env::temp_dir().join(format!(
            "lazyframe-config-test-{}-{}",
            std::process::id(),
            TEST_ID.fetch_add(1, Ordering::Relaxed)
        ));
        let path = root.join("lazyframe").join("config.toml");
        if let Some(parent) = path.parent() {
            assert!(fs::create_dir_all(parent).is_ok());
        }
        (root, path)
    }

    #[test]
    fn theme_save_refuses_to_replace_invalid_toml() {
        let (root, path) = config_path();
        assert!(fs::write(&path, "[ui\ntheme = 'broken'\n").is_ok());
        let result = Config::default().save_theme_to_path("vesper", &path);
        assert!(result.is_err());
        assert_eq!(
            fs::read_to_string(&path).ok().as_deref(),
            Some("[ui\ntheme = 'broken'\n")
        );
        assert!(fs::remove_dir_all(root).is_ok());
    }

    #[test]
    fn theme_save_updates_existing_file_atomically() {
        let (root, path) = config_path();
        assert!(fs::write(&path, "[defaults]\ncontainer = 'mkv'\n").is_ok());
        let result = Config::default().save_theme_to_path("vesper", &path);
        assert!(result.is_ok());
        let saved = fs::read_to_string(&path).ok();
        assert!(
            saved
                .as_deref()
                .is_some_and(|s| s.contains("container = \"mkv\""))
        );
        assert!(
            saved
                .as_deref()
                .is_some_and(|s| s.contains("theme = \"vesper\""))
        );
        assert!(fs::remove_dir_all(root).is_ok());
    }
}
