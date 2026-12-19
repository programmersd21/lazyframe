// top header strip: single borderless row with dot-separated metadata and compact mode pill.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use crate::app::App;
use crate::timecode::format_short;

/// renders the borderless header bar.
pub fn render(frame: &mut Frame<'_>, area: Rect, app: &App) {
    let pal = app.palette();
    let is_copy = app.plan.as_ref().is_ok_and(|p| p.is_stream_copy());
    let badge = if is_copy {
        "[stream copy]"
    } else {
        "[re-encode]"
    };
    let badge_color = if is_copy { pal.ok } else { pal.reencode };

    let size_mb = app.meta.size_bytes as f64 / (1024.0 * 1024.0);
    let vcodec = app.meta.video_codec.as_deref().unwrap_or("audio");
    let specs = format!(
        "{}x{} · {:.0}fps · {} · {:.1}mb · {}  ",
        app.meta.width,
        app.meta.height,
        app.meta.fps,
        vcodec,
        size_mb,
        format_short(app.meta.duration_sec),
    );
    let right_text = format!("{specs}{badge} ");
    let right_w = right_text.chars().count();

    let prefix = " ▶ lazyframe · ";
    let avail_name = (area.width as usize).saturating_sub(prefix.chars().count() + right_w + 1);
    let display_name = middle_truncate(&app.file_name, avail_name);

    let left_len = prefix.chars().count() + display_name.chars().count();
    let pad = (area.width as usize).saturating_sub(left_len + right_w);

    let line = Line::from(vec![
        Span::styled(
            " ▶ ",
            Style::default()
                .fg(pal.preview_accent)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            "lazyframe",
            Style::default().fg(pal.fg).add_modifier(Modifier::BOLD),
        ),
        Span::styled(" · ", Style::default().fg(pal.muted)),
        Span::styled(display_name, Style::default().fg(pal.fg)),
        Span::raw(" ".repeat(pad)),
        Span::styled(specs, Style::default().fg(pal.muted)),
        Span::styled(
            format!("{badge} "),
            Style::default()
                .fg(badge_color)
                .add_modifier(Modifier::BOLD),
        ),
    ]);

    frame.render_widget(Paragraph::new(line), area);
}

fn middle_truncate(s: &str, max_len: usize) -> String {
    if s.chars().count() <= max_len {
        return s.to_string();
    }
    if max_len <= 5 {
        return s.chars().take(max_len).collect();
    }
    let keep = max_len - 3;
    let head = keep / 2;
    let tail = keep - head;
    let start: String = s.chars().take(head).collect();
    let end: String = s
        .chars()
        .rev()
        .take(tail)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    format!("{start}...{end}")
}
