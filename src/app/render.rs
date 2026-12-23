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
        let segments_active = !self.settings.segments.is_empty();
        let finals = if segments_active {
            self.segment_final_outputs()
        } else {
            vec![self.resolve_output_path()]
        };
        if self.config.confirm_overwrite && finals.iter().any(|p| p.exists()) {
            self.prompt = Some(Prompt::Overwrite(finals));
            self.dirty = true;
            return;
        }
        if segments_active {
            self.spawn_segment_render(finals, false);
        } else if let Some(out_path) = finals.into_iter().next() {
            self.spawn_render(out_path, false);
        }
    }

    /// destination files for a segment export: one joined file in concat mode,
    /// otherwise one `*_partNN` file per segment beside the usual output directory.
    fn segment_final_outputs(&self) -> Vec<PathBuf> {
        if self.settings.segment_concat {
            return vec![self.resolve_output_path()];
        }
        let base_dir = if !self.config.output_dir.is_empty() {
            PathBuf::from(&self.config.output_dir)
        } else {
            self.input_path
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .map(Path::to_path_buf)
                .unwrap_or_else(|| PathBuf::from("."))
        };
        crate::ffmpeg::segments::segment_final_paths(
            &self.input_path,
            &base_dir,
            self.settings.container.as_str(),
            self.settings.segments.len(),
        )
    }

    pub(super) fn spawn_segment_render(&mut self, finals: Vec<PathBuf>, replace_existing: bool) {
        let ext = self.settings.container.as_str().to_string();
        let nonce = render_nonce();
        // one passlog root for the whole job; the builder namespaces each part under it.
        let passlog_dir =
            std::env::temp_dir().join(format!("lazyframe-2pass-{}-{nonce}", std::process::id()));
        if let Err(error) = std::fs::create_dir(&passlog_dir) {
            self.set_toast(
                format!("cannot create two-pass work directory: {error}"),
                true,
            );
            return;
        }
        let parent = finals[0]
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));
        let stem = finals[0]
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "out".into());

        let export = if self.settings.segment_concat {
            let parts_dir = parent.join(format!(
                ".{stem}.lazyframe-parts-{}-{nonce}",
                std::process::id()
            ));
            if let Err(error) = std::fs::create_dir_all(&parts_dir) {
                let _ = std::fs::remove_dir_all(&passlog_dir);
                self.set_toast(
                    format!("cannot create segment work directory: {error}"),
                    true,
                );
                return;
            }
            let parts: Vec<PathBuf> = (0..self.settings.segments.len())
                .map(|i| parts_dir.join(format!("part{i:02}.{ext}")))
                .collect();
            let list_path = parts_dir.join("concat.txt");
            if let Err(error) = std::fs::write(
                &list_path,
                crate::ffmpeg::segments::concat_list_contents(&parts),
            ) {
                let _ = std::fs::remove_dir_all(&parts_dir);
                let _ = std::fs::remove_dir_all(&passlog_dir);
                self.set_toast(format!("cannot write concat list: {error}"), true);
                return;
            }
            let final_temp = parent.join(format!(
                ".{stem}.lazyframe-{}-{nonce}.part.{ext}",
                std::process::id()
            ));
            crate::ffmpeg::segments::build_concat_export(
                &self.settings,
                &self.meta,
                &self.caps,
                self.audio_stream,
                &self.input_path,
                &parts_dir,
                &ext,
                &list_path,
                &final_temp,
                &finals[0],
                Some(&passlog_dir),
            )
        } else {
            let pairs: Vec<(PathBuf, PathBuf)> = finals
                .iter()
                .enumerate()
                .map(|(i, final_path)| {
                    let parent = final_path
                        .parent()
                        .filter(|p| !p.as_os_str().is_empty())
                        .map(Path::to_path_buf)
                        .unwrap_or_else(|| PathBuf::from("."));
                    let fst = final_path
                        .file_stem()
                        .map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_else(|| "part".into());
                    let temp = parent.join(format!(
                        ".{fst}.lazyframe-{}-{nonce}.part{i}.{ext}",
                        std::process::id()
                    ));
                    (temp, final_path.clone())
                })
                .collect();
            crate::ffmpeg::segments::build_separate_export(
                &self.settings,
                &self.meta,
                &self.caps,
                self.audio_stream,
                &self.input_path,
                &pairs,
                Some(&passlog_dir),
            )
        };

        let export = match export {
            Ok(export) => export,
            Err(error) => {
                let _ = std::fs::remove_dir_all(&passlog_dir);
                self.set_toast(error.to_string(), true);
                return;
            }
        };
        let passes = export.commands.len() as u8;
        self.render_outcome = None;
        self.render_progress = Some(RenderProgress {
            fraction: 0.0,
            speed: None,
            fps: None,
            size_bytes: None,
            eta_secs: None,
            pass: 1,
            passes,
        });
        self.render_job = Some(RenderJob::spawn_outputs(
            export.commands,
            export.installs,
            export.intermediates,
            Some(passlog_dir),
            export.total_duration_sec,
            replace_existing,
        ));
        self.dirty = true;
    }

    pub(super) fn spawn_render(&mut self, final_output: PathBuf, replace_existing: bool) {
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
        // a per-render name prevents two app instances (or a stale crashed render) from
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
        self.render_job = Some(RenderJob::spawn_outputs(
            cmds,
            vec![(temp_output, final_output)],
            Vec::new(),
            passlog_dir,
            self.settings.duration_sec(),
            replace_existing,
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
