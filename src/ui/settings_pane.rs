// settings pane: clean tabs in top border, right-aligned values, hairline rule before summary.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Paragraph};

use crate::action::{Focus, SettingsTab};
use crate::app::App;
use crate::ffmpeg::plan::{RateControl, Scale, VideoPlan};

/// renders pane 2 (`2 settings · encode · audio`).
pub fn render(frame: &mut Frame<'_>, area: Rect, app: &App) {
    let pal = app.palette();
    let focused = app.focus == Focus::Settings;
    let border_color = if focused {
        pal.settings_accent
    } else {
        pal.border_idle
    };
    let enc_style = if app.settings_tab == SettingsTab::Encode {
        Style::default()
            .fg(pal.bg)
            .bg(pal.settings_accent)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(pal.muted)
    };
    let aud_style = if app.settings_tab == SettingsTab::Audio {
        Style::default()
            .fg(pal.bg)
            .bg(pal.settings_accent)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(pal.muted)
    };
    let more_style = if app.settings_tab == SettingsTab::More {
        Style::default()
            .fg(pal.bg)
            .bg(pal.settings_accent)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(pal.muted)
    };

    let title = Line::from(vec![
        Span::styled(
            " 2 settings ",
            Style::default().fg(if focused {
                pal.settings_accent
            } else {
                pal.muted
            }),
        ),
        // tight chips with plain gaps instead of padded chips: the padded form
        // pushed "fx" flush into the top-right corner on a 34-column pane.
        Span::styled("encode", enc_style),
        Span::raw("  "),
        Span::styled("audio", aud_style),
        Span::raw("  "),
        Span::styled("fx", more_style),
        Span::raw(" "),
    ]);

    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .padding(ratatui::widgets::Padding {
            left: 2,
            right: 3,
            ..ratatui::widgets::Padding::default()
        })
        .style(Style::default().bg(pal.bg))
        .border_style(Style::default().fg(border_color))
        .title(title);

    let inner = block.inner(area);
    frame.render_widget(block, area);

    let mut lines: Vec<Line<'static>> = Vec::with_capacity(inner.height as usize);
    let w = inner.width as usize;
    match app.settings_tab {
        SettingsTab::Encode => build_encode_rows(app, w, &mut lines),
        SettingsTab::Audio => build_audio_rows(app, w, &mut lines),
        SettingsTab::More => build_more_rows(app, w, &mut lines),
    }

    // at the 80x24 minimum the fx tab is exactly one line too tall; clipping the
    // tail here is deliberate and drops the least important hint, not a mid-row.
    lines.truncate(inner.height as usize);
    frame.render_widget(Paragraph::new(lines), inner);
}

