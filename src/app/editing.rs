use super::*;

impl App {
    pub(super) fn toggle_crop(&mut self) {
        if self.meta.is_audio_only() {
            self.set_toast("no video stream to crop", true);
            return;
        }
        if self.settings.crop.is_some() {
            self.aspect = AspectRatio::Free;
            self.edit(|s| s.crop = None);
            self.set_toast("crop off", false);
        } else {
            let (w, h) = (self.meta.width, self.meta.height);
            self.aspect = AspectRatio::Free;
            self.edit(|s| s.crop = Some(CropBox { x: 0, y: 0, w, h }.even_aligned()));
            self.set_toast("crop on · r aspect · hjkl pan · HJKL resize", false);
        }
    }

    pub(super) fn pan_crop(&mut self, dx: i32, dy: i32) {
        let Some(c) = self.settings.crop else {
            return;
        };
        let step =
            ((((self.meta.width.min(self.meta.height) as f64) * 0.01).round() as u32).max(2)) & !1;
        let (sw, sh) = (self.meta.width, self.meta.height);
        let max_x = sw.saturating_sub(c.w);
        let max_y = sh.saturating_sub(c.h);
        let nx = (c.x as i64 + dx as i64 * step as i64).clamp(0, max_x as i64) as u32;
        let ny = (c.y as i64 + dy as i64 * step as i64).clamp(0, max_y as i64) as u32;
        self.edit(|s| {
            s.crop = Some(
                CropBox {
                    x: nx,
                    y: ny,
                    w: c.w,
                    h: c.h,
                }
                .clamped_to(sw, sh),
            );
        });
    }

    pub(super) fn resize_crop(&mut self, dw: i32, dh: i32) {
        let Some(c) = self.settings.crop else {
            return;
        };
        let step = (((self.meta.width.min(self.meta.height) as f64) * 0.02)
            .round()
            .max(4.0) as u32)
            & !1;
        let (sw, sh) = (self.meta.width, self.meta.height);
        let (nw, nh) = resized_crop_size(c, (sw, sh), self.aspect.ratio(), (dw, dh), step);
        self.edit(|s| {
            s.crop = Some(
                CropBox {
                    x: c.x,
                    y: c.y,
                    w: nw,
                    h: nh,
                }
                .clamped_to(sw, sh),
            );
        });
    }

    pub(super) fn cycle_crop_aspect(&mut self) {
        if self.meta.is_audio_only() {
            self.set_toast("no video stream to crop", true);
            return;
        }
        self.aspect = self.aspect.next();
        let (sw, sh) = (self.meta.width, self.meta.height);
        if let Some(r) = self.aspect.ratio() {
            let crop = centered_aspect_crop(sw, sh, r);
            self.edit(|s| s.crop = Some(crop));
        }
        self.set_toast(format!("aspect {}", self.aspect.label()), false);
    }
}

pub(super) fn parse_bool_typed(value: &str) -> Option<bool> {
    match value {
        "1" | "on" | "true" | "yes" => Some(true),
        "0" | "off" | "false" | "no" => Some(false),
        _ => None,
    }
}

pub(super) fn parse_scale_typed(value: &str) -> Option<Option<Scale>> {
    match value {
        "source" | "native" | "none" | "off" | "auto" => return Some(None),
        _ => {}
    }
    if let Some(height) = value.strip_suffix('p') {
        if let Ok(height) = height.parse::<u32>()
            && (2..=16384).contains(&height)
        {
            return Some(Some(Scale::Height(height)));
        }
        return None;
    }
    if let Some(width) = value.strip_suffix('w') {
        if let Ok(width) = width.parse::<u32>()
            && (2..=16384).contains(&width)
        {
            return Some(Some(Scale::Width(width)));
        }
        return None;
    }
    if let Some((width, height)) = value.split_once('x') {
        let (Ok(width), Ok(height)) = (width.parse::<u32>(), height.parse::<u32>()) else {
            return None;
        };
        if (2..=16384).contains(&width) && (2..=16384).contains(&height) {
            return Some(Some(Scale::Exact(width & !1, height & !1)));
        }
        return None;
    }
    if let Ok(height) = value.parse::<u32>()
        && (2..=16384).contains(&height)
    {
        return Some(Some(Scale::Height(height)));
    }
    None
}

