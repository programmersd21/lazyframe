// timeline pane: dimmed waveform outside [in, out], box-drawing ruler ticks, razor-thin playhead.

use ratatui::Frame;
use ratatui::layout::{Alignment, Rect};
use ratatui::style::Style;
use ratatui::symbols::merge::MergeStrategy;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Paragraph};
use ratatui_image::{Resize, StatefulImage};

use crate::action::Focus;
use crate::app::App;
use crate::media::waveform::{amp_to_block, resample_peaks};
use crate::timecode::{format_precise, format_short};
use crate::ui::gradient::sample_gradient;

/// maps a terminal column in the timeline pane to a 0..=1 position on the
/// waveform/ruler axis. shared with mouse scrubbing so clicks and the drawn
/// playhead use the exact same geometry.
pub fn timeline_fraction(area: Rect, col: u16) -> Option<f64> {
    let inner_w = area.width.checked_sub(4)?;
    let inner_h = area.height.checked_sub(2)?;
    if inner_h < 3 || inner_w < 4 {
        return None;
    }
    let span = inner_w.saturating_sub(2).saturating_sub(1);
    if span == 0 {
        return None;
    }
    let start = area.x.saturating_add(3);
    Some((col.saturating_sub(start) as f64 / span as f64).clamp(0.0, 1.0))
}

/// maps a timestamp onto the timeline axis, clamped to the media duration.
pub fn time_to_col(time_sec: f64, duration_sec: f64, span: usize) -> usize {
    let duration = if duration_sec.is_finite() {
        duration_sec.max(0.001)
    } else {
        0.001
    };
    let time = if time_sec.is_finite() {
        time_sec.clamp(0.0, duration)
    } else {
        0.0
    };
    let span = span.max(1);
    ((time / duration) * span as f64).round() as usize
}