fn build_encode_rows(app: &App, width: usize, out: &mut Vec<Line<'static>>) {
    let pal = app.palette();
    let focused = app.focus == Focus::Settings;

    let res_val = match app.settings.scale {
        None => "source".into(),
        Some(Scale::Height(h)) => format!("{h}p"),
        Some(Scale::Width(w)) => format!("{w}w"),
        Some(Scale::Exact(w, h)) => format!("{w}x{h}"),
    };
    let fps_val = app
        .settings
        .fps
        .map(|f| f.to_string())
        .unwrap_or_else(|| "source".into());
    let crop_val = app
        .settings
        .crop
        .map(|c| format!("{}x{}+{}+{}", c.w, c.h, c.x, c.y))
        .unwrap_or_else(|| "off".into());
    let target_val = match app.settings.target_mb {
        Some(mb) => match app.active_preset_label() {
            Some(label) => format!("{mb:.1}mb ({label})"),
            None => format!("{mb:.1}mb"),
        },
        None => "off".into(),
    };
    let crf_val = app
        .settings
        .crf
        .map(|c| c.to_string())
        .unwrap_or_else(|| "auto".into());
    let (pass_val, est_br): (String, String) = match &app.plan {
        Ok(p) => match &p.video {
            VideoPlan::Copy => ("copy".into(), "source".into()),
            VideoPlan::Gif { .. } => ("gif".into(), "n/a".into()),
            VideoPlan::None => ("none".into(), "n/a".into()),
            VideoPlan::Encode { rate, .. } => match rate {
                RateControl::Crf(_) => ("crf".into(), "auto".into()),
                RateControl::TargetBitrate(k) => ("1-pass".into(), format!("{}kbps", k.0)),
                RateControl::TwoPass(k) => ("2-pass".into(), format!("{}kbps", k.0)),
            },
        },
        Err(_) => ("err".into(), "too small".into()),
    };
    let est_size = if let Some(mb) = app.settings.target_mb {
        format!("{mb:.1}mb")
    } else if app.plan.as_ref().is_ok_and(|p| p.is_stream_copy()) && app.meta.duration_sec > 0.0 {
        let ratio = (app.settings.duration_sec() / app.meta.duration_sec).clamp(0.0, 1.0);
        let est = (app.meta.size_bytes as f64 / (1024.0 * 1024.0)) * ratio;
        format!("~{est:.1}mb")
    } else {
        "unknown".into()
    };
    let copy_active = app
        .plan
        .as_ref()
        .is_ok_and(|plan| matches!(plan.video, VideoPlan::Copy));

    let editable: [(&str, String, bool); 7] = [
        ("container", app.settings.container.as_str().into(), false),
        ("encoder", app.settings.encoder.label().into(), false),
        ("resolution", res_val, false),
        ("fps", fps_val, false),
        ("crop", crop_val, false),
        ("target", target_val, false),
        ("quality", crf_val, false),
    ];

    out.push(Line::from(Span::styled(
        "   output",
        Style::default().fg(pal.muted),
    )));
    for (idx, (label, val, readonly)) in editable[..2].iter().enumerate() {
        let selected = focused && app.settings_row == idx;
        let display_val = if selected && app.editing {
            format!("{}_", app.edit_buf)
        } else {
            val.clone()
        };
        out.push(format_row(
            label,
            &display_val,
            width,
            selected,
            *readonly,
            &pal,
        ));
    }

    push_divider(width, &pal, out);
    out.push(Line::from(Span::styled(
        "   video",
        Style::default().fg(pal.muted),
    )));
    for (offset, (label, val, readonly)) in editable[2..].iter().enumerate() {
        let idx = offset + 2;
        let selected = focused && app.settings_row == idx;
        let inactive = copy_active && (2..=6).contains(&idx);
        let display_val = if selected && app.editing {
            format!("{}_", app.edit_buf)
        } else if inactive {
            format!("{val} -")
        } else {
            val.clone()
        };
        out.push(format_row(
            label,
            &display_val,
            width,
            selected,
            *readonly || inactive,
            &pal,
        ));
    }

    let strip_sel = focused && app.settings_row == 7;
    out.push(format_row(
        "strip meta",
        if app.settings.strip_metadata {
            "yes"
        } else {
            "no"
        },
        width,
        strip_sel,
        false,
        &pal,
    ));

    push_divider(width, &pal, out);
    out.push(Line::from(Span::styled(
        "   estimate",
        Style::default().fg(pal.muted),
    )));
    out.push(format_row("pass", &pass_val, width, false, true, &pal));
    out.push(format_row("est size", &est_size, width, false, true, &pal));
    out.push(format_row("est bitrate", &est_br, width, false, true, &pal));
}

fn push_divider(width: usize, pal: &crate::theme::Palette, out: &mut Vec<Line<'static>>) {
    let line = "─".repeat(width.saturating_sub(3));
    out.push(Line::from(vec![
        Span::raw("   "),
        Span::styled(line, Style::default().fg(pal.border_idle)),
    ]));
}

fn build_audio_rows(app: &App, width: usize, out: &mut Vec<Line<'static>>) {
    let pal = app.palette();
    let focused = app.focus == Focus::Settings;
    let audio_stream_count = app
        .meta
        .streams
        .iter()
        .filter(|stream| stream.kind == "audio")
        .count();
    let audio_stream_value = format!("{}", app.audio_stream.saturating_add(1));
    let rows: [(&str, String); 7] = [
        ("mute", if app.settings.mute { "yes" } else { "no" }.into()),
        ("bitrate", format!("{}k", app.settings.audio_bitrate_kbps)),
        ("gain", format!("{:+.1}db", app.settings.gain_db)),
        ("fade in", format!("{:.2}s", app.settings.fade_in)),
        ("fade out", format!("{:.2}s", app.settings.fade_out)),
        (
            "track",
            if audio_stream_count == 0 {
                "none".into()
            } else {
                audio_stream_value
            },
        ),
        (
            "loudnorm",
            if app.settings.loudnorm { "yes" } else { "no" }.into(),
        ),
    ];

    for (idx, (label, val)) in rows.into_iter().enumerate() {
        let selected = focused && app.settings_row == idx;
        let display_val = if selected && app.editing {
            format!("{}_", app.edit_buf)
        } else {
            val
        };
        out.push(format_row(
            label,
            &display_val,
            width,
            selected,
            false,
            &pal,
        ));
    }
}

