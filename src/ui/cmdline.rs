// cmd row (live ffmpeg command, progress bar, or outcome) and focus-aware hint row.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use crate::action::Focus;
use crate::app::{App, Prompt, RenderOutcome};
use crate::ffmpeg::quote::quote_arg;
use crate::timecode::format_short;
use crate::ui::gradient::sample_gradient;

/// renders the live command / progress / done / error row.
pub fn render_cmd(frame: &mut Frame<'_>, area: Rect, app: &App) {
    let pal = app.palette();

    if let Some(prog) = &app.render_progress {
        let bar_w: usize = 24;
        let filled = (prog.fraction.clamp(0.0, 1.0) * bar_w as f64).round() as usize;
        let mut spans = vec![Span::raw(" [")];
        for i in 0..bar_w {
            if i < filled {
                let t = i as f64 / (bar_w.max(1) as f64);
                spans.push(Span::styled(
                    "=",
                    Style::default().fg(sample_gradient(pal.gradient, t)),
                ));
            } else {
                spans.push(Span::styled("-", Style::default().fg(pal.muted)));
            }
        }
        let pct = (prog.fraction.clamp(0.0, 1.0) * 100.0).round() as u32;
        spans.push(Span::raw(format!("]  {pct}%")));
        if let Some(sp) = &prog.speed {
            spans.push(Span::styled(
                format!("  {sp}"),
                Style::default().fg(pal.muted),
            ));
        }
        if let Some(fps) = &prog.fps {
            spans.push(Span::styled(
                format!("  {fps}fps"),
                Style::default().fg(pal.muted),
            ));
        }
        if let Some(sz) = prog.size_bytes {
            let mb = sz as f64 / (1024.0 * 1024.0);
            spans.push(Span::styled(
                format!("  {mb:.1}mb"),
                Style::default().fg(pal.muted),
            ));
        }
        if let Some(eta) = prog.eta_secs {
            spans.push(Span::styled(
                format!("  eta {}", format_short(eta as f64)),
                Style::default().fg(pal.muted),
            ));
        }
        if prog.passes > 1 {
            spans.push(Span::styled(
                format!("  pass {}/{}", prog.pass, prog.passes),
                Style::default().fg(pal.muted),
            ));
        }
        let right = " x cancel ";
        let used: usize = spans.iter().map(|s| s.content.len()).sum();
        let pad = (area.width as usize).saturating_sub(used + right.len());
        spans.push(Span::raw(" ".repeat(pad)));
        spans.push(Span::styled(right, Style::default().fg(pal.error)));
        frame.render_widget(Paragraph::new(Line::from(spans)), area);
        return;
    }

    if let Some(outcome) = &app.render_outcome {
        match outcome {
            RenderOutcome::Done {
                filename,
                size_bytes,
                ..
            } => {
                let mb = *size_bytes as f64 / (1024.0 * 1024.0);
                let line = Line::from(Span::styled(
                    format!(" done  {filename}  {mb:.1}mb"),
                    Style::default().fg(pal.ok),
                ));
                frame.render_widget(Paragraph::new(line), area);
                return;
            }
            RenderOutcome::Failed { reason, .. } => {
                let line = Line::from(Span::styled(
                    format!(" failed: {reason}  (? stderr)"),
                    Style::default().fg(pal.error),
                ));
                frame.render_widget(Paragraph::new(line), area);
                return;
            }
        }
    }

    if let Err(err) = &app.plan {
        let line = Line::from(Span::styled(
            format!(" {err}"),
            Style::default().fg(pal.error),
        ));
        frame.render_widget(Paragraph::new(line), area);
        return;
    }

    let is_two_pass = app.commands.len() > 1;
    let right_tag = if is_two_pass { " 2-pass " } else { "" };
    let prefix = Span::raw(" $ ").width();
    let token_width = (area.width as usize).saturating_sub(prefix + Span::raw(right_tag).width());
    let full_command_width = app
        .commands
        .last()
        .map(|cmd| {
            cmd.argv
                .iter()
                .enumerate()
                .map(|(idx, token)| {
                    let quoted = quote_arg(token);
                    let piece = if idx == 0 {
                        quoted
                    } else {
                        format!(" {quoted}")
                    };
                    Span::raw(piece).width()
                })
                .sum::<usize>()
        })
        .unwrap_or(0);
    let truncated = full_command_width > token_width;
    let mut remaining = token_width.saturating_sub(if truncated { 3 } else { 0 });
    let mut spans = vec![Span::styled(" $ ", Style::default().fg(pal.muted))];
    if let Some(cmd) = app.commands.last() {
        'tokens: for (idx, tok) in cmd.argv.iter().enumerate() {
            let quoted = quote_arg(tok);
            let piece = if idx == 0 {
                quoted
            } else {
                format!(" {quoted}")
            };
            let style = if app.flashed_tokens.contains(&idx) {
                Style::default().fg(pal.flag_flash)
            } else if idx == 0 {
                Style::default()
                    .fg(pal.settings_accent)
                    .add_modifier(ratatui::style::Modifier::BOLD)
            } else if tok.starts_with('-') {
                Style::default().fg(pal.preview_accent)
            } else {
                Style::default().fg(pal.fg)
            };
            for ch in piece.chars() {
                let ch = ch.to_string();
                let width = Span::raw(&ch).width();
                if width > remaining {
                    break 'tokens;
                }
                remaining -= width;
                spans.push(Span::styled(ch, style));
            }
        }
    }

    let used: usize = spans.iter().map(Span::width).sum();
    if truncated {
        spans.push(Span::styled("...", Style::default().fg(pal.muted)));
    }
    if !right_tag.is_empty() {
        let pad = (area.width as usize)
            .saturating_sub(used + if truncated { 3 } else { 0 } + Span::raw(right_tag).width());
        spans.push(Span::raw(" ".repeat(pad)));
        spans.push(Span::styled(right_tag, Style::default().fg(pal.muted)));
    }

    frame.render_widget(Paragraph::new(Line::from(spans)), area);
}

