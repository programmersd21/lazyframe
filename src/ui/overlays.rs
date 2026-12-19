// centered overlays for keybinding help (`?`) and ffmpeg stderr tail after a failed render.

use ratatui::Frame;
use ratatui::layout::{Alignment, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Paragraph};

use crate::app::{App, RenderOutcome};
use crate::event::{KEYMAP_HELP, KeyHelp};
use crate::theme::Palette;

/// renders the centered help sheet generated directly from `KEYMAP_HELP`.
///
/// Grouped by scope with colored section headers, a fixed key column, and scrolling when the
/// terminal is too short to show every row. Keeps panels readable on narrow terminals (80x24).
pub fn render_help(frame: &mut Frame<'_>, area: Rect, app: &mut App) {
    if area.width < 8 || area.height < 4 {
        return;
    }
    let pal = app.palette();
    let groups = grouped_help();

    let max_key = KEYMAP_HELP
        .iter()
        .map(|e| e.key.chars().count())
        .max()
        .unwrap_or(0);
    let max_desc = KEYMAP_HELP
        .iter()
        .map(|e| e.desc.chars().count())
        .max()
        .unwrap_or(0);
    let row_w = 2 + max_key + 2 + max_desc;
    let natural_w = u16::try_from(row_w + 5).unwrap_or(u16::MAX);
    let max_w = area.width.saturating_sub(2).max(1);
    let w = natural_w.clamp(34, 72).min(max_w);

    let inner_w = w.saturating_sub(4) as usize;
    let lines = build_help_lines(&groups, inner_w, &pal);
    let total_lines = lines.len();

    let max_h = area.height.saturating_sub(2).max(4).min(area.height);
    let desired_h = (total_lines.min(u16::MAX as usize) as u16).saturating_add(2);
    let h = desired_h.min(max_h).max(4.min(area.height));
    let inner_h = h.saturating_sub(2) as usize;

    let max_scroll = total_lines.saturating_sub(inner_h);
    app.help_max_scroll = max_scroll;
    let scroll = app.help_scroll.min(max_scroll);
    app.help_scroll = scroll;

    let x = area.x + area.width.saturating_sub(w) / 2;
    let y = area.y + area.height.saturating_sub(h) / 2;
    let rect = Rect::new(x, y, w, h);

    frame.render_widget(Clear, rect);
    frame.render_widget(
        Block::default().style(Style::default().bg(pal.overlay_bg)),
        rect,
    );

    let title = Line::from(vec![
        Span::styled(
            " help ",
            Style::default().fg(pal.fg).add_modifier(Modifier::BOLD),
        ),
        Span::styled(" ? / esc close ", Style::default().fg(pal.muted)),
    ]);
    let mut block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(pal.muted))
        .padding(ratatui::widgets::Padding::horizontal(1))
        .title(title);

    if max_scroll > 0 {
        let start = scroll + 1;
        let end = (scroll + inner_h).min(total_lines);
        let indicator = format!(" {start}-{end} / {total_lines} · j/k scroll ");
        block = block.title_bottom(
            Line::from(Span::styled(indicator, Style::default().fg(pal.muted)))
                .alignment(Alignment::Right),
        );
    }

    let inner = block.inner(rect);
    frame.render_widget(block, rect);

    let visible: Vec<Line<'static>> = lines.into_iter().skip(scroll).take(inner_h).collect();
    frame.render_widget(Paragraph::new(visible), inner);
}

/// groups `KEYMAP_HELP` by scope while preserving first-seen scope order.
fn grouped_help() -> Vec<(&'static str, Vec<&'static KeyHelp>)> {
    let mut groups: Vec<(&'static str, Vec<&'static KeyHelp>)> = Vec::new();
    for entry in KEYMAP_HELP {
        match groups.iter_mut().find(|(scope, _)| *scope == entry.scope) {
            Some((_, rows)) => rows.push(entry),
            None => groups.push((entry.scope, vec![entry])),
        }
    }
    groups
}

fn scope_accent(scope: &str, pal: &Palette) -> Color {
    match scope {
        "global" => pal.ok,
        "preview" => pal.preview_accent,
        "timeline" => pal.timeline_accent,
        "settings" => pal.settings_accent,
        "mouse" => pal.reencode,
        _ => pal.fg,
    }
}

