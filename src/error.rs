// typed errors for lazyframe. no anyhow, no swallowed io failures, all messages lowercase.

use std::path::PathBuf;
use thiserror::Error;

/// top-level error type returned by startup, probe, config, and render paths.
#[derive(Debug, Error)]
pub enum AppError {
    /// ffmpeg or ffprobe binary is missing from path or too old to support the flags i rely on.
    #[error("{0}")]
    Env(String),

    /// ffprobe rejected the input file or could not extract required stream metadata.
    #[error("probe failed: {0}")]
    Probe(String),

    /// config file could not be read.
    #[error("could not read config {path}: {source}")]
    ConfigRead {
        path: PathBuf,
        source: std::io::Error,
    },

    /// config file could not be saved without risking existing user settings.
    #[error("could not save config {path}: {source}")]
    ConfigWrite {
        path: PathBuf,
        source: std::io::Error,
    },

    /// plan resolution hit an unrecoverable conflict or invalid bitrate target.
    #[error("{0}")]
    Plan(#[from] PlanError),

    /// filesystem error before or during render (permissions, missing dir, rename failure).
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}

/// errors produced by the pure encode planner and bitrate math.
#[derive(Debug, Error, Clone, PartialEq)]
pub enum PlanError {
    /// the requested target file size leaves less than the minimum viable video bitrate.
    #[error("target too small, min ~{min_mb:.1} mb")]
    TargetTooSmall { min_mb: f64 },

    /// duration is zero or negative so bitrate division would explode.
    #[error("duration must be positive")]
    InvalidDuration,
}