/// renders pane 3 (`3 timeline`).
pub fn render(frame: &mut Frame<'_>, area: Rect, app: &mut App) {
    let pal = app.palette();
    let focused = app.focus == Focus::Timeline;
    let border_color = if focused {
        pal.timeline_accent
    } else {
        pal.border_idle
    };
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .merge_borders(MergeStrategy::Exact)
        .padding(ratatui::widgets::Padding::horizontal(1))
        .style(Style::default().bg(pal.bg))
        .border_style(Style::default().fg(border_color))
        .title(Span::styled(
            if app.settings.segments.is_empty() {
                " 3 timeline ".to_string()
            } else {
                format!(" 3 timeline · {} segs ", app.settings.segments.len())
            },
            Style::default().fg(if focused {
                pal.timeline_accent
            } else {
                pal.muted
            }),
        ));

    let inner = block.inner(area);
    frame.render_widget(block, area);

    if inner.height < 3 || inner.width < 4 {
        return;
    }

    // filmstrip takes the top two rows when enabled; the text rows keep their
    // geometry below it so waveform columns still line up with ruler columns.
    let text_area = if app.filmstrip_enabled && inner.height >= 5 {
        let strip = Rect::new(inner.x, inner.y, inner.width, 2);
        let count = app.filmstrip_cells.len().max(1) as u16;
        let cell_w = inner.width / count;
        for (idx, cell) in app.filmstrip_cells.iter_mut().enumerate() {
            let x = inner.x + (idx as u16) * cell_w;
            let w = if idx + 1 == count as usize {
                inner.width.saturating_sub((idx as u16) * cell_w)
            } else {
                cell_w
            };
            if w == 0 {
                continue;
            }
            let rect = Rect::new(x, strip.y, w, strip.height);
            match cell {
                Some(state) => {
                    let img = StatefulImage::default().resize(Resize::Scale(None));
                    frame.render_stateful_widget(img, rect, state);
                }
                None => {
                    frame.render_widget(
                        Paragraph::new(Line::from(Span::styled(
                            "…",
                            Style::default().fg(pal.muted),
                        )))
                        .alignment(Alignment::Center),
                        rect,
                    );
                }
            }
        }
        Rect::new(inner.x, inner.y + 2, inner.width, inner.height - 2)
    } else {
        inner
    };

    let w = inner.width.saturating_sub(2) as usize;
    let span = w.saturating_sub(1);
    let dur = app.meta.duration_sec.max(0.001);
    let in_col = time_to_col(app.settings.start.0, dur, span);
    let out_col = time_to_col(app.settings.end.0, dur, span);
    let ph_col = time_to_col(app.playhead, dur, span);

    // row 1: audio waveform dimmed outside [in, out], restrained primary accent inside.
    let peaks = resample_peaks(&app.waveform, w);
    let mut wave_spans = vec![Span::raw(" ")];
    if !app.meta.has_audio() {
        wave_spans.push(Span::styled(
            format!("{:^w$}", "no audio"),
            Style::default().fg(pal.muted),
        ));
    } else {
        for (i, amp) in peaks.into_iter().enumerate() {
            let ch = if i == ph_col {
                "┃".to_string()
            } else {
                amp_to_block(amp).to_string()
            };
            let style = if i == ph_col {
                Style::default().fg(pal.fg)
            } else if i >= in_col && i <= out_col {
                let span_len = out_col.saturating_sub(in_col).max(1) as f64;
                let t = (i.saturating_sub(in_col) as f64) / span_len;
                Style::default().fg(sample_gradient(pal.gradient, t))
            } else {
                Style::default().fg(pal.border_idle)
            };
            wave_spans.push(Span::styled(ch, style));
        }
    }

    // row 2: crisp box-drawing ruler with ┼ keyframes, ┣/┫ trim edges, and ┃ playhead.
    let mut kf_cols = vec![false; w];
    for &k in &app.keyframes {
        let col = time_to_col(k, dur, span);
        if col < w {
            kf_cols[col] = true;
        }
    }
    let mut ruler_spans = vec![Span::raw(" ")];
    for (i, &is_kf) in kf_cols.iter().enumerate() {
        let (ch, style) = if i == ph_col {
            ("┃", Style::default().fg(pal.fg).bg(pal.overlay_bg))
        } else if i == in_col {
            (
                "┣",
                Style::default().fg(pal.timeline_accent).bg(pal.overlay_bg),
            )
        } else if i == out_col {
            (
                "┫",
                Style::default().fg(pal.timeline_accent).bg(pal.overlay_bg),
            )
        } else if is_kf && i % 2 == 0 {
            let s = if i > in_col && i < out_col {
                Style::default().fg(pal.muted).bg(pal.overlay_bg)
            } else {
                Style::default().fg(pal.muted)
            };
            ("┼", s)
        } else if i > in_col && i < out_col {
            (
                "─",
                Style::default().fg(pal.timeline_accent).bg(pal.overlay_bg),
            )
        } else {
            ("─", Style::default().fg(pal.border_idle))
        };
        ruler_spans.push(Span::styled(ch, style));
    }

    // row 3: aligned summary readout with · separators.
    let snap = if app.settings.keyframe_snap {
        "on"
    } else {
        "off"
    };
    let segment_summary = if app.settings.segments.is_empty() {
        String::new()
    } else {
        let total: f64 = app.settings.segments.iter().map(|r| r.duration_sec()).sum();
        let selected = app.selected_segment.map(|i| i + 1).unwrap_or(0);
        let mode = if app.settings.segment_concat {
            "concat"
        } else {
            "separate"
        };
        format!(
            " · seg {selected}/{} {total:.1}s {mode}",
            app.settings.segments.len()
        )
    };
    let left_summary = format!(
        " in {} · out {} ({:.1}s) · snap {snap}{segment_summary}",
        format_precise(app.settings.start.0),
        format_precise(app.settings.end.0),
        app.settings.duration_sec(),
    );
    let right_summary = format!("{} ", format_short(app.meta.duration_sec));
    let pad = (inner.width as usize)
        .saturating_sub(left_summary.chars().count() + right_summary.chars().count());
    let summary_line = Line::from(vec![
        Span::styled(left_summary, Style::default().fg(pal.muted)),
        Span::raw(" ".repeat(pad)),
        Span::styled(right_summary, Style::default().fg(pal.muted)),
    ]);

    frame.render_widget(
        Paragraph::new(vec![
            Line::from(wave_spans),
            Line::from(ruler_spans),
            summary_line,
        ]),
        text_area,
    );
}
