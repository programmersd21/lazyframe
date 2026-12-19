// 3-stop rgb gradient helper used only for timeline span, target size bar, and render bar.

use ratatui::style::Color;

/// interpolates across 3 palette gradient stops for `t` in 0.0..=1.0.
pub fn sample_gradient(stops: [Color; 3], t: f64) -> Color {
    let clamped = t.clamp(0.0, 1.0);
    if clamped < 0.5 {
        lerp_color(stops[0], stops[1], clamped * 2.0)
    } else {
        lerp_color(stops[1], stops[2], (clamped - 0.5) * 2.0)
    }
}

fn lerp_color(a: Color, b: Color, t: f64) -> Color {
    match (a, b) {
        (Color::Rgb(r1, g1, b1), Color::Rgb(r2, g2, b2)) => {
            let r = (r1 as f64 + (r2 as f64 - r1 as f64) * t).round() as u8;
            let g = (g1 as f64 + (g2 as f64 - g1 as f64) * t).round() as u8;
            let bl = (b1 as f64 + (b2 as f64 - b1 as f64) * t).round() as u8;
            Color::Rgb(r, g, bl)
        }
        // non-truecolor terminal theme steps cleanly instead of interpolating.
        _ => {
            if t < 0.5 {
                a
            } else {
                b
            }
        }
    }
}