fn build_more_rows(app: &App, width: usize, out: &mut Vec<Line<'static>>) {
    // same sectioned rhythm as the encode tab: label, rows, hairline. the fx tab
    // carries options that do not fit encode/audio, so grouping is what keeps it readable.
    let pal = app.palette();
    let focused = app.focus == Focus::Settings;

    // keep every value short: the pane is 34 columns wide and format_row truncates,
    // but a truncated value is still a worse read than a compact one.
    let segments_val = if app.settings.segments.is_empty() {
        "off".to_string()
    } else if app.settings.segment_concat {
        format!("{} · concat", app.settings.segments.len())
    } else {
        format!("{} · files", app.settings.segments.len())
    };
    let profile_val = app
        .active_profile
        .clone()
        .unwrap_or_else(|| "custom".into());
    let subtitle_count = app
        .meta
        .streams
        .iter()
        .filter(|s| s.kind == "subtitle")
        .count();
    let subtitles_val = if !app.settings.keep_subtitles {
        "off".to_string()
    } else if subtitle_count == 0 {
        "on".to_string()
    } else {
        format!("on ({subtitle_count})")
    };

    // row order here is load-bearing: change_setting/apply_typed_value and the
    // mouse map in input.rs all index by these positions.
    let rows: [(&str, String); 7] = [
        ("trim mode", app.settings.trim_mode.label().into()),
        ("segments", segments_val),
        ("rotation", app.settings.rotation.label().into()),
        ("flip", app.settings.flip.label().into()),
        ("aspect", app.settings.aspect_mode.label().into()),
        ("subtitles", subtitles_val),
        ("profile", profile_val),
    ];

    let section = |out: &mut Vec<Line<'static>>, title: &str| {
        out.push(Line::from(Span::styled(
            format!("   {title}"),
            Style::default().fg(pal.muted),
        )));
    };
    let row = |out: &mut Vec<Line<'static>>, idx: usize| {
        let (label, val) = &rows[idx];
        let selected = focused && app.settings_row == idx;
        let display_val = if selected && app.editing {
            format!("{}_", app.edit_buf)
        } else {
            val.clone()
        };
        out.push(format_row(
            label,
            &display_val,
            width,
            selected,
            false,
            &pal,
        ));
    };

    section(out, "trim");
    row(out, 0);
    row(out, 1);
    push_divider(width, &pal, out);
    section(out, "transform");
    row(out, 2);
    row(out, 3);
    push_divider(width, &pal, out);
    section(out, "output");
    row(out, 4);
    row(out, 5);
    push_divider(width, &pal, out);
    section(out, "profile");
    row(out, 6);
    push_divider(width, &pal, out);
    // these must fit in a 34-column pane; anything longer is silently clipped.
    out.push(Line::from(Span::styled(
        "   P save R ren D dup X del",
        Style::default().fg(pal.muted),
    )));
    out.push(Line::from(Span::styled(
        "   W/U files · space pick",
        Style::default().fg(pal.muted),
    )));
}

fn format_row(
    label: &str,
    val: &str,
    width: usize,
    selected: bool,
    readonly: bool,
    pal: &crate::theme::Palette,
) -> Line<'static> {
    // truncate with an ellipsis instead of letting ratatui clip mid-glyph: a value
    // that ends in "…" reads as "there is more", a chopped word reads as a bug.
    let max_val = width.saturating_sub(3 + label.chars().count() + 2).max(1);
    let val: String = if val.chars().count() > max_val {
        let mut short: String = val.chars().take(max_val.saturating_sub(1)).collect();
        short.push('…');
        short
    } else {
        val.to_string()
    };
    let val = val.as_str();
    let marker = if selected { " ▸ " } else { "   " };
    let row_bg = if selected {
        Style::default().bg(pal.overlay_bg)
    } else {
        Style::default()
    };
    let marker_style = if selected {
        row_bg.fg(pal.settings_accent).add_modifier(Modifier::BOLD)
    } else {
        row_bg
    };
    let label_style = if selected {
        row_bg.fg(pal.fg).add_modifier(Modifier::BOLD)
    } else if readonly {
        row_bg.fg(pal.muted)
    } else {
        row_bg.fg(pal.fg)
    };
    let is_inactive_val = matches!(val, "off" | "no" | "none" | "n/a");
    let val_style = if selected {
        row_bg.fg(pal.settings_accent).add_modifier(Modifier::BOLD)
    } else if readonly || is_inactive_val {
        row_bg.fg(pal.muted)
    } else {
        row_bg.fg(pal.fg).add_modifier(Modifier::BOLD)
    };

    let used = 3 + label.len() + val.len() + 2;
    let gap = width.saturating_sub(used).max(1);
    let leader = " ".repeat(gap);

    Line::from(vec![
        Span::styled(marker, marker_style),
        Span::styled(label.to_string(), label_style),
        Span::styled(leader, row_bg),
        Span::styled(val.to_string(), val_style),
        Span::styled("  ", row_bg),
    ])
    .style(row_bg)
}
