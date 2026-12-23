// saved export profiles: named settings snapshots that round-trip through toml.
// a profile deliberately excludes trim points and segments, because those belong
// to the current file, not to a reusable export recipe.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};

use crate::error::AppError;
use crate::ffmpeg::plan::{
    AspectMode, Container, CropBox, EncoderChoice, Flip, Rotation, Scale, Settings, TrimMode,
};

static PROFILE_TEMP_NONCE: AtomicU64 = AtomicU64::new(0);

/// one named bundle of export settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExportProfile {
    pub name: String,
    pub container: Container,
    pub encoder: EncoderChoice,
    pub scale: Option<Scale>,
    pub fps: Option<u32>,
    pub crop: Option<CropBox>,
    pub target_mb: Option<f64>,
    pub crf: Option<u8>,
    pub audio_bitrate_kbps: u32,
    pub mute: bool,
    pub gain_db: f32,
    pub fade_in: f64,
    pub fade_out: f64,
    pub strip_metadata: bool,
    pub loudnorm: bool,
    pub keep_subtitles: bool,
    pub trim_mode: TrimMode,
    pub rotation: Rotation,
    pub flip: Flip,
    pub gif_fps: u32,
    pub gif_width: u32,
    pub headroom: f64,
    /// letterbox vs center-crop when the target box aspect differs. defaulted so
    /// profile files written before this field existed still import.
    #[serde(default = "default_aspect_mode")]
    pub aspect_mode: AspectMode,
}

fn default_aspect_mode() -> AspectMode {
    AspectMode::Fit
}

impl ExportProfile {
    /// snapshots the export-relevant fields of `settings` under `name`.
    pub fn from_settings(name: &str, settings: &Settings) -> Self {
        Self {
            name: name.to_string(),
            container: settings.container,
            encoder: settings.encoder,
            scale: settings.scale,
            fps: settings.fps,
            crop: settings.crop,
            target_mb: settings.target_mb,
            crf: settings.crf,
            audio_bitrate_kbps: settings.audio_bitrate_kbps,
            mute: settings.mute,
            gain_db: settings.gain_db,
            fade_in: settings.fade_in,
            fade_out: settings.fade_out,
            strip_metadata: settings.strip_metadata,
            loudnorm: settings.loudnorm,
            keep_subtitles: settings.keep_subtitles,
            trim_mode: settings.trim_mode,
            rotation: settings.rotation,
            flip: settings.flip,
            gif_fps: settings.gif_fps,
            gif_width: settings.gif_width,
            headroom: settings.headroom,
            aspect_mode: settings.aspect_mode,
        }
    }

    /// writes this profile onto `settings`, clamping any stored crop into the
    /// current file's dimensions so a profile saved on a 4k clip cannot produce
    /// an out-of-bounds crop on a 720p one. trim points and segments stay untouched.
    pub fn apply_to(&self, settings: &mut Settings, src_w: u32, src_h: u32) {
        settings.container = self.container;
        settings.encoder = self.encoder;
        settings.scale = self.scale;
        settings.fps = self.fps;
        settings.crop = self.crop.map(|c| c.clamped_to(src_w.max(2), src_h.max(2)));
        settings.target_mb = self.target_mb;
        settings.crf = self.crf;
        settings.audio_bitrate_kbps = self.audio_bitrate_kbps;
        settings.mute = self.mute;
        settings.gain_db = self.gain_db;
        settings.fade_in = self.fade_in;
        settings.fade_out = self.fade_out;
        settings.strip_metadata = self.strip_metadata;
        settings.loudnorm = self.loudnorm;
        settings.keep_subtitles = self.keep_subtitles;
        settings.trim_mode = self.trim_mode;
        settings.rotation = self.rotation;
        settings.flip = self.flip;
        settings.gif_fps = self.gif_fps;
        settings.gif_width = self.gif_width;
        settings.headroom = self.headroom;
        settings.aspect_mode = self.aspect_mode;
        settings.allow_floor_bitrate = false;
    }

