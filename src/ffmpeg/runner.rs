// background ffmpeg runner with stdout progress parsing, stderr draining, and safe cleanup.
// i drain stderr on its own thread because an unread pipe fills at ~64k and ffmpeg then
// blocks forever, which looks exactly like a hung encode.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::thread::JoinHandle;
use std::time::Instant;

use crate::ffmpeg::args::FfmpegCommand;

/// maximum stderr lines retained in the ring buffer for error reporting.
pub const STDERR_TAIL_LINES: usize = 40;

/// events emitted by the background render thread to the ui loop.
#[derive(Debug, Clone)]
pub enum RenderEvent {
    Progress {
        fraction: f64,
        speed: Option<String>,
        fps: Option<String>,
        size_bytes: Option<u64>,
        eta_secs: Option<u64>,
        pass: u8,
        passes: u8,
    },
    Finished {
        output: PathBuf,
        size_bytes: u64,
    },
    /// several segment files installed by one job (separate-exports mode).
    FinishedMany {
        outputs: Vec<PathBuf>,
        total_size_bytes: u64,
    },
    Cancelled,
    Failed {
        reason: String,
        stderr_tail: Vec<String>,
    },
}

/// parsed snapshot from one ffmpeg `-progress pipe:1` block.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProgressSnapshot {
    pub out_time_us: Option<u64>,
    pub speed: Option<String>,
    pub fps: Option<String>,
    pub total_size: Option<u64>,
    pub ended: bool,
}

/// incremental parser for ffmpeg `-progress pipe:1` `key=value` lines.
#[derive(Debug, Default)]
pub struct ProgressParser {
    cur: ProgressSnapshot,
}

impl ProgressParser {
    /// feeds one line and returns a completed snapshot when `progress=continue|end` arrives.
    pub fn feed_line(&mut self, line: &str) -> Option<ProgressSnapshot> {
        let (key, val) = line.trim().split_once('=')?;
        let val = val.trim();
        match key.trim() {
            "out_time_us" => {
                if let Ok(v) = val.parse::<u64>() {
                    self.cur.out_time_us = Some(v);
                }
            }
            "out_time_ms" => {
                // ffmpeg's out_time_ms key is actually microseconds; only use it if out_time_us is absent.
                if self.cur.out_time_us.is_none()
                    && let Ok(v) = val.parse::<u64>()
                {
                    self.cur.out_time_us = Some(v);
                }
            }
            "speed" => {
                if val != "N/A" && !val.is_empty() {
                    self.cur.speed = Some(val.to_string());
                } else {
                    self.cur.speed = None;
                }
            }
            "fps" => {
                if val != "N/A" && !val.is_empty() {
                    self.cur.fps = Some(val.to_string());
                } else {
                    self.cur.fps = None;
                }
            }
            "total_size" => {
                if val != "N/A"
                    && let Ok(v) = val.parse::<u64>()
                {
                    self.cur.total_size = Some(v);
                } else {
                    self.cur.total_size = None;
                }
            }
            "progress" => {
                let mut snap = std::mem::take(&mut self.cur);
                snap.ended = val == "end";
                return Some(snap);
            }
            _ => {}
        }
        None
    }
}

/// computes total weighted fraction in 0.0..=1.0 across single- or two-pass commands.
pub fn compute_fraction(
    done_weight: f64,
    current_weight: f64,
    out_time_us: Option<u64>,
    duration_sec: f64,
) -> f64 {
    let pass_frac = match out_time_us {
        Some(us) if duration_sec > 0.0 => (us as f64 / 1_000_000.0 / duration_sec).clamp(0.0, 1.0),
        _ => 0.0,
    };
    (done_weight + current_weight * pass_frac).clamp(0.0, 1.0)
}

/// handle to a running render job. dropping it cancels the child and cleans up temp files.
pub struct RenderJob {
    pub rx: mpsc::Receiver<RenderEvent>,
    cancel: Arc<AtomicBool>,
    temp_outputs: Vec<PathBuf>,
    intermediates: Vec<PathBuf>,
    passlog_dir: Option<PathBuf>,
    finished: Arc<AtomicBool>,
    child_slot: Arc<Mutex<Option<Child>>>,
    worker: Option<JoinHandle<()>>,
}

