#![forbid(unsafe_code)]
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

// module root shared between the binary and integration tests.

pub mod action;
pub mod app;
pub mod clipboard;
pub mod config;
pub mod error;
pub mod event;
pub mod ffmpeg;
pub mod media;
pub mod profile;
pub mod theme;
pub mod timecode;
pub mod ui;