pub(super) fn parse_crop_typed(value: &str, src_w: u32, src_h: u32) -> Option<Option<CropBox>> {
    match value {
        "off" | "none" | "no" => return Some(None),
        "full" | "on" | "yes" => {
            return Some(Some(
                CropBox {
                    x: 0,
                    y: 0,
                    w: src_w,
                    h: src_h,
                }
                .even_aligned()
                .clamped_to(src_w, src_h),
            ));
        }
        _ => {}
    }
    let (dims, pos) = match value.split_once('+') {
        Some((dims, pos)) => (dims, Some(pos)),
        None => (value, None),
    };
    let (w, h) = dims.split_once('x')?;
    let (w, h) = (w.parse::<u32>().ok()?, h.parse::<u32>().ok()?);
    let (x, y) = if let Some(pos) = pos {
        let (x, y) = pos.split_once('+')?;
        (x.parse::<u32>().ok()?, y.parse::<u32>().ok()?)
    } else {
        (0, 0)
    };
    if w < 2 || h < 2 {
        return None;
    }
    Some(Some(CropBox { x, y, w, h }.clamped_to(src_w, src_h)))
}

fn centered_aspect_crop(src_w: u32, src_h: u32, ratio: f64) -> CropBox {
    let sw = src_w.max(2);
    let sh = src_h.max(2);
    let ratio = if ratio.is_finite() && ratio > 0.0 {
        ratio
    } else {
        sw as f64 / sh as f64
    };
    let mut w = sw;
    let mut h = ((w as f64) / ratio).round().max(2.0) as u32;
    if h > sh {
        h = sh;
        w = ((h as f64) * ratio).round().max(2.0) as u32;
    }
    let w = (w & !1).clamp(2, sw);
    let h = (h & !1).clamp(2, sh);
    let x = (sw.saturating_sub(w)) / 2;
    let y = (sh.saturating_sub(h)) / 2;
    CropBox { x, y, w, h }.clamped_to(sw, sh).even_aligned()
}

fn resized_crop_size(
    crop: CropBox,
    source: (u32, u32),
    ratio: Option<f64>,
    delta: (i32, i32),
    step: u32,
) -> (u32, u32) {
    let (src_w, src_h) = source;
    let (dw, dh) = delta;
    let (cur_w, cur_h) = (crop.w, crop.h);
    let max_w = src_w.max(2);
    let max_h = src_h.max(2);
    let step = step.max(2);
    let adjust = |current: u32, delta: i32| -> u32 {
        (current as i64 + delta as i64 * step as i64).clamp(2, u32::MAX as i64) as u32
    };
    let mut w = adjust(cur_w, dw);
    let mut h = adjust(cur_h, dh);
    if let Some(ratio) = ratio.filter(|ratio| ratio.is_finite() && *ratio > 0.0) {
        if dw != 0 || dh == 0 {
            h = ((w as f64) / ratio).round().max(2.0) as u32;
        } else {
            w = ((h as f64) * ratio).round().max(2.0) as u32;
        }
        if w > max_w || h > max_h {
            let scale = (max_w as f64 / w as f64).min(max_h as f64 / h as f64);
            w = ((w as f64) * scale).round().max(2.0) as u32;
            h = ((h as f64) * scale).round().max(2.0) as u32;
        }
    }
    let w = (w & !1).clamp(2, max_w & !1).max(2);
    let h = (h & !1).clamp(2, max_h & !1).max(2);
    (w, h)
}