impl RenderJob {
    /// spawns a background thread that runs `commands` sequentially and renames `temp_output` to `final_output`.
    pub fn spawn(
        commands: Vec<FfmpegCommand>,
        temp_output: PathBuf,
        final_output: PathBuf,
        passlog_dir: Option<PathBuf>,
        duration_sec: f64,
    ) -> Self {
        Self::spawn_outputs(
            commands,
            vec![(temp_output, final_output)],
            Vec::new(),
            passlog_dir,
            duration_sec,
            false,
        )
    }

    /// multi-install variant for segment exports. every (temp, final) pair is hard-linked
    /// into place only after all commands succeed; intermediates (segment parts, concat
    /// list, their directory) are removed whether the job ends well or not.
    ///
    /// `replace_existing` is only true after the user confirmed an overwrite prompt. even
    /// then the old file is removed at the last moment, after the new render is complete
    /// and verified, so a failed render never destroys the previous output.
    pub fn spawn_outputs(
        commands: Vec<FfmpegCommand>,
        installs: Vec<(PathBuf, PathBuf)>,
        intermediates: Vec<PathBuf>,
        passlog_dir: Option<PathBuf>,
        duration_sec: f64,
        replace_existing: bool,
    ) -> Self {
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let finished = Arc::new(AtomicBool::new(false));
        let child_slot: Arc<Mutex<Option<Child>>> = Arc::new(Mutex::new(None));

        let cancel_bg = Arc::clone(&cancel);
        let finished_bg = Arc::clone(&finished);
        let child_bg = Arc::clone(&child_slot);
        let temps_bg: Vec<PathBuf> = installs.iter().map(|(t, _)| t.clone()).collect();
        let installs_bg = installs.clone();
        let intermediates_bg = intermediates.clone();
        let passlog_bg = passlog_dir.clone();

        // dedicated render thread so the ui stays responsive at 60fps during multi-minute encodes.
        let worker = thread::spawn(move || {
            let started = Instant::now();
            let passes = commands.len() as u8;
            let mut done_weight = 0.0;

            for (idx, cmd) in commands.iter().enumerate() {
                if cancel_bg.load(Ordering::SeqCst) {
                    cleanup_all(&temps_bg, &intermediates_bg, passlog_bg.as_deref());
                    let _ = tx.send(RenderEvent::Cancelled);
                    finished_bg.store(true, Ordering::SeqCst);
                    return;
                }

                let pass_num = (idx + 1) as u8;
                let program = cmd.argv.first().map(String::as_str).unwrap_or("ffmpeg");
                let args = if cmd.argv.len() > 1 {
                    &cmd.argv[1..]
                } else {
                    &[]
                };

                let mut child = match Command::new(program)
                    .args(["-nostdin"])
                    .args(args)
                    .stdin(Stdio::null())
                    .stdout(Stdio::piped())
                    .stderr(Stdio::piped())
                    .spawn()
                {
                    Ok(c) => c,
                    Err(e) => {
                        cleanup_all(&temps_bg, &intermediates_bg, passlog_bg.as_deref());
                        let _ = tx.send(RenderEvent::Failed {
                            reason: format!("failed to spawn ffmpeg: {e}"),
                            stderr_tail: vec![e.to_string()],
                        });
                        finished_bg.store(true, Ordering::SeqCst);
                        return;
                    }
                };

                let stdout = child.stdout.take();
                let stderr = child.stderr.take();
                let tail: Arc<Mutex<VecDeque<String>>> =
                    Arc::new(Mutex::new(VecDeque::with_capacity(STDERR_TAIL_LINES)));

                let tail_drainer = Arc::clone(&tail);
                // stderr drainer prevents ffmpeg from deadlocking on a full pipe buffer.
                let stderr_handle = stderr.map(|err_pipe| {
                    thread::spawn(move || {
                        let reader = BufReader::new(err_pipe);
                        for line in reader.lines().map_while(Result::ok) {
                            if let Ok(mut buf) = tail_drainer.lock() {
                                if buf.len() == STDERR_TAIL_LINES {
                                    buf.pop_front();
                                }
                                buf.push_back(line);
                            }
                        }
                    })
                });

                // a worker must always have a way to consume stdout. If taking the
                // pipe fails, terminate/reap the child instead of leaving it blocked.
                let Some(out_pipe) = stdout else {
                    let _ = child.kill();
                    let _ = child.wait();
                    if let Some(handle) = stderr_handle {
                        let _ = handle.join();
                    }
                    cleanup_all(&temps_bg, &intermediates_bg, passlog_bg.as_deref());
                    let _ = tx.send(RenderEvent::Failed {
                        reason: "ffmpeg progress output is unavailable".into(),
                        stderr_tail: Vec::new(),
                    });
                    finished_bg.store(true, Ordering::SeqCst);
                    return;
                };

                if let Ok(mut slot) = child_bg.lock() {
                    *slot = Some(child);
                } else {
                    let _ = child.kill();
                    let _ = child.wait();
                    cleanup_all(&temps_bg, &intermediates_bg, passlog_bg.as_deref());
                    let _ = tx.send(RenderEvent::Failed {
                        reason: "render process state is unavailable".into(),
                        stderr_tail: Vec::new(),
                    });
                    finished_bg.store(true, Ordering::SeqCst);
                    return;
                }
                if cancel_bg.load(Ordering::SeqCst)
                    && let Ok(mut slot) = child_bg.lock()
                    && let Some(child) = slot.as_mut()
                {
                    let _ = child.kill();
                }

                let mut progress_read_error = None;
                {
                    let reader = BufReader::new(out_pipe);
                    let mut parser = ProgressParser::default();
                    for line in reader.lines() {
                        if cancel_bg.load(Ordering::SeqCst) {
                            break;
                        }
                        let line = match line {
                            Ok(line) => line,
                            Err(error) => {
                                progress_read_error = Some(error.to_string());
                                break;
                            }
                        };
                        if let Some(snap) = parser.feed_line(&line) {
                            // per-command durations keep segment jobs honest: each part's
                            // out_time restarts at zero, so a job-wide total would lie.
                            let cmd_duration = if cmd.expected_duration_sec > 0.0 {
                                cmd.expected_duration_sec
                            } else {
                                duration_sec
                            };
                            let fraction = compute_fraction(
                                done_weight,
                                cmd.weight,
                                snap.out_time_us,
                                cmd_duration,
                            );
                            // only show eta after 3% so early cold-start noise does not claim 400 hours.
                            let eta_secs = if fraction > 0.03 {
                                let elapsed = started.elapsed().as_secs_f64();
                                let rem = elapsed * (1.0 - fraction) / fraction;
                                Some(rem.round() as u64)
                            } else {
                                None
                            };
                            let _ = tx.send(RenderEvent::Progress {
                                fraction,
                                speed: snap.speed,
                                fps: snap.fps,
                                size_bytes: snap.total_size,
                                eta_secs,
                                pass: pass_num,
                                passes,
                            });
                        }
                    }
                }

                let mut taken_child = child_bg.lock().ok().and_then(|mut s| s.take());
                if cancel_bg.load(Ordering::SeqCst) || progress_read_error.is_some() {
                    if let Some(ref mut c) = taken_child {
                        let _ = c.kill();
                        let _ = c.wait();
                    }
                    if let Some(h) = stderr_handle {
                        let _ = h.join();
                    }
                    cleanup_all(&temps_bg, &intermediates_bg, passlog_bg.as_deref());
                    if let Some(reason) = progress_read_error {
                        let stderr_tail: Vec<String> = tail
                            .lock()
                            .map(|b| b.iter().cloned().collect())
                            .unwrap_or_default();
                        let _ = tx.send(RenderEvent::Failed {
                            reason: format!("failed to read ffmpeg progress: {reason}"),
                            stderr_tail,
                        });
                    } else {
                        let _ = tx.send(RenderEvent::Cancelled);
                    }
                    finished_bg.store(true, Ordering::SeqCst);
                    return;
                }

                let status = taken_child.as_mut().and_then(|c| c.wait().ok());
                if let Some(h) = stderr_handle {
                    let _ = h.join();
                }

                if !matches!(status, Some(s) if s.success()) {
                    let stderr_tail: Vec<String> = tail
                        .lock()
                        .map(|b| b.iter().cloned().collect())
                        .unwrap_or_default();
                    let reason = stderr_tail
                        .iter()
                        .rev()
                        .find(|l| !l.trim().is_empty())
                        .cloned()
                        .unwrap_or_else(|| "ffmpeg exited with non-zero status".into());
                    cleanup_all(&temps_bg, &intermediates_bg, passlog_bg.as_deref());
                    let _ = tx.send(RenderEvent::Failed {
                        reason,
                        stderr_tail,
                    });
                    finished_bg.store(true, Ordering::SeqCst);
                    return;
                }

                done_weight += cmd.weight;
            }

            // ffmpeg can exit 0 while producing an empty container (a trim past the
            // last frame, a filter graph that emitted nothing). verify the media
            // before installing, so a black or streamless file never reaches the user.
            for temp in &temps_bg {
                if let Err(reason) = verify_media_output(temp) {
                    cleanup_all(&temps_bg, &intermediates_bg, passlog_bg.as_deref());
                    let _ = tx.send(RenderEvent::Failed {
                        reason,
                        stderr_tail: Vec::new(),
                    });
                    finished_bg.store(true, Ordering::SeqCst);
                    return;
                }
            }

            // install outputs transactionally. every destination is either fully
            // replaced or left exactly as it was:
            // 1. an existing destination is pinned under a sibling backup name by
            //    hard-linking it there. hard_link is atomic and fails on an existing
            //    name, so the reservation has no check-then-act race,
            // 2. the new file is installed over the destination,
            // 3. on any failure, installed files are removed and backups restored.
            // the old output therefore survives a failed install, and a partial
            // multi-output install rolls back instead of leaving a mixed set.
            let mut installed: Vec<InstalledOutput> = Vec::new();
            let mut install_error: Option<(String, Vec<String>)> = None;

            for (temp, final_output) in &installs_bg {
                if final_output.is_dir() {
                    install_error = Some((
                        format!("output path is a directory: {}", final_output.display()),
                        Vec::new(),
                    ));
                    break;
                }
                let mut backup = None;
                if final_output.exists() {
                    if !replace_existing {
                        install_error = Some((
                            format!("output already exists: {}", final_output.display()),
                            Vec::new(),
                        ));
                        break;
                    }
                    match reserve_backup(final_output) {
                        Ok(path) => backup = Some(path),
                        Err(e) => {
                            install_error = Some((
                                format!(
                                    "failed to pin existing output: {}",
                                    describe_link_error(&e)
                                ),
                                vec![e.to_string()],
                            ));
                            break;
                        }
                    }
                }
                if let Err(failure) = install_output(temp, final_output, backup.is_some()) {
                    // never decide by `exists()` what happened to the destination: a
                    // foreign file may have appeared there. InstallFailure says exactly
                    // whether our original is still in place or only in the backup.
                    let (e, detail) = match failure {
                        InstallFailure::Untouched(e) => {
                            if let Some(backup) = &backup {
                                // destination untouched: the pin is a redundant second name.
                                let _ = std::fs::remove_file(backup);
                            }
                            (e, Vec::new())
                        }
                        InstallFailure::DestinationRemoved(e) => {
                            let mut detail = Vec::new();
                            if let Some(backup) = &backup {
                                // hard_link for the restore: it refuses an existing path, so
                                // a file another process just created is never clobbered.
                                match std::fs::hard_link(backup, final_output) {
                                    Ok(()) => {
                                        let _ = std::fs::remove_file(backup);
                                    }
                                    Err(restore) => detail.push(format!(
                                        "could not restore previous output {} (kept at {}): {restore}",
                                        final_output.display(),
                                        backup.display()
                                    )),
                                }
                            }
                            (e, detail)
                        }
                    };
                    let reason = format!(
                        "failed to move output into place: {}",
                        describe_link_error(&e)
                    );
                    let reason = if detail.is_empty() {
                        reason
                    } else {
                        format!("{reason}; {}", detail.join("; "))
                    };
                    install_error = Some((reason, detail));
                    break;
                }
                installed.push(InstalledOutput {
                    final_output: final_output.clone(),
                    backup,
                });
            }

            if let Some((reason, mut stderr_tail)) = install_error {
                let rollback_errors = rollback_installs(&installed);
                // a failed rollback is not a footnote: the user's previous file may
                // still exist under a backup name, so say where and keep it there.
                let reason = if rollback_errors.is_empty() {
                    reason
                } else {
                    format!(
                        "{reason}; rollback incomplete: {}",
                        rollback_errors.join("; ")
                    )
                };
                stderr_tail.extend(rollback_errors);
                cleanup_all(&temps_bg, &intermediates_bg, passlog_bg.as_deref());
                let _ = tx.send(RenderEvent::Failed {
                    reason,
                    stderr_tail,
                });
                finished_bg.store(true, Ordering::SeqCst);
                return;
            }

            // installation succeeded; from here cleanup problems must not turn the
            // result into a failure the ui would show next to an installed file.
            for item in &installed {
                if let Some(backup) = &item.backup {
                    let _ = std::fs::remove_file(backup);
                }
            }
            for temp in &temps_bg {
                let _ = std::fs::remove_file(temp);
            }

            cleanup_intermediates(&intermediates_bg, passlog_bg.as_deref());
            let mut total_size_bytes = 0u64;
            let mut outputs = Vec::with_capacity(installs_bg.len());
            for (_, final_output) in &installs_bg {
                total_size_bytes += std::fs::metadata(final_output)
                    .map(|m| m.len())
                    .unwrap_or(0);
                outputs.push(final_output.clone());
            }
            if outputs.len() == 1 {
                let _ = tx.send(RenderEvent::Finished {
                    output: outputs[0].clone(),
                    size_bytes: total_size_bytes,
                });
            } else {
                let _ = tx.send(RenderEvent::FinishedMany {
                    outputs,
                    total_size_bytes,
                });
            }
            finished_bg.store(true, Ordering::SeqCst);
        });

        Self {
            rx,
            cancel,
            temp_outputs: installs.iter().map(|(t, _)| t.clone()).collect(),
            intermediates,
            passlog_dir,
            finished,
            child_slot,
            worker: Some(worker),
        }
    }

