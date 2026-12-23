use super::*;

fn audio_playback_command(path: &Path, time_sec: f64) -> std::process::Command {
    let seek = crate::timecode::format_ffmpeg(time_sec);
    let mut command = std::process::Command::new("ffplay");
    command
        .args([
            "-nodisp",
            "-vn",
            "-autoexit",
            "-loglevel",
            "error",
            "-ss",
            &seek,
        ])
        .arg(path)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    command
}

impl App {
    pub(super) fn tick_playback(&mut self, now: Instant) {
        let audio_status = self
            .audio_child
            .as_mut()
            .and_then(|child| child.try_wait().ok().flatten());
        if let Some(status) = audio_status {
            self.audio_child = None;
            if !status.success() {
                self.set_toast("audio playback failed; check ffplay and audio output", true);
            }
        }

        if self.playing {
            let last = self.last_play_tick.unwrap_or(now);
            let dt = now.duration_since(last).as_secs_f64();
            self.last_play_tick = Some(now);
            if dt > 0.0 {
                let next = self.playhead + dt;
                if next >= self.settings.end.0 {
                    self.playhead = self.settings.start.0;
                    self.last_playback_reseek = Some(now);
                    self.pending_playback_reseek_at = None;
                    self.restart_playback_at_playhead();
                } else {
                    self.playhead = next.clamp(0.0, self.meta.duration_sec);
                }
            }
        }

        if self.playing
            && let Some(at) = self.pending_playback_reseek_at
            && now >= at
        {
            self.pending_playback_reseek_at = None;
            self.last_playback_reseek = Some(now);
            self.restart_playback_at_playhead();
        }

        let latest_frame = self.playback_stream.as_ref().and_then(|stream| {
            let mut latest = None;
            while let Ok(frame) = stream.rx.try_recv() {
                latest = Some(frame);
            }
            latest
        });
        if let Some(raw) = latest_frame
            && let Some(picker) = self.picker.as_ref()
        {
            let (disp_w, disp_h) =
                crate::ffmpeg::plan::transformed_dimensions(&self.meta, self.settings.rotation);
            let img = if let Some(crop) = self.settings.crop {
                apply_crop_overlay(
                    &raw,
                    crop,
                    disp_w,
                    disp_h,
                    self.palette().preview_accent_rgb,
                )
            } else {
                raw
            };
            self.image_state = Some(picker.new_resize_protocol(img));
            self.dirty = true;
        }
    }

    pub fn start_playback(&mut self) {
        let now = Instant::now();
        self.playing = true;
        self.last_play_tick = Some(now);
        self.pending_preview_at = None;
        self.last_playback_reseek = Some(now);
        self.pending_playback_reseek_at = None;
        self.restart_playback_at_playhead();
        self.dirty = true;
    }

    pub fn stop_playback(&mut self) {
        self.playing = false;
        self.last_play_tick = None;
        self.playback_stream = None;
        self.pending_playback_reseek_at = None;
        self.last_playback_reseek = None;
        self.pending_preview_at = None;
        self.stop_audio();
        self.request_preview_now();
        self.dirty = true;
    }

    fn can_play_video(&self) -> bool {
        !self.meta.is_audio_only() && self.picker.is_some()
    }

    fn restart_playback_at_playhead(&mut self) {
        self.restart_audio_at(self.playhead);
        if self.can_play_video() {
            let (disp_w, disp_h) =
                crate::ffmpeg::plan::transformed_dimensions(&self.meta, self.settings.rotation);
            self.playback_stream = Some(crate::media::preview::PlaybackStream::spawn(
                self.input_path.clone(),
                self.playhead,
                disp_w,
                disp_h,
                self.last_preview_px_w,
                self.settings.rotation,
                self.settings.flip,
            ));
        } else {
            self.playback_stream = None;
        }
    }

    pub(super) fn request_playback_reseek(&mut self, now: Instant) {
        const MIN_RESEEK: Duration = Duration::from_millis(120);
        let earliest = self.last_playback_reseek.map(|last| last + MIN_RESEEK);
        if let Some(at) = earliest
            && now < at
        {
            self.pending_playback_reseek_at = Some(at);
            return;
        }
        self.last_playback_reseek = Some(now);
        self.pending_playback_reseek_at = None;
        self.restart_playback_at_playhead();
    }

    fn restart_audio_at(&mut self, time_sec: f64) {
        self.stop_audio();
        if !self.meta.has_audio() || self.settings.mute {
            return;
        }
        let child = audio_playback_command(&self.input_path, time_sec).spawn();
        match child {
            Ok(c) => self.audio_child = Some(c),
            Err(error) => self.set_toast(format!("could not start ffplay: {error}"), true),
        }
    }

    fn stop_audio(&mut self) {
        if let Some(mut c) = self.audio_child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

impl Drop for App {
    fn drop(&mut self) {
        self.stop_audio();
    }
}

#[cfg(test)]
mod playback_tests {
    use super::audio_playback_command;
    use std::path::Path;

    #[test]
    fn audio_playback_uses_supported_audio_only_ffplay_options() {
        let command = audio_playback_command(Path::new("clip.mp4"), 1.25);
        let args: Vec<_> = command
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();

        assert_eq!(
            args,
            [
                "-nodisp",
                "-vn",
                "-autoexit",
                "-loglevel",
                "error",
                "-ss",
                "1.250",
                "clip.mp4",
            ]
        );
    }
}
