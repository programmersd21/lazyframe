// timecode formatting and parsing helpers. seconds are always f64 so ms/s confusion stays out.

use std::fmt;

/// formats seconds as `mm:ss` when under an hour, or `hh:mm:ss` otherwise.
pub fn format_short(sec: f64) -> String {
    let clamped = sec.max(0.0).round() as u64;
    let h = clamped / 3600;
    let m = (clamped % 3600) / 60;
    let s = clamped % 60;
    if h > 0 {
        format!("{h:02}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

/// formats seconds with hundredths for timeline and preview readouts (`00:14.20`).
pub fn format_precise(sec: f64) -> String {
    let total_cs = (sec.max(0.0) * 100.0).round() as u64;
    let h = total_cs / 360_000;
    let m = (total_cs % 360_000) / 6_000;
    let s = (total_cs % 6_000) / 100;
    let cs = total_cs % 100;
    if h > 0 {
        format!("{h:02}:{m:02}:{s:02}.{cs:02}")
    } else {
        format!("{m:02}:{s:02}.{cs:02}")
    }
}

/// formats seconds for frame grab filenames without colons so filesystems stay happy.
pub fn format_filename(sec: f64) -> String {
    let total_cs = (sec.max(0.0) * 100.0).round() as u64;
    let h = total_cs / 360_000;
    let m = (total_cs % 360_000) / 6_000;
    let s = (total_cs % 6_000) / 100;
    let cs = total_cs % 100;
    format!("{h:02}h{m:02}m{s:02}s{cs:02}")
}

/// formats seconds with three decimals for ffmpeg `-ss` and `-t` flags.
pub fn format_ffmpeg(sec: f64) -> String {
    format!("{:.3}", sec.max(0.0))
}

/// error returned when parsing a user-typed timecode string fails.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseTimeError;

impl fmt::Display for ParseTimeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("invalid timecode")
    }
}

/// parses `ss`, `mm:ss`, or `hh:mm:ss` (with optional fractional seconds) into seconds.
pub fn parse(input: &str) -> Result<f64, ParseTimeError> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(ParseTimeError);
    }
    let parts: Vec<&str> = trimmed.split(':').collect();
    let total = match parts.as_slice() {
        [s] => parse_nonneg_f64(s)?,
        [m, s] => {
            let mins = parse_nonneg_u64(m)?;
            let secs = parse_nonneg_f64(s)?;
            if secs >= 60.0 {
                return Err(ParseTimeError);
            }
            (mins as f64) * 60.0 + secs
        }
        [h, m, s] => {
            let hrs = parse_nonneg_u64(h)?;
            let mins = parse_nonneg_u64(m)?;
            let secs = parse_nonneg_f64(s)?;
            if mins >= 60 || secs >= 60.0 {
                return Err(ParseTimeError);
            }
            (hrs as f64) * 3600.0 + (mins as f64) * 60.0 + secs
        }
        _ => return Err(ParseTimeError),
    };
    Ok(total)
}

fn parse_nonneg_u64(s: &str) -> Result<u64, ParseTimeError> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return Err(ParseTimeError);
    }
    s.parse::<u64>().map_err(|_| ParseTimeError)
}

fn parse_nonneg_f64(s: &str) -> Result<f64, ParseTimeError> {
    if s.is_empty() || s.starts_with('-') || s.starts_with('+') {
        return Err(ParseTimeError);
    }
    let v = s.parse::<f64>().map_err(|_| ParseTimeError)?;
    if !v.is_finite() || v < 0.0 {
        return Err(ParseTimeError);
    }
    Ok(v)
}