    /// requests cancellation and kills the active child process if one is running.
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::SeqCst);
        if let Ok(mut slot) = self.child_slot.lock()
            && let Some(child) = slot.as_mut()
        {
            let _ = child.kill();
        }
    }
}

impl Drop for RenderJob {
    fn drop(&mut self) {
        if !self.finished.load(Ordering::SeqCst) {
            self.cancel();
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
        // the worker owns reaping. after it exits, no process can still write
        // these paths, so drop can safely perform a final idempotent cleanup.
        if !self.finished.load(Ordering::SeqCst) {
            cleanup_all(
                &self.temp_outputs,
                &self.intermediates,
                self.passlog_dir.as_deref(),
            );
        }
    }
}

/// sanity-checks a rendered file with ffprobe: at least one stream, and a positive
/// duration when the container reports one at all (gif and some raw formats do not).
fn verify_media_output(path: &Path) -> Result<(), String> {
    let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    if size == 0 {
        return Err("render produced an empty file".to_string());
    }
    let out = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "format=duration:stream=codec_type",
            "-of",
            "json",
        ])
        .arg(path)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("could not verify output with ffprobe: {e}"))?;
    if !out.status.success() {
        return Err("render produced an unreadable media file".to_string());
    }
    let parsed: serde_json::Value = serde_json::from_slice(&out.stdout)
        .map_err(|e| format!("could not parse ffprobe verification: {e}"))?;
    let stream_count = parsed
        .get("streams")
        .and_then(|s| s.as_array())
        .map(|a| a.len())
        .unwrap_or(0);
    if stream_count == 0 {
        return Err("render produced a file with no streams".to_string());
    }
    if let Some(duration) = parsed
        .get("format")
        .and_then(|f| f.get("duration"))
        .and_then(|d| d.as_str())
        .and_then(|d| d.parse::<f64>().ok())
    {
        if duration <= 0.0 {
            return Err("render produced a zero-length media file".to_string());
        }
        // the app itself never plans anything shorter than 100ms, so a positive
        // but sub-frame duration means the trim missed every frame (single frame
        // output). that file opens as black in players, so refuse it.
        if duration < 0.05 {
            return Err(format!(
                "render produced only {duration:.3}s of media (trim missed the frames?)"
            ));
        }
    }
    Ok(())
}