    /// rejects profiles whose numbers would blow up the planner or the ui edits later.
    pub fn validate(&self) -> Result<(), String> {
        let name = self.name.trim();
        if name.is_empty() || name.chars().count() > 64 || name.chars().any(|c| c.is_control()) {
            return Err(format!("invalid profile name `{}`", self.name));
        }
        if self
            .target_mb
            .is_some_and(|mb| !mb.is_finite() || mb <= 0.0)
        {
            return Err(format!(
                "profile `{}`: target_mb must be positive",
                self.name
            ));
        }
        if self.crf.is_some_and(|crf| crf > 51) {
            return Err(format!("profile `{}`: crf must be <= 51", self.name));
        }
        if !(1..=512).contains(&self.audio_bitrate_kbps) {
            return Err(format!(
                "profile `{}`: audio_bitrate_kbps out of range",
                self.name
            ));
        }
        if !self.gain_db.is_finite() || !self.fade_in.is_finite() || !self.fade_out.is_finite() {
            return Err(format!("profile `{}`: non-finite audio value", self.name));
        }
        if !(0.0..=30.0).contains(&self.fade_in) || !(0.0..=30.0).contains(&self.fade_out) {
            return Err(format!("profile `{}`: fade out of range", self.name));
        }
        if !(0.0..=0.5).contains(&self.headroom) {
            return Err(format!("profile `{}`: headroom out of range", self.name));
        }
        if !(1..=60).contains(&self.gif_fps) || !(2..=7680).contains(&self.gif_width) {
            return Err(format!(
                "profile `{}`: gif settings out of range",
                self.name
            ));
        }
        if self.fps.is_some_and(|fps| !(1..=240).contains(&fps)) {
            return Err(format!("profile `{}`: fps out of range", self.name));
        }
        Ok(())
    }

    fn base(name: &str) -> Self {
        Self {
            name: name.to_string(),
            container: Container::Mp4,
            encoder: EncoderChoice::Auto,
            scale: None,
            fps: None,
            crop: None,
            target_mb: None,
            crf: None,
            audio_bitrate_kbps: 128,
            mute: false,
            gain_db: 0.0,
            fade_in: 0.0,
            fade_out: 0.0,
            strip_metadata: false,
            loudnorm: false,
            keep_subtitles: true,
            trim_mode: TrimMode::Fast,
            rotation: Rotation::None,
            flip: Flip::None,
            gif_fps: 15,
            gif_width: 480,
            headroom: 0.03,
            aspect_mode: AspectMode::Fit,
        }
    }