/// renders the bottom hint row, overridden by active prompts or toasts.
pub fn render_hint(frame: &mut Frame<'_>, area: Rect, app: &App) {
    let pal = app.palette();

    if let Some(prompt) = &app.prompt {
        let msg = match prompt {
            Prompt::Overwrite(paths) => {
                let name = paths
                    .first()
                    .and_then(|p| p.file_name())
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "file".into());
                if paths.len() > 1 {
                    format!(" overwrite {name} +{} more? y/n", paths.len() - 1)
                } else {
                    format!(" overwrite {name}? y/n")
                }
            }
            Prompt::QuitDuringRender => " render running, quit? y/n".into(),
        };
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                msg,
                Style::default().fg(pal.reencode),
            ))),
            area,
        );
        return;
    }

    if let Some(toast) = &app.toast {
        let color = if toast.is_error { pal.error } else { pal.ok };
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                format!(" {}", toast.text),
                Style::default().fg(color),
            ))),
            area,
        );
        return;
    }

    let text = match app.focus {
        Focus::Preview => {
            if app.settings.crop.is_some() {
                " 1/2/3 pane · hjkl pan · HJKL resize · r aspect · c crop · v inspect · enter run · ? help"
            } else {
                " 1/2/3 pane · h/l scrub · p play · i/o trim · c crop · v inspect · enter run · ? help"
            }
        }
        Focus::Settings => {
            " 1/2/3 pane · j/k row · h/l value · n type · d size · e/a/f tab · v inspect · enter run · ? help"
        }
        Focus::Timeline => {
            if app.settings.segments.is_empty() {
                " 1/2/3 pane · h/l scrub · i/o trim · a add seg · f filmstrip · v inspect · enter run · ? help"
            } else {
                " 1/2/3 pane · a/A add/update seg · ,/. pick · X remove · C concat · f filmstrip · ? help"
            }
        }
    };

    frame.render_widget(
        Paragraph::new(Line::from(Span::styled(
            text,
            Style::default().fg(pal.muted),
        ))),
        area,
    );
}
