// multi-segment export planning: separate files per range, or parts joined by the concat demuxer.
// i render each part first and only then concat-copy them, because every part shares the
// same resolved settings, so codec parameters match by construction instead of by luck.

use std::path::{Path, PathBuf};

use crate::error::PlanError;
use crate::ffmpeg::args::{
    FfmpegCommand, RenderSpec, build_commands_with_audio_stream, build_concat_command,
};
use crate::ffmpeg::hwaccel::Capabilities;
use crate::ffmpeg::plan::{Settings, TimeRange, TimestampSec, effective_ranges, resolve_plan};
use crate::ffmpeg::probe::MediaMeta;

/// everything the runner needs for a segment export job.
#[derive(Debug, Clone)]
pub struct SegmentExport {
    pub commands: Vec<FfmpegCommand>,
    /// (temp, final) pairs installed only after every command succeeds.
    pub installs: Vec<(PathBuf, PathBuf)>,
    /// paths removed on both success and failure (part files, concat list, their directory).
    pub intermediates: Vec<PathBuf>,
    /// sum of part durations; the runner uses it for the concat command's progress.
    pub total_duration_sec: f64,
}

/// final file names for separate exports: `{stem}_part01`, `{stem}_part02`, ...
/// the part index follows the user's segment list order, not chronological order,
/// so a reordered list exports in the order the user arranged.
pub fn segment_final_paths(
    input: &Path,
    output_dir: &Path,
    ext: &str,
    count: usize,
) -> Vec<PathBuf> {
    let stem = input
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "output".into());
    (0..count)
        .map(|i| output_dir.join(format!("{stem}_part{:02}.{}", i + 1, ext)))
        .collect()
}

/// concat demuxer list contents. single quotes inside paths are escaped the ffmpeg way
/// (`'\''`) so a directory like `it's a clip/` cannot break the list file.
pub fn concat_list_contents(parts: &[PathBuf]) -> String {
    let mut out = String::new();
    for part in parts {
        out.push_str("file '");
        out.push_str(&part.to_string_lossy().replace('\'', "'\\''"));
        out.push_str("'\n");
    }
    out
}

fn validate_ranges(settings: &Settings, meta: &MediaMeta) -> Result<Vec<TimeRange>, PlanError> {
    let ranges = effective_ranges(settings);
    if ranges.is_empty() {
        return Err(PlanError::InvalidDuration);
    }
    for range in &ranges {
        range.validate(meta.duration_sec)?;
    }
    // overlaps are rejected at edit time, but a hand-edited settings snapshot could still
    // carry some into a render; exporting those would double-print media, so refuse here too.
    for (i, a) in ranges.iter().enumerate() {
        for b in ranges.iter().skip(i + 1) {
            if a.overlaps(*b) {
                return Err(PlanError::InvalidDuration);
            }
        }
    }
    Ok(ranges)
}

fn segment_settings(
    base: &Settings,
    range: TimeRange,
    concat: bool,
    total_duration: f64,
) -> Settings {
    let mut settings = base.clone();
    settings.start = TimestampSec(range.start_sec());
    settings.end = TimestampSec(range.end_sec());
    settings.segments.clear();
    settings.segment_concat = false;
    if concat
        && let Some(target_mb) = settings.target_mb
        && total_duration > 0.0
    {
        // scale the size target by duration share so every part encodes at the same
        // bitrate. concat-copy needs matching codec parameters across parts.
        settings.target_mb = Some((target_mb * range.duration_sec() / total_duration).max(0.1));
    }
    settings
}

fn build_part_commands(
    settings: &Settings,
    meta: &MediaMeta,
    caps: &Capabilities,
    audio_stream: u32,
    input: &Path,
    output: &Path,
    passlog_prefix: Option<PathBuf>,
) -> Result<Vec<FfmpegCommand>, PlanError> {
    let plan = resolve_plan(settings, meta, caps)?;
    let spec = RenderSpec {
        input,
        output,
        start_sec: settings.start.0,
        duration_sec: settings.duration_sec(),
        source_pix_fmt: meta.pix_fmt.as_deref(),
        passlog_prefix,
        caps,
    };
    Ok(build_commands_with_audio_stream(&plan, &spec, audio_stream))
}

fn normalize_weights(commands: &mut [FfmpegCommand]) {
    let total: f64 = commands.iter().map(|c| c.weight).sum();
    if total > 0.0 {
        for cmd in commands.iter_mut() {
            cmd.weight /= total;
        }
    }
}