impl App {
    pub fn settings_row_count(&self) -> usize {
        match self.settings_tab {
            SettingsTab::Encode => 8,
            SettingsTab::Audio => 7,
            SettingsTab::More => 7,
        }
    }

    pub fn active_preset_label(&self) -> Option<&str> {
        let target = self.settings.target_mb?;
        self.config
            .presets
            .iter()
            .find(|p| (p.mb - target).abs() < 0.05)
            .map(|p| p.label.as_str())
    }

    pub(super) fn cycle_size_preset(&mut self) {
        if self.config.presets.is_empty() {
            self.set_toast("no size presets configured", true);
            return;
        }
        let current = self.settings.target_mb.and_then(|target| {
            self.config
                .presets
                .iter()
                .position(|preset| (preset.mb - target).abs() < 0.05)
        });
        let next = match current {
            Some(i) if i + 1 < self.config.presets.len() => Some(i + 1),
            Some(_) => None,
            None => Some(0),
        };
        let chosen = next.and_then(|i| {
            self.config
                .presets
                .get(i)
                .map(|preset| (preset.label.clone(), preset.mb))
        });
        let next_mb = chosen.as_ref().map(|(_, mb)| *mb);
        self.edit(|s| s.target_mb = next_mb);
        if let Some((label, mb)) = chosen {
            self.set_toast(format!("size preset {label} · {mb:.1}mb"), false);
        } else {
            self.set_toast("size preset off", false);
        }
    }