    /// built-in starting points offered before any user profile exists.
    /// order matters for h/l cycling and the picker: platform exports first,
    /// then pure resolution caps, then size/format extremes, then the odd ones.
    /// these are sensible starting points, not promises about what any platform
    /// accepts today - upload requirements change and profiles are editable.
    pub fn builtins() -> Vec<ExportProfile> {
        // a platform box: exact target dimensions, mp4/aac, source frame rate.
        // vertical targets default to fill (crop) because letterboxed shorts look
        // broken; landscape targets default to fit. the planner always prints
        // which choice is in effect, so nothing happens silently either way.
        let platform = |name: &str, w: u32, h: u32| {
            let mut profile = Self::base(name);
            profile.container = Container::Mp4;
            profile.scale = Some(Scale::Exact(w, h));
            profile.aspect_mode = if h > w {
                AspectMode::Fill
            } else {
                AspectMode::Fit
            };
            profile
        };

        let res = |name: &str, height: u32| {
            let mut profile = Self::base(name);
            profile.scale = Some(Scale::Height(height));
            profile
        };

        let mut balanced = Self::base("balanced mp4");
        balanced.container = Container::Mp4;

        let mut small = Self::base("discord");
        small.scale = Some(Scale::Height(720));
        small.target_mb = Some(9.5);

        let mut whatsapp = Self::base("whatsapp");
        whatsapp.scale = Some(Scale::Height(720));
        whatsapp.target_mb = Some(15.5);

        let mut email = Self::base("email");
        email.target_mb = Some(24.0);

        let mut gif = Self::base("gif preview");
        gif.container = Container::Gif;

        let mut audio = Self::base("audio mp3");
        audio.container = Container::Mp3;
        audio.audio_bitrate_kbps = 192;

        let mut archive = Self::base("archive");
        archive.container = Container::Mkv;
        archive.crf = Some(18);

        let mut web = Self::base("web");
        web.scale = Some(Scale::Height(720));
        web.crf = Some(26);

        let mut lossless = Self::base("lossless (large)");
        lossless.container = Container::Mkv;
        lossless.crf = Some(0);

        vec![
            platform("youtube", 1920, 1080),
            platform("youtube shorts", 1080, 1920),
            platform("youtube 4k", 3840, 2160),
            platform("youtube 1440p", 2560, 1440),
            platform("youtube 720p", 1280, 720),
            platform("instagram reels", 1080, 1920),
            platform("instagram stories", 1080, 1920),
            platform("instagram feed", 1080, 1080),
            platform("instagram portrait", 1080, 1350),
            platform("tiktok", 1080, 1920),
            platform("facebook reels", 1080, 1920),
            platform("linkedin", 1920, 1080),
            platform("x / twitter", 1920, 1080),
            balanced,
            res("1080p", 1080),
            res("720p", 720),
            res("480p", 480),
            res("2160p (4k source)", 2160),
            small,
            whatsapp,
            email,
            gif,
            audio,
            archive,
            web,
            lossless,
        ]
    }
}

#[derive(Serialize, Deserialize)]
struct ProfileFile {
    profiles: Vec<ExportProfile>,
}

/// writes profiles as a standalone toml document (`[[profiles]]` entries).
/// the write goes through a sibling temp file + rename, same pattern as config
/// theme saves, so an interrupted export never leaves a half-written file.
pub fn export_profiles_to_path(path: &Path, profiles: &[ExportProfile]) -> Result<(), AppError> {
    for profile in profiles {
        profile
            .validate()
            .map_err(|e| AppError::Env(format!("cannot export profiles: {e}")))?;
    }
    let doc = ProfileFile {
        profiles: profiles.to_vec(),
    };
    let text = toml::to_string_pretty(&doc)
        .map_err(|e| AppError::Env(format!("cannot serialize profiles: {e}")))?;
    atomic_write(path, &text)
}

/// reads and validates a profiles document. malformed files are rejected whole
/// rather than imported halfway, so the caller never ends up with a mysterious subset.
pub fn import_profiles_from_path(path: &Path) -> Result<Vec<ExportProfile>, AppError> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| AppError::Env(format!("cannot read profiles {}: {e}", path.display())))?;
    let doc: ProfileFile = toml::from_str(&text)
        .map_err(|e| AppError::Env(format!("cannot parse profiles {}: {e}", path.display())))?;
    for profile in &doc.profiles {
        profile
            .validate()
            .map_err(|e| AppError::Env(format!("invalid profile in {}: {e}", path.display())))?;
    }
    Ok(doc.profiles)
}

/// true when `name` is taken by a built-in profile. built-ins are matched first
/// everywhere, so a user profile with the same name would be invisible shadow state.
pub fn collides_with_builtin(name: &str) -> bool {
    ExportProfile::builtins()
        .iter()
        .any(|p| p.name.eq_ignore_ascii_case(name.trim()))
}