fn build_help_lines(
    groups: &[(&'static str, Vec<&'static KeyHelp>)],
    inner_w: usize,
    pal: &Palette,
) -> Vec<Line<'static>> {
    let max_key = groups
        .iter()
        .flat_map(|(_, rows)| rows.iter())
        .map(|e| e.key.chars().count())
        .max()
        .unwrap_or(0);

    let mut lines: Vec<Line<'static>> = Vec::new();
    for (gi, (scope, rows)) in groups.iter().enumerate() {
        if gi > 0 {
            lines.push(Line::raw(""));
        }
        let accent = scope_accent(scope, pal);
        let label = format!(" {} ", scope.to_ascii_lowercase());
        let fill = inner_w.saturating_sub(label.chars().count());
        lines.push(Line::from(vec![
            Span::styled(
                label,
                Style::default().fg(accent).add_modifier(Modifier::BOLD),
            ),
            Span::styled("─".repeat(fill), Style::default().fg(pal.border_idle)),
        ]));
        for entry in rows {
            let key_pad = max_key.saturating_sub(entry.key.chars().count());
            lines.push(Line::from(vec![
                Span::raw("  "),
                Span::styled(
                    format!("{}{}", entry.key, " ".repeat(key_pad)),
                    Style::default().fg(pal.fg),
                ),
                Span::raw("  "),
                Span::styled(entry.desc, Style::default().fg(pal.muted)),
            ]));
        }
    }
    lines
}

/// renders the complete render command in a wrapped, scrollable inspection sheet.
pub fn render_command(frame: &mut Frame<'_>, area: Rect, app: &mut App) {
    if area.width < 16 || area.height < 6 {
        return;
    }
    let pal = app.palette();
    let width = area.width.saturating_sub(4).clamp(12, 112);
    let height = area.height.saturating_sub(4).max(4).min(area.height);
    let rect = Rect::new(
        area.x + area.width.saturating_sub(width) / 2,
        area.y + area.height.saturating_sub(height) / 2,
        width,
        height,
    );
    frame.render_widget(Clear, rect);
    let title = Line::from(vec![
        Span::styled(" ffmpeg command ", Style::default().fg(pal.fg)),
        Span::styled(" y copy · esc/q/v close ", Style::default().fg(pal.muted)),
    ]);
    let mut block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(pal.muted))
        .style(Style::default().bg(pal.overlay_bg))
        .padding(ratatui::widgets::Padding::horizontal(1))
        .title(title);
    let inner = block.inner(rect);

    let lines = wrap_command_text(&app.command_text(), inner.width);
    let line_count = lines.len();
    app.command_max_scroll = line_count.saturating_sub(inner.height as usize);
    app.command_scroll = app.command_scroll.min(app.command_max_scroll);
    let start = app.command_scroll;
    let end = (start + inner.height as usize).min(line_count);
    let visible = lines
        .into_iter()
        .skip(start)
        .take(inner.height as usize)
        .collect::<Vec<_>>();
    if app.command_max_scroll > 0 {
        let indicator = format!(" {}-{} / {} · j/k scroll ", start + 1, end, line_count);
        block = block.title_bottom(
            Line::from(Span::styled(indicator, Style::default().fg(pal.muted)))
                .alignment(Alignment::Right),
        );
    }
    frame.render_widget(block, rect);
    frame.render_widget(
        Paragraph::new(visible).style(Style::default().fg(pal.fg)),
        inner,
    );
}

fn wrap_command_text(text: &str, width: u16) -> Vec<Line<'static>> {
    let width = usize::from(width.max(1));
    let mut lines = Vec::new();
    let mut current = String::new();
    let mut current_width = 0;
    for ch in text.chars() {
        if ch == '\n' {
            lines.push(Line::from(current));
            current = String::new();
            current_width = 0;
            continue;
        }
        let symbol = ch.to_string();
        let char_width = Span::raw(&symbol).width();
        if current_width + char_width > width && !current.is_empty() {
            lines.push(Line::from(std::mem::take(&mut current)));
            current_width = 0;
        }
        current.push(ch);
        current_width += char_width;
    }
    if !current.is_empty() || lines.is_empty() {
        lines.push(Line::from(current));
    }
    lines
}

/// renders the stderr tail from the most recent failed render.
pub fn render_stderr(frame: &mut Frame<'_>, area: Rect, app: &App) {
    let Some(RenderOutcome::Failed { stderr_tail, .. }) = &app.render_outcome else {
        return;
    };
    let pal = app.palette();
    let w = area.width.saturating_sub(4).min(90);
    let h = area.height.saturating_sub(4).min(24);
    let x = area.x + area.width.saturating_sub(w) / 2;
    let y = area.y + area.height.saturating_sub(h) / 2;
    let rect = Rect::new(x, y, w, h);

    frame.render_widget(Clear, rect);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(pal.error))
        .style(Style::default().bg(pal.overlay_bg))
        .title(Span::styled(
            " stderr tail  esc close ",
            Style::default().fg(pal.error),
        ));

    let inner = block.inner(rect);
    frame.render_widget(block, rect);

    let lines: Vec<Line<'static>> = stderr_tail
        .iter()
        .map(|l| Line::from(Span::styled(l.clone(), Style::default().fg(pal.muted))))
        .collect();
    frame.render_widget(Paragraph::new(lines), inner);
}