    pub(super) fn change_setting(&mut self, dir: i32, coarse: bool) {
        match self.settings_tab {
            SettingsTab::Encode => match self.settings_row {
                0 => {
                    let cur = Container::ALL
                        .iter()
                        .position(|c| *c == self.settings.container)
                        .unwrap_or(0) as i32;
                    let len = Container::ALL.len() as i32;
                    let next = Container::ALL[(cur + dir).rem_euclid(len) as usize];
                    self.edit(|s| s.container = next);
                }
                1 => {
                    let mut choices = vec![EncoderChoice::Auto, EncoderChoice::Copy];
                    for e in self.caps.available_encoders() {
                        choices.push(EncoderChoice::Specific(e));
                    }
                    let cur = choices
                        .iter()
                        .position(|c| *c == self.settings.encoder)
                        .unwrap_or(0) as i32;
                    let next = choices[(cur + dir).rem_euclid(choices.len() as i32) as usize];
                    self.edit(|s| s.encoder = next);
                }
                2 => {
                    const RES: [Option<u32>; 7] = [
                        None,
                        Some(2160),
                        Some(1440),
                        Some(1080),
                        Some(720),
                        Some(480),
                        Some(360),
                    ];
                    let cur_h = match self.settings.scale {
                        Some(Scale::Height(h)) => Some(h),
                        _ => None,
                    };
                    let cur = RES.iter().position(|r| *r == cur_h).unwrap_or(0) as i32;
                    let next = RES[(cur + dir).rem_euclid(RES.len() as i32) as usize];
                    self.edit(|s| s.scale = next.map(Scale::Height));
                }
                3 => {
                    const FPS: [Option<u32>; 7] = [
                        None,
                        Some(60),
                        Some(30),
                        Some(24),
                        Some(15),
                        Some(12),
                        Some(10),
                    ];
                    let cur = FPS
                        .iter()
                        .position(|f| *f == self.settings.fps)
                        .unwrap_or(0) as i32;
                    let next = FPS[(cur + dir).rem_euclid(FPS.len() as i32) as usize];
                    self.edit(|s| s.fps = next);
                }
                4 => self.toggle_crop(),
                5 => {
                    let step = if coarse { 5.0 } else { 0.5 };
                    self.edit(|s| {
                        let base = s.target_mb.unwrap_or(10.0);
                        let v = base + (dir as f64) * step;
                        s.target_mb = if v <= 0.1 {
                            None
                        } else {
                            Some((v * 10.0).round() / 10.0)
                        };
                    });
                }
                6 => {
                    let step = if coarse { 5 } else { 1 };
                    self.edit(|s| {
                        let base = s.crf.unwrap_or(Encoder::X264.default_crf()) as i32;
                        s.crf = Some((base + dir * step).clamp(0, 51) as u8);
                    });
                }
                7 => {
                    self.edit(|s| s.strip_metadata = !s.strip_metadata);
                }
                _ => {}
            },
            SettingsTab::Audio => match self.settings_row {
                0 => self.edit(|s| s.mute = !s.mute),
                1 => {
                    const BR: [u32; 7] = [64, 96, 128, 160, 192, 256, 320];
                    let cur = BR
                        .iter()
                        .position(|b| *b == self.settings.audio_bitrate_kbps)
                        .unwrap_or(2) as i32;
                    let next = BR[(cur + dir).rem_euclid(BR.len() as i32) as usize];
                    self.edit(|s| s.audio_bitrate_kbps = next);
                }
                2 => {
                    let step = if coarse { 3.0 } else { 0.5 };
                    self.edit(|s| s.gain_db = (s.gain_db + (dir as f32) * step).clamp(-20.0, 20.0));
                }
                3 => {
                    let step = if coarse { 1.0 } else { 0.25 };
                    self.edit(|s| s.fade_in = (s.fade_in + (dir as f64) * step).clamp(0.0, 30.0));
                }
                4 => {
                    let step = if coarse { 1.0 } else { 0.25 };
                    self.edit(|s| s.fade_out = (s.fade_out + (dir as f64) * step).clamp(0.0, 30.0));
                }
                5 => {
                    let count = self
                        .meta
                        .streams
                        .iter()
                        .filter(|stream| stream.kind == "audio")
                        .count();
                    if count == 0 {
                        self.set_toast("input has no audio track", true);
                        return;
                    }
                    let current = self.audio_stream as usize;
                    let next = (current as i32 + dir).rem_euclid(count as i32) as u32;
                    if next != self.audio_stream {
                        self.undo_history.push(crate::app::state::EditSnapshot {
                            settings: self.settings.clone(),
                            audio_stream: self.audio_stream,
                        });
                        if self.undo_history.len() > MAX_UNDO {
                            self.undo_history.remove(0);
                        }
                        self.redo_stack.clear();
                        self.redo_history.clear();
                        self.audio_stream = next;
                        self.recompute_plan(true);
                        self.dirty = true;
                    }
                }
                6 => self.edit(|s| s.loudnorm = !s.loudnorm),
                _ => {}
            },
            SettingsTab::More => match self.settings_row {
                0 => self.edit(|s| s.trim_mode = s.trim_mode.next()),
                1 => self.toggle_segment_concat(),
                2 => {
                    self.edit(|s| {
                        s.rotation = if dir < 0 {
                            s.rotation.prev()
                        } else {
                            s.rotation.next()
                        }
                    });
                }
                3 => {
                    self.edit(|s| {
                        s.flip = if dir < 0 {
                            s.flip.prev()
                        } else {
                            s.flip.next()
                        }
                    });
                }
                4 => {
                    if dir != 0 {
                        self.edit(|s| s.aspect_mode = s.aspect_mode.next());
                    }
                }
                5 => self.edit(|s| s.keep_subtitles = !s.keep_subtitles),
                6 => self.cycle_profile(dir),
                _ => {}
            },
        }
    }

