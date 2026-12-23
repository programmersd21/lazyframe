use super::*;
use crate::ffmpeg::args::build_commands_with_audio_stream;
use crate::ffmpeg::plan::{RateControl, VideoPlan};
use crate::ffmpeg::runner::{RenderEvent, RenderJob};

fn render_nonce() -> u128 {
    use std::time::SystemTime;
    SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0)
}

impl App {
    pub(super) fn request_render(&mut self) {
        if self.render_job.is_some() {
            self.set_toast("render already running", false);
            return;
        }
        if let Err(PlanError::TargetTooSmall { min_mb }) = self.plan {
            if !self.floor_armed {
                self.floor_armed = true;
                self.set_toast(
                    format!("target too small (min ~{min_mb:.1} mb), enter again for floor"),
                    true,
                );
                return;
            }
            self.settings.allow_floor_bitrate = true;
            self.recompute_plan(false);
        }
        let out_path = self.resolve_output_path();
        if self.config.confirm_overwrite && out_path.exists() {
            self.prompt = Some(Prompt::Overwrite(out_path));
            self.dirty = true;
            return;
        }
        self.spawn_render(out_path);
    }

    pub(super) fn spawn_render(&mut self, final_output: PathBuf) {
        let Ok(plan) = self.plan.clone() else {
            return;
        };
        let parent = final_output
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));
        let stem = final_output
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "out".into());
        let ext = final_output
            .extension()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.settings.container.as_str().into());
        // A per-render name prevents two app instances (or a stale crashed render) from
        // writing the same temporary file. Keep it beside the destination for finalization.
        let temp_output = parent.join(format!(
            ".{stem}.lazyframe-{}-{}.part.{ext}",
            std::process::id(),
            render_nonce()
        ));

        let is_two_pass = matches!(
            plan.video,
            VideoPlan::Encode {
                rate: RateControl::TwoPass(_),
                ..
            }
        );
        let passlog_dir = if is_two_pass {
            let dir = std::env::temp_dir().join(format!(
                "lazyframe-2pass-{}-{}",
                std::process::id(),
                render_nonce()
            ));
            if let Err(error) = std::fs::create_dir(&dir) {
                self.set_toast(
                    format!("cannot create two-pass work directory: {error}"),
                    true,
                );
                return;
            }
            Some(dir)
        } else {
            None
        };
        let passlog_prefix = passlog_dir.as_ref().map(|d| d.join("lf2pass"));

        let spec = RenderSpec {
            input: &self.input_path,
            output: &temp_output,
            start_sec: self.settings.start.0,
            duration_sec: self.settings.duration_sec(),
            source_pix_fmt: self.meta.pix_fmt.as_deref(),
            passlog_prefix,
            caps: &self.caps,
        };
        let cmds = build_commands_with_audio_stream(&plan, &spec, self.audio_stream);
        self.render_outcome = None;
        self.render_progress = Some(RenderProgress {
            fraction: 0.0,
            speed: None,
            fps: None,
            size_bytes: None,
            eta_secs: None,
            pass: 1,
            passes: cmds.len() as u8,
        });
        self.render_job = Some(RenderJob::spawn(
            cmds,
            temp_output,
            final_output,
            passlog_dir,
            self.settings.duration_sec(),
        ));
        self.dirty = true;
    }

    pub(super) fn tick_render(&mut self, now: Instant) {
        if let Some(RenderOutcome::Done { until, .. }) = &self.render_outcome
            && now >= *until
        {
            self.render_outcome = None;
            self.dirty = true;
        }

        let mut finished_job = false;
        let mut cancelled_toast = false;
        if let Some(job) = &self.render_job {
            while let Ok(event) = job.rx.try_recv() {
                match event {
                    RenderEvent::Progress {
                        fraction,
                        speed,
                        fps,
                        size_bytes,
                        eta_secs,
                        pass,
                        passes,
                    } => {
                        self.render_progress = Some(RenderProgress {
                            fraction,
                            speed,
                            fps,
                            size_bytes,
                            eta_secs,
                            pass,
                            passes,
                        });
                    }
                    RenderEvent::Finished { output, size_bytes } => {
                        let filename = output
                            .file_name()
                            .map(|name| name.to_string_lossy().into_owned())
                            .unwrap_or_else(|| output.to_string_lossy().into_owned());
                        self.render_outcome = Some(RenderOutcome::Done {
                            filename,
                            size_bytes,
                            until: Instant::now() + Duration::from_secs(6),
                        });
                        self.render_progress = None;
                        finished_job = true;
                    }
                    RenderEvent::FinishedMany {
                        outputs,
                        total_size_bytes,
                    } => {
                        let label = outputs
                            .first()
                            .and_then(|p| p.parent())
                            .map(|dir| {
                                dir.file_name()
                                    .map(|n| n.to_string_lossy().into_owned())
                                    .unwrap_or_else(|| dir.to_string_lossy().into_owned())
                            })
                            .unwrap_or_else(|| "segments".into());
                        self.render_outcome = Some(RenderOutcome::Done {
                            filename: format!("{} segment files in {label}", outputs.len()),
                            size_bytes: total_size_bytes,
                            until: Instant::now() + Duration::from_secs(6),
                        });
                        self.render_progress = None;
                        finished_job = true;
                    }
                    RenderEvent::Cancelled => {
                        self.render_progress = None;
                        cancelled_toast = true;
                        finished_job = true;
                    }
                    RenderEvent::Failed {
                        reason,
                        stderr_tail,
                    } => {
                        self.render_outcome = Some(RenderOutcome::Failed {
                            reason,
                            stderr_tail,
                        });
                        self.render_progress = None;
                        finished_job = true;
                    }
                }
                self.dirty = true;
            }
        }
        if cancelled_toast {
            self.set_toast("render cancelled", false);
        }
        if finished_job {
            self.render_job = None;
        }
    }
}
