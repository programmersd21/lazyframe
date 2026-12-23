// preview pane: centered aspect-ratio-fitted video frame with anchored info line directly beneath.

use ratatui::Frame;
use ratatui::layout::{Alignment, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Paragraph};
use ratatui_image::{Resize, StatefulImage};

use crate::action::Focus;
use crate::app::App;
use crate::media::preview::preview_pixel_width;
use crate::timecode::format_precise;

/// renders pane 1 (`1 preview`).
pub fn render(frame: &mut Frame<'_>, area: Rect, app: &mut App) {
    let pal = app.palette();
    let focused = app.focus == Focus::Preview;
    let border_color = if focused {
        pal.preview_accent
    } else {
        pal.border_idle
    };
    let mut bottom_spans = vec![
        Span::raw(" "),
        Span::styled(format_precise(app.playhead), Style::default().fg(pal.fg)),
    ];
    if app.playing {
        bottom_spans.push(Span::styled(" · ", Style::default().fg(pal.muted)));
        bottom_spans.push(Span::styled("playing", Style::default().fg(pal.ok)));
    }
    if !app.keyframes_ready && !app.meta.is_audio_only() {
        bottom_spans.push(Span::styled(" · kf ...", Style::default().fg(pal.muted)));
    } else if app
        .keyframes
        .iter()
        .any(|k| (*k - app.playhead).abs() < 0.05)
    {
        bottom_spans.push(Span::styled(" · ", Style::default().fg(pal.muted)));
        bottom_spans.push(Span::styled("kf", Style::default().fg(pal.ok)));
    }
    if let (Some(acodec), Some(rate)) = (app.meta.audio_codec.as_deref(), app.meta.sample_rate) {
        bottom_spans.push(Span::styled(
            format!(" · {acodec} {}khz", rate / 1000),
            Style::default().fg(pal.muted),
        ));
    }
    let audio_tracks = app
        .meta
        .streams
        .iter()
        .filter(|stream| stream.kind == "audio")
        .count();
    let subtitle_tracks = app
        .meta
        .streams
        .iter()
        .filter(|stream| stream.kind == "subtitle")
        .count();
    if audio_tracks > 1 || subtitle_tracks > 0 {
        bottom_spans.push(Span::styled(
            format!(" · tracks a:{audio_tracks} s:{subtitle_tracks}"),
            Style::default().fg(pal.muted),
        ));
    }
    if app.settings.rotation != crate::ffmpeg::plan::Rotation::None
        || app.settings.flip != crate::ffmpeg::plan::Flip::None
    {
        bottom_spans.push(Span::styled(
            format!(
                " · rot {} flip {}",
                app.settings.rotation.label(),
                app.settings.flip.label()
            ),
            Style::default().fg(pal.preview_accent),
        ));
    }
    if let Some(c) = app.settings.crop {
        bottom_spans.push(Span::styled(
            format!(
                " · crop {}x{}+{}+{} {}",
                c.w,
                c.h,
                c.x,
                c.y,
                app.aspect.label()
            ),
            Style::default().fg(pal.preview_accent),
        ));
    }
    bottom_spans.push(Span::raw(" "));

    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .padding(ratatui::widgets::Padding::horizontal(2))
        .style(Style::default().bg(pal.bg))
        .border_style(Style::default().fg(border_color))
        .title(Span::styled(
            " 1 preview ",
            Style::default().fg(if focused {
                pal.preview_accent
            } else {
                pal.muted
            }),
        ))
        .title_bottom(Line::from(bottom_spans).alignment(Alignment::Center));

    let inner = block.inner(area);
    frame.render_widget(block, area);

    if inner.height == 0 || inner.width == 0 {
        return;
    }

    let max_area = inner;

    let (disp_w, disp_h) =
        crate::ffmpeg::plan::transformed_dimensions(&app.meta, app.settings.rotation);
    let (fit_rect, fw) = if let Some(picker) = app.picker.as_ref() {
        let fs = picker.font_size();
        let fw = fs.width.max(6);
        let fh = fs.height.max(12);
        let fitted = fit_aspect_rect(max_area, disp_w, disp_h, fw, fh);
        (fitted, fw)
    } else {
        (max_area, 8)
    };

    if app.meta.is_audio_only() {
        let mid_y = inner.y + inner.height / 2;
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                "audio only input",
                Style::default().fg(pal.muted),
            )))
            .alignment(Alignment::Center),
            Rect::new(inner.x, mid_y, inner.width, 1),
        );
    } else if max_area.width < 20 || max_area.height < 6 {
        let mid_y = inner.y + inner.height / 2;
        let meta_line = format!(
            "{}x{} · {:.1}fps",
            app.meta.width, app.meta.height, app.meta.fps
        );
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                meta_line,
                Style::default().fg(pal.muted),
            )))
            .alignment(Alignment::Center),
            Rect::new(inner.x, mid_y, inner.width, 1),
        );
    } else if app.picker.is_some() {
        let desired_px_w = preview_pixel_width(fit_rect.width, fw);
        app.set_preview_px_width(desired_px_w);
        if let Some(state) = app.image_state.as_mut() {
            // render into the one fitted rect on every frame. Using the protocol's
            // own size here made the image jump when paused and playback frames
            // had even-pixel rounding differences.
            let img = StatefulImage::default().resize(Resize::Scale(None));
            frame.render_stateful_widget(img, fit_rect, state);
        } else if app.preview_worker.is_some() {
            let mid_y = max_area.y + max_area.height / 2;
            frame.render_widget(
                Paragraph::new(Line::from(Span::styled(
                    "loading",
                    Style::default().fg(pal.muted),
                )))
                .alignment(Alignment::Center),
                Rect::new(max_area.x, mid_y, max_area.width, 1),
            );
        }
    } else {
        let mid_y = max_area.y + max_area.height / 2;
        let meta_line = format!(
            "preview disabled · {}x{} · {:.1}fps",
            app.meta.width, app.meta.height, app.meta.fps
        );
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                meta_line,
                Style::default().fg(pal.muted),
            )))
            .alignment(Alignment::Center),
            Rect::new(max_area.x, mid_y, max_area.width, 1),
        );
    }
}

fn fit_aspect_rect(area: Rect, src_w: u32, src_h: u32, font_w: u16, font_h: u16) -> Rect {
    if src_w == 0 || src_h == 0 || area.width == 0 || area.height == 0 {
        return area;
    }
    let src_ratio = src_w as f64 / src_h as f64;
    let max_px_w = area.width as f64 * font_w as f64;
    let max_px_h = area.height as f64 * font_h as f64;

    let (px_w, px_h) = if max_px_w / max_px_h > src_ratio {
        (max_px_h * src_ratio, max_px_h)
    } else {
        (max_px_w, max_px_w / src_ratio)
    };

    let cells_w = ((px_w / font_w as f64).round() as u16).clamp(1, area.width);
    let cells_h = ((px_h / font_h as f64).round() as u16).clamp(1, area.height);
    let x = area.x + area.width.saturating_sub(cells_w) / 2;
    let y = area.y + area.height.saturating_sub(cells_h) / 2;
    Rect::new(x, y, cells_w, cells_h)
}
