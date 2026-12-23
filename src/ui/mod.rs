// top-level ui draw entry point. renders the entire frame with merged rounded borders.

pub mod cmdline;
pub mod gradient;
pub mod layout;
pub mod overlays;
pub mod preview_pane;
pub mod settings_pane;
pub mod timeline_pane;
pub mod title;

use ratatui::Frame;
use ratatui::layout::{Alignment, Rect};
use ratatui::style::Style;
use ratatui::widgets::{Block, Paragraph};

use crate::app::App;
use crate::ui::layout::compute_layout;

/// draws one complete frame of lazyframe into `frame`.
pub fn draw(frame: &mut Frame<'_>, app: &mut App) {
    let area = frame.area();
    let pal = app.palette();

    // paint canvas background on every cell in the frame buffer.
    frame
        .buffer_mut()
        .set_style(area, Style::default().bg(pal.bg));
    frame.render_widget(Block::default().style(Style::default().bg(pal.bg)), area);

    let show_cmd = app.show_cmd
        || app.render_progress.is_some()
        || app.render_outcome.is_some()
        || app.plan.is_err();
    let Some(layout) = compute_layout(area, show_cmd, app.filmstrip_enabled) else {
        let mid_y = area.y + area.height / 2;
        let msg_area = Rect::new(area.x, mid_y, area.width, 1);
        let msg = Paragraph::new("terminal too small, need 80x24")
            .alignment(Alignment::Center)
            .style(Style::default().fg(pal.muted));
        frame.render_widget(msg, msg_area);
        return;
    };

    app.last_layout = Some(layout);

    title::render(frame, layout.title, app);
    // draw inactive panes first so the focused pane cleanly owns shared border junctions.
    match app.focus {
        crate::action::Focus::Preview => {
            settings_pane::render(frame, layout.settings, app);
            timeline_pane::render(frame, layout.timeline, app);
            preview_pane::render(frame, layout.preview, app);
        }
        crate::action::Focus::Settings => {
            preview_pane::render(frame, layout.preview, app);
            timeline_pane::render(frame, layout.timeline, app);
            settings_pane::render(frame, layout.settings, app);
        }
        crate::action::Focus::Timeline => {
            preview_pane::render(frame, layout.preview, app);
            settings_pane::render(frame, layout.settings, app);
            timeline_pane::render(frame, layout.timeline, app);
        }
    }
    if let Some(cmd_rect) = layout.cmd {
        cmdline::render_cmd(frame, cmd_rect, app);
    }
    cmdline::render_hint(frame, layout.hint, app);

    if app.profile_picker_open {
        overlays::render_profile_picker(frame, area, app);
    } else if app.command_open {
        overlays::render_command(frame, area, app);
    } else if app.help_open {
        overlays::render_help(frame, area, app);
    } else if app.show_stderr {
        overlays::render_stderr(frame, area, app);
    }

    let elapsed = app.last_frame_at.elapsed();
    app.last_frame_at = std::time::Instant::now();
    app.effects
        .process_effects(elapsed.into(), frame.buffer_mut(), area);
}