    pub(super) fn apply_typed_value(&mut self, raw: &str) {
        let val = raw.trim();
        if val.is_empty() {
            return;
        }
        let lower = val.to_ascii_lowercase();
        let applied = match self.settings_tab {
            SettingsTab::Encode => match self.settings_row {
                0 => {
                    if let Some(container) = Container::parse(&lower) {
                        self.edit(|s| s.container = container);
                        true
                    } else {
                        false
                    }
                }
                1 => {
                    let normalized = lower.replace(' ', "_");
                    if let Some(choice) =
                        EncoderChoice::parse(&lower).or_else(|| EncoderChoice::parse(&normalized))
                    {
                        self.edit(|s| s.encoder = choice);
                        true
                    } else {
                        false
                    }
                }
                2 => {
                    if let Some(scale) = parse_scale_typed(&lower) {
                        self.edit(|s| s.scale = scale);
                        true
                    } else {
                        false
                    }
                }
                3 => {
                    if let Ok(fps) = val.parse::<u32>()
                        && (1..=240).contains(&fps)
                    {
                        self.edit(|s| s.fps = Some(fps));
                        true
                    } else {
                        false
                    }
                }
                4 => {
                    let (sw, sh) = (self.meta.width, self.meta.height);
                    if let Some(crop) = parse_crop_typed(&lower, sw, sh) {
                        self.edit(|s| s.crop = crop);
                        true
                    } else {
                        false
                    }
                }
                5 => {
                    if matches!(lower.as_str(), "off" | "none" | "auto") {
                        self.edit(|s| s.target_mb = None);
                        true
                    } else if let Ok(mb) = val.parse::<f64>()
                        && mb.is_finite()
                        && (0.1..=1_000_000.0).contains(&mb)
                    {
                        self.edit(|s| s.target_mb = Some(mb));
                        true
                    } else {
                        false
                    }
                }
                6 => {
                    if let Ok(crf) = val.parse::<u8>()
                        && crf <= 51
                    {
                        self.edit(|s| s.crf = Some(crf));
                        true
                    } else {
                        false
                    }
                }
                7 => {
                    if let Some(value) = parse_bool_typed(&lower) {
                        self.edit(|s| s.strip_metadata = value);
                        true
                    } else {
                        false
                    }
                }
                _ => false,
            },
            SettingsTab::Audio => match self.settings_row {
                0 => {
                    if let Some(value) = parse_bool_typed(&lower) {
                        self.edit(|s| s.mute = value);
                        true
                    } else {
                        false
                    }
                }
                1 => {
                    if let Ok(kbps) = val.parse::<u32>()
                        && (1..=512).contains(&kbps)
                    {
                        self.edit(|s| s.audio_bitrate_kbps = kbps);
                        true
                    } else {
                        false
                    }
                }
                2 => {
                    if let Ok(db) = val.parse::<f32>()
                        && db.is_finite()
                    {
                        self.edit(|s| s.gain_db = db.clamp(-20.0, 20.0));
                        true
                    } else {
                        false
                    }
                }
                3 => {
                    if let Ok(sec) = val.parse::<f64>()
                        && sec.is_finite()
                    {
                        self.edit(|s| s.fade_in = sec.clamp(0.0, 30.0));
                        true
                    } else {
                        false
                    }
                }
                4 => {
                    if let Ok(sec) = val.parse::<f64>()
                        && sec.is_finite()
                    {
                        self.edit(|s| s.fade_out = sec.clamp(0.0, 30.0));
                        true
                    } else {
                        false
                    }
                }
                6 => {
                    if let Some(value) = parse_bool_typed(&lower) {
                        self.edit(|s| s.loudnorm = value);
                        true
                    } else {
                        false
                    }
                }
                _ => false,
            },
            SettingsTab::More => match self.settings_row {
                0 => {
                    if let Some(mode) = crate::ffmpeg::plan::TrimMode::parse(&lower) {
                        self.edit(|s| s.trim_mode = mode);
                        true
                    } else {
                        false
                    }
                }
                1 => match lower.as_str() {
                    "concat" | "join" | "one" => {
                        if !self.settings.segment_concat {
                            self.toggle_segment_concat();
                        }
                        true
                    }
                    "separate" | "files" | "split" => {
                        if self.settings.segment_concat {
                            self.toggle_segment_concat();
                        }
                        true
                    }
                    _ => false,
                },
                2 => {
                    if let Some(rotation) = crate::ffmpeg::plan::Rotation::parse(&lower) {
                        self.edit(|s| s.rotation = rotation);
                        true
                    } else {
                        false
                    }
                }
                3 => {
                    if let Some(flip) = crate::ffmpeg::plan::Flip::parse(&lower) {
                        self.edit(|s| s.flip = flip);
                        true
                    } else {
                        false
                    }
                }
                4 => {
                    if let Some(mode) = crate::ffmpeg::plan::AspectMode::parse(&lower) {
                        self.edit(|s| s.aspect_mode = mode);
                        true
                    } else {
                        false
                    }
                }
                5 => {
                    if let Some(value) = parse_bool_typed(&lower) {
                        self.edit(|s| s.keep_subtitles = value);
                        true
                    } else {
                        false
                    }
                }
                6 => self.apply_profile_by_name(val),
                _ => false,
            },
        };
        if !applied {
            self.set_toast(format!("invalid value `{val}`"), true);
        }
    }