/// one destination that has been installed, with the backup name pinning the
/// file it replaced (if any) until the whole job is known to have succeeded.
struct InstalledOutput {
    final_output: PathBuf,
    backup: Option<PathBuf>,
}

/// pins an existing destination under a hidden sibling name by hard-linking it
/// there. hard_link is atomic and refuses an existing name, so two processes (or
/// a crashed earlier run's leftover) can never end up sharing a backup path: the
/// loop simply moves to the next nonce on a collision. the destination itself is
/// untouched, so there is no window where the old output does not exist.
fn reserve_backup(final_output: &Path) -> std::io::Result<PathBuf> {
    static BACKUP_NONCE: AtomicU64 = AtomicU64::new(0);
    let name = final_output
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "output".into());
    let parent = match final_output.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
        _ => PathBuf::from("."),
    };
    for _ in 0..128 {
        let nonce = BACKUP_NONCE.fetch_add(1, Ordering::Relaxed);
        let candidate = parent.join(format!(
            ".{name}.lazyframe-backup-{}-{nonce}",
            std::process::id()
        ));
        match std::fs::hard_link(final_output, &candidate) {
            Ok(()) => return Ok(candidate),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "could not find a free backup name",
    ))
}

/// installs `temp` at `final_output`. without a replacement this is a hard link,
/// which is atomic and refuses to clobber. with one, unix rename replaces the
/// destination atomically; windows rename refuses an existing target, so it falls
/// back to remove-then-link there (the old file is pinned in a backup by then).
enum InstallFailure {
    /// the destination still holds its original content, so any backup is redundant.
    Untouched(std::io::Error),
    /// the windows fallback removed the destination before failing. the original
    /// only exists in the backup now, and whatever sits at the path (if anything)
    /// is not ours to touch.
    DestinationRemoved(std::io::Error),
}

