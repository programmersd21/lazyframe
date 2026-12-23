// layout geometry for lazyframe: no outer frame, no spacer rows, merged 1-cell rounded borders.

use ratatui::layout::Rect;

/// minimum terminal dimensions required to draw the three-pane workspace.
pub const MIN_WIDTH: u16 = 80;
/// minimum terminal height required to draw the three-pane workspace.
pub const MIN_HEIGHT: u16 = 24;

/// computed rectangles for every row and pane in the frame.
#[derive(Debug, Clone, Copy)]
pub struct PaneLayout {
    pub title: Rect,
    pub preview: Rect,
    pub timeline: Rect,
    pub settings: Rect,
    pub cmd: Option<Rect>,
    pub hint: Rect,
}

/// splits `area` into title, workspace (with outer Margin(2, 1) and 1-cell gaps), optional cmd, and hint.
/// the filmstrip strip needs two extra timeline rows; preview gives up the space.
pub fn compute_layout(area: Rect, show_cmd: bool, filmstrip: bool) -> Option<PaneLayout> {
    if area.width < MIN_WIDTH || area.height < MIN_HEIGHT {
        return None;
    }
    let root = area.inner(ratatui::layout::Margin::new(2, 1));
    let title = Rect::new(root.x, root.y, root.width, 1);
    let hint = Rect::new(root.x, root.y + root.height - 1, root.width, 1);
    let (cmd, footer_rows) = if show_cmd {
        // 1-line vertical buffer above cmd, 1 cmd row, 1 hint row.
        (
            Some(Rect::new(root.x, root.y + root.height - 2, root.width, 1)),
            3,
        )
    } else {
        (None, 1)
    };

    let ws_y = root.y + 1;
    let ws_h = root.height.saturating_sub(1 + footer_rows);

    let right_w: u16 = 34;
    let left_w = root.width.saturating_sub(right_w + 1);
    let right_x = root.x + left_w + 1;

    let timeline_h: u16 = if filmstrip { 7 } else { 5 };
    let preview_h = ws_h.saturating_sub(timeline_h + 1);
    let timeline_y = ws_y + preview_h + 1;

    Some(PaneLayout {
        title,
        preview: Rect::new(root.x, ws_y, left_w, preview_h),
        timeline: Rect::new(root.x, timeline_y, left_w, timeline_h),
        settings: Rect::new(right_x, ws_y, right_w, ws_h),
        cmd,
        hint,
    })
}