    /// builtins first, then user profiles from config. order is stable so h/l cycling
    /// (and the pane label) stay predictable across sessions.
    pub fn all_profiles(&self) -> Vec<crate::profile::ExportProfile> {
        let mut all = crate::profile::ExportProfile::builtins();
        all.extend(self.config.profiles.iter().cloned());
        all
    }

    fn apply_profile_by_name(&mut self, name: &str) -> bool {
        let profiles = self.all_profiles();
        let Some(profile) = profiles
            .iter()
            .find(|p| p.name.eq_ignore_ascii_case(name.trim()))
        else {
            return false;
        };
        let profile = profile.clone();
        self.apply_profile(&profile);
        true
    }

    pub(super) fn apply_profile(&mut self, profile: &crate::profile::ExportProfile) {
        // snapshot first so applying a profile is one undo step, like any other edit.
        self.undo_history.push(crate::app::state::EditSnapshot {
            settings: self.settings.clone(),
            audio_stream: self.audio_stream,
        });
        if self.undo_history.len() > MAX_UNDO {
            self.undo_history.remove(0);
        }
        self.redo_stack.clear();
        self.redo_history.clear();
        let before = self.settings.clone();
        let (src_w, src_h) = (self.meta.width, self.meta.height);
        profile.apply_to(&mut self.settings, src_w, src_h);
        self.active_profile = Some(profile.name.clone());
        self.floor_armed = false;
        self.recompute_plan(true);
        self.refresh_preview_for_transforms(before.rotation, before.flip);
        self.refresh_overlay_from_cache();
        self.dirty = true;
        self.set_toast(format!("profile {}", profile.name), false);
    }

    pub(super) fn cycle_profile(&mut self, dir: i32) {
        let profiles = self.all_profiles();
        if profiles.is_empty() {
            return;
        }
        // with nothing active, the first press should land on the first profile
        // (or the last one when cycling backwards), not skip to the second.
        let current = match self.active_profile.as_deref().and_then(|name| {
            profiles
                .iter()
                .position(|p| p.name.eq_ignore_ascii_case(name))
        }) {
            Some(position) => position as i32,
            None if dir > 0 => -1,
            None => 0,
        };
        let next = (current + dir).rem_euclid(profiles.len() as i32) as usize;
        let profile = profiles[next].clone();
        self.apply_profile(&profile);
    }

    fn persist_profiles(&mut self, what: &str) {
        match self.config.save_profiles() {
            Ok(()) => self.set_toast(format!("profile {what} saved"), false),
            Err(e) => self.set_toast(format!("could not save profiles: {e}"), true),
        }
    }