fn install_output(temp: &Path, final_output: &Path, replacing: bool) -> Result<(), InstallFailure> {
    use InstallFailure::{DestinationRemoved, Untouched};
    if !replacing {
        // hard_link is atomic and never modifies an existing destination.
        return std::fs::hard_link(temp, final_output).map_err(Untouched);
    }
    match std::fs::rename(temp, final_output) {
        Ok(()) => Ok(()),
        Err(e)
            if cfg!(windows)
                && matches!(
                    e.kind(),
                    std::io::ErrorKind::AlreadyExists | std::io::ErrorKind::PermissionDenied
                ) =>
        {
            if let Err(remove_error) = std::fs::remove_file(final_output) {
                return Err(Untouched(remove_error));
            }
            std::fs::hard_link(temp, final_output).map_err(DestinationRemoved)
        }
        Err(e) => Err(Untouched(e)),
    }
}

/// undoes a failed install, newest first. returns one message per operation that
/// could not be undone; an unrestorable backup is left on disk on purpose so the
/// user's previous output is never deleted just because restoring it failed.
fn rollback_installs(installed: &[InstalledOutput]) -> Vec<String> {
    let mut errors = Vec::new();
    for item in installed.iter().rev() {
        if let Err(e) = std::fs::remove_file(&item.final_output) {
            errors.push(format!(
                "could not remove partially installed {}: {e}",
                item.final_output.display()
            ));
            // our file is still there; restoring now would fight it. the backup stays.
            continue;
        }
        let Some(backup) = &item.backup else {
            continue;
        };
        // restore with hard_link, not rename: if another process grabbed the path
        // in the meantime, rename would silently replace its file, while link
        // refuses and leaves the backup intact for a proper error message.
        match std::fs::hard_link(backup, &item.final_output) {
            Ok(()) => {
                let _ = std::fs::remove_file(backup);
            }
            Err(e) => errors.push(format!(
                "could not restore previous output {} (kept at {}): {e}",
                item.final_output.display(),
                backup.display()
            )),
        }
    }
    errors
}