/// appends imported profiles, renaming on collision (`name`, `name (2)`, ...).
/// collisions are compared case-insensitively because filesystems and humans both are,
/// and built-in names count as taken so imports never shadow them.
/// returns how many profiles were added.
pub fn merge_imported(existing: &mut Vec<ExportProfile>, imported: Vec<ExportProfile>) -> usize {
    let builtin_names: Vec<String> = ExportProfile::builtins()
        .into_iter()
        .map(|p| p.name.to_lowercase())
        .collect();
    let mut added = 0;
    for mut profile in imported {
        let base_name = profile.name.trim().to_string();
        let mut candidate = base_name.clone();
        let mut suffix = 2u32;
        while existing
            .iter()
            .any(|p| p.name.eq_ignore_ascii_case(&candidate))
            || builtin_names.contains(&candidate.to_lowercase())
        {
            candidate = format!("{base_name} ({suffix})");
            suffix += 1;
        }
        profile.name = candidate;
        existing.push(profile);
        added += 1;
    }
    added
}

/// same-directory temp file + rename. i keep this local instead of sharing config's
/// writer because profile export must never touch the main config file.
fn atomic_write(path: &Path, contents: &str) -> Result<(), AppError> {
    let path_buf = path.to_path_buf();
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).map_err(|source| AppError::ConfigWrite {
            path: path_buf.clone(),
            source,
        })?;
    }
    let nonce = PROFILE_TEMP_NONCE.fetch_add(1, Ordering::Relaxed);
    let temp_path = path_with_suffix(path, &format!("{}.{}.tmp", std::process::id(), nonce));
    let result = (|| {
        use std::io::Write;
        let mut temp = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp_path)?;
        temp.write_all(contents.as_bytes())?;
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

fn path_with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "profiles".into());
    name.push('.');
    name.push_str(suffix);
    match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.join(name),
        _ => PathBuf::from(name),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "lazyframe-profile-test-{}-{tag}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(std::fs::create_dir_all(&dir).is_ok());
        dir
    }

    #[test]
    fn export_import_round_trip_preserves_profiles() {
        let dir = temp_dir("round-trip");
        let path = dir.join("profiles.toml");
        let profiles: Vec<ExportProfile> = ExportProfile::builtins().into_iter().take(2).collect();
        assert!(export_profiles_to_path(&path, &profiles).is_ok());
        let imported = import_profiles_from_path(&path);
        assert_eq!(imported.ok(), Some(profiles));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn malformed_import_is_rejected_whole() {
        let dir = temp_dir("malformed");
        let path = dir.join("profiles.toml");
        assert!(std::fs::write(&path, "not = [valid").is_ok());
        assert!(import_profiles_from_path(&path).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn merge_renames_on_case_insensitive_collision() {
        let mut existing = vec![ExportProfile::base("Discord")];
        let imported = vec![ExportProfile::base("discord"), ExportProfile::base("other")];
        let added = merge_imported(&mut existing, imported);
        assert_eq!(added, 2);
        assert_eq!(existing[1].name, "discord (2)");
        assert_eq!(existing[2].name, "other");
    }

    #[test]
    fn merge_never_shadows_builtin_names() {
        let mut existing = Vec::new();
        let imported = vec![
            ExportProfile::base("youtube"),
            ExportProfile::base("TikTok"),
        ];
        let added = merge_imported(&mut existing, imported);
        assert_eq!(added, 2);
        assert_eq!(existing[0].name, "youtube (2)");
        assert_eq!(existing[1].name, "TikTok (2)");
        assert!(collides_with_builtin("YouTube"));
        assert!(!collides_with_builtin("my preset"));
    }

    #[test]
    fn apply_clamps_crop_and_preserves_trim() {
        use crate::ffmpeg::plan::{CropBox, TimestampSec};
        let mut profile = ExportProfile::base("cropped");
        profile.crop = Some(CropBox {
            x: 900,
            y: 0,
            w: 4000,
            h: 2000,
        });
        let mut settings = crate::config::Config::default().initial_settings(42.0);
        settings.start = TimestampSec(3.0);
        settings.end = TimestampSec(9.0);
        profile.apply_to(&mut settings, 1280, 720);
        assert_eq!(settings.start, TimestampSec(3.0));
        let crop = settings.crop;
        assert!(crop.is_some_and(|c| c.x + c.w <= 1280 && c.y + c.h <= 720));
    }
}