    pub(super) fn save_profile_as(&mut self, name: &str) {
        if crate::profile::collides_with_builtin(name) {
            self.set_toast("name reserved by a built-in profile", true);
            return;
        }
        let profile = crate::profile::ExportProfile::from_settings(name, &self.settings);
        if let Err(e) = profile.validate() {
            self.set_toast(e, true);
            return;
        }
        match self
            .config
            .profiles
            .iter_mut()
            .find(|p| p.name.eq_ignore_ascii_case(name.trim()))
        {
            Some(existing) => *existing = profile,
            None => self.config.profiles.push(profile),
        }
        self.active_profile = Some(name.trim().to_string());
        self.persist_profiles("saved");
    }

    pub(super) fn rename_active_profile(&mut self, name: &str) {
        let Some(active) = self.active_profile.clone() else {
            self.set_toast("no user profile active to rename", true);
            return;
        };
        let trimmed = name.trim();
        if trimmed.is_empty() {
            self.set_toast("profile name is empty", true);
            return;
        }
        if crate::profile::collides_with_builtin(trimmed) {
            self.set_toast("name reserved by a built-in profile", true);
            return;
        }
        match self
            .config
            .profiles
            .iter_mut()
            .find(|p| p.name.eq_ignore_ascii_case(&active))
        {
            Some(existing) => existing.name = trimmed.to_string(),
            None => {
                self.set_toast("built-in profiles cannot be renamed", true);
                return;
            }
        }
        self.active_profile = Some(trimmed.to_string());
        self.persist_profiles("renamed");
    }

    pub(super) fn duplicate_active_profile(&mut self) {
        let Some(active) = self.active_profile.clone() else {
            self.set_toast("apply a profile first (h/l on the profile row)", true);
            return;
        };
        let profiles = self.all_profiles();
        let Some(mut copy) = profiles
            .iter()
            .find(|p| p.name.eq_ignore_ascii_case(&active))
            .cloned()
        else {
            return;
        };
        let base = copy.name.clone();
        let mut candidate = format!("{base} copy");
        let mut suffix = 2u32;
        while self
            .config
            .profiles
            .iter()
            .any(|p| p.name.eq_ignore_ascii_case(&candidate))
        {
            candidate = format!("{base} copy {suffix}");
            suffix += 1;
        }
        copy.name = candidate.clone();
        self.config.profiles.push(copy);
        self.active_profile = Some(candidate);
        self.persist_profiles("duplicated");
    }

    pub(super) fn delete_active_profile(&mut self) {
        let Some(active) = self.active_profile.clone() else {
            self.set_toast("no user profile active to delete", true);
            return;
        };
        let before = self.config.profiles.len();
        self.config
            .profiles
            .retain(|p| !p.name.eq_ignore_ascii_case(&active));
        if self.config.profiles.len() == before {
            self.set_toast("built-in profiles cannot be deleted", true);
            return;
        }
        self.active_profile = None;
        self.persist_profiles("deleted");
    }

    pub(super) fn import_profiles(&mut self, path: &str) {
        let trimmed = path.trim();
        if trimmed.is_empty() {
            self.set_toast("no import path given", true);
            return;
        }
        match crate::profile::import_profiles_from_path(std::path::Path::new(trimmed)) {
            Ok(imported) => {
                let added = crate::profile::merge_imported(&mut self.config.profiles, imported);
                if added > 0 {
                    self.persist_profiles(&format!("imported ({added})"));
                } else {
                    self.set_toast("no profiles in that file", true);
                }
            }
            Err(e) => self.set_toast(e.to_string(), true),
        }
    }

    pub(super) fn export_profiles(&mut self, path: &str) {
        let trimmed = path.trim();
        if trimmed.is_empty() {
            self.set_toast("no export path given", true);
            return;
        }
        match crate::profile::export_profiles_to_path(
            std::path::Path::new(trimmed),
            &self.config.profiles,
        ) {
            Ok(()) => self.set_toast(format!("profiles exported to {trimmed}"), false),
            Err(e) => self.set_toast(e.to_string(), true),
        }
    }
}