fn cleanup_all(temps: &[PathBuf], intermediates: &[PathBuf], passlog_dir: Option<&Path>) {
    for temp in temps {
        if temp.exists() {
            let _ = std::fs::remove_file(temp);
        }
    }
    cleanup_intermediates(intermediates, passlog_dir);
}

/// intermediates can be files (concat list) or whole directories (segment parts).
fn cleanup_intermediates(paths: &[PathBuf], passlog_dir: Option<&Path>) {
    for path in paths {
        if path.is_dir() {
            let _ = std::fs::remove_dir_all(path);
        } else if path.exists() {
            let _ = std::fs::remove_file(path);
        }
    }
    if let Some(dir) = passlog_dir
        && dir.exists()
    {
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// lazyframe installs outputs with hard links, so a filesystem without link
/// support is a real (if rare) failure mode worth naming instead of a bare errno.
#[cfg_attr(not(test), allow(dead_code))]
fn describe_link_error(e: &std::io::Error) -> String {
    match e.kind() {
        std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::Unsupported => format!(
            "{e} (this filesystem may not support hard links, which lazyframe needs to install outputs safely)"
        ),
        _ => e.to_string(),
    }
}

#[cfg(test)]
mod install_tests {
    use super::{InstalledOutput, install_output, reserve_backup, rollback_installs};
    use std::path::PathBuf;

    fn temp_root(tag: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "lazyframe-install-test-{}-{tag}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        assert!(std::fs::create_dir_all(&root).is_ok());
        root
    }

    #[test]
    fn backup_reservation_is_exclusive_even_with_leftovers() {
        let root = temp_root("backup-collision");
        let final_output = root.join("clip.mp4");
        assert!(std::fs::write(&final_output, b"the real output").is_ok());
        let first = reserve_backup(&final_output);
        assert!(first.is_ok());
        let first = first.unwrap_or_default();
        // the reservation already created the name, so the next call must skip it.
        let second = reserve_backup(&final_output);
        assert!(second.is_ok());
        let second = second.unwrap_or_default();
        assert_ne!(first, second, "must step over a reserved backup");
        assert_eq!(second.parent(), final_output.parent());
        assert!(second.file_name().is_some_and(|n| {
            n.to_string_lossy()
                .starts_with(".clip.mp4.lazyframe-backup-")
        }));
        // the destination itself is untouched by the reservation.
        assert_eq!(
            std::fs::read(&final_output).ok(),
            Some(b"the real output".to_vec())
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn rollback_removes_partial_installs_and_restores_backups() {
        let root = temp_root("rollback-ok");
        let final_output = root.join("clip.mp4");
        let backup = root.join(".clip.mp4.lazyframe-backup-ok");
        assert!(std::fs::write(&backup, b"old").is_ok());
        assert!(std::fs::write(&final_output, b"new").is_ok());

        let errors = rollback_installs(&[InstalledOutput {
            final_output: final_output.clone(),
            backup: Some(backup),
        }]);
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(std::fs::read(&final_output).ok(), Some(b"old".to_vec()));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn rollback_reports_failure_to_restore_and_preserves_backup() {
        let root = temp_root("rollback-restore-fails");
        let final_output = root.join("clip.mp4");
        let backup = root.join(".clip.mp4.lazyframe-backup-keep");
        assert!(std::fs::write(&backup, b"precious").is_ok());
        // installing a directory where the file must go makes both removals fail.
        assert!(std::fs::create_dir_all(final_output.join("child")).is_ok());

        let errors = rollback_installs(&[InstalledOutput {
            final_output: final_output.clone(),
            backup: Some(backup.clone()),
        }]);
        assert!(!errors.is_empty(), "rollback failures must be reported");
        assert!(
            errors
                .iter()
                .any(|e| e.contains("could not remove partially installed")),
            "{errors:?}"
        );
        assert!(backup.exists(), "failed rollback must preserve the backup");
        assert_eq!(std::fs::read(&backup).ok(), Some(b"precious".to_vec()));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn install_output_refuses_to_clobber_without_a_replacement() {
        let root = temp_root("no-clobber");
        let temp = root.join("new.part");
        let final_output = root.join("clip.mp4");
        assert!(std::fs::write(&temp, b"new").is_ok());
        assert!(std::fs::write(&final_output, b"old").is_ok());
        assert!(matches!(
            install_output(&temp, &final_output, false),
            Err(super::InstallFailure::Untouched(_))
        ));
        assert_eq!(std::fs::read(&final_output).ok(), Some(b"old".to_vec()));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn link_errors_name_the_filesystem_limitation() {
        use super::describe_link_error;
        let denied = std::io::Error::from(std::io::ErrorKind::PermissionDenied);
        assert!(describe_link_error(&denied).contains("may not support hard links"));
        let missing = std::io::Error::from(std::io::ErrorKind::NotFound);
        assert_eq!(
            describe_link_error(&missing),
            std::io::Error::from(std::io::ErrorKind::NotFound).to_string()
        );
    }

    #[test]
    fn install_output_replaces_atomically_when_asked() {
        let root = temp_root("replace");
        let temp = root.join("new.part");
        let final_output = root.join("clip.mp4");
        assert!(std::fs::write(&temp, b"new").is_ok());
        assert!(std::fs::write(&final_output, b"old").is_ok());
        assert!(install_output(&temp, &final_output, true).is_ok());
        assert_eq!(std::fs::read(&final_output).ok(), Some(b"new".to_vec()));
        let _ = std::fs::remove_dir_all(root);
    }
}