/// separate-files export: one rendered file per range, installed together at the end.
#[allow(clippy::too_many_arguments)]
pub fn build_separate_export(
    base_settings: &Settings,
    meta: &MediaMeta,
    caps: &Capabilities,
    audio_stream: u32,
    input: &Path,
    temps_and_finals: &[(PathBuf, PathBuf)],
    passlog_base: Option<&Path>,
) -> Result<SegmentExport, PlanError> {
    let ranges = validate_ranges(base_settings, meta)?;
    if ranges.len() != temps_and_finals.len() {
        return Err(PlanError::InvalidDuration);
    }
    let total_duration: f64 = ranges.iter().map(|r| r.duration_sec()).sum();
    let mut commands = Vec::new();
    for (i, range) in ranges.iter().enumerate() {
        let settings = segment_settings(base_settings, *range, false, total_duration);
        let prefix = passlog_base.map(|b| b.join(format!("seg{i}")));
        let mut part = build_part_commands(
            &settings,
            meta,
            caps,
            audio_stream,
            input,
            &temps_and_finals[i].0,
            prefix,
        )?;
        let share = range.duration_sec() / total_duration.max(0.001);
        let each = share / part.len().max(1) as f64;
        for cmd in &mut part {
            cmd.weight = each;
        }
        commands.extend(part);
    }
    normalize_weights(&mut commands);
    Ok(SegmentExport {
        commands,
        installs: temps_and_finals.to_vec(),
        intermediates: Vec::new(),
        total_duration_sec: total_duration,
    })
}

/// concatenated export: parts render to `parts_dir`, then one concat-copy command
/// joins them into `final_temp`, which the runner installs as `final_output`.
/// `parts_dir` and the list file ride along as intermediates so nothing leaks.
#[allow(clippy::too_many_arguments)]
pub fn build_concat_export(
    base_settings: &Settings,
    meta: &MediaMeta,
    caps: &Capabilities,
    audio_stream: u32,
    input: &Path,
    parts_dir: &Path,
    part_ext: &str,
    list_path: &Path,
    final_temp: &Path,
    final_output: &Path,
    passlog_base: Option<&Path>,
) -> Result<SegmentExport, PlanError> {
    let ranges = validate_ranges(base_settings, meta)?;
    let total_duration: f64 = ranges.iter().map(|r| r.duration_sec()).sum();
    let parts: Vec<PathBuf> = (0..ranges.len())
        .map(|i| parts_dir.join(format!("part{i:02}.{part_ext}")))
        .collect();
    let mut commands = Vec::new();
    for (i, range) in ranges.iter().enumerate() {
        let settings = segment_settings(base_settings, *range, true, total_duration);
        let prefix = passlog_base.map(|b| b.join(format!("seg{i}")));
        let mut part = build_part_commands(
            &settings,
            meta,
            caps,
            audio_stream,
            input,
            &parts[i],
            prefix,
        )?;
        let share = (range.duration_sec() / total_duration.max(0.001)) * 0.95;
        let each = share / part.len().max(1) as f64;
        for cmd in &mut part {
            cmd.weight = each;
        }
        commands.extend(part);
    }
    commands.push(build_concat_command(list_path, final_temp, 0.05));
    normalize_weights(&mut commands);
    Ok(SegmentExport {
        commands,
        installs: vec![(final_temp.to_path_buf(), final_output.to_path_buf())],
        intermediates: vec![parts_dir.to_path_buf(), list_path.to_path_buf()],
        total_duration_sec: total_duration,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn concat_list_escapes_single_quotes() {
        let parts = vec![
            PathBuf::from("/tmp/it's a clip/part00.mp4"),
            PathBuf::from("/tmp/plain/part01.mp4"),
        ];
        let contents = concat_list_contents(&parts);
        assert!(contents.contains("file '/tmp/it'\\''s a clip/part00.mp4'\n"));
        assert!(contents.contains("file '/tmp/plain/part01.mp4'\n"));
    }

    #[test]
    fn segment_final_paths_number_parts_in_order() {
        let paths = segment_final_paths(
            Path::new("some/clip.with.dots.mp4"),
            Path::new("out dir"),
            "mkv",
            3,
        );
        assert_eq!(paths.len(), 3);
        assert_eq!(paths[0], PathBuf::from("out dir/clip.with.dots_part01.mkv"));
        assert_eq!(paths[2], PathBuf::from("out dir/clip.with.dots_part03.mkv"));
    }
}
