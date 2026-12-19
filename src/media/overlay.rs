// crop overlay painter for preview frames.
// i paint directly on a clone of the cached frame so panning never refetches from ffmpeg,
// and i never draw ugly ascii boxes over a video frame.

use image::{DynamicImage, GenericImageView, Rgba};

use crate::ffmpeg::plan::CropBox;

/// darkens pixels outside `crop` by 55% and draws a 1px accent border around it.
pub fn apply_crop_overlay(
    src: &DynamicImage,
    crop: CropBox,
    src_w: u32,
    src_h: u32,
    accent: (u8, u8, u8),
) -> DynamicImage {
    let (img_w, img_h) = src.dimensions();
    if img_w == 0 || img_h == 0 || src_w == 0 || src_h == 0 {
        return src.clone();
    }

    let sx = img_w as f64 / src_w as f64;
    let sy = img_h as f64 / src_h as f64;

    let x0 = ((crop.x as f64 * sx).round() as u32).min(img_w.saturating_sub(1));
    let y0 = ((crop.y as f64 * sy).round() as u32).min(img_h.saturating_sub(1));
    let x1 = (((crop.x + crop.w) as f64 * sx).round() as u32).min(img_w.saturating_sub(1));
    let y1 = (((crop.y + crop.h) as f64 * sy).round() as u32).min(img_h.saturating_sub(1));

    let mut rgba = src.to_rgba8();
    let border = Rgba([accent.0, accent.1, accent.2, 255]);

    for y in 0..img_h {
        for x in 0..img_w {
            let inside = x >= x0 && x <= x1 && y >= y0 && y <= y1;
            let on_edge = inside && (x == x0 || x == x1 || y == y0 || y == y1);
            if on_edge {
                rgba.put_pixel(x, y, border);
            } else if !inside {
                let p = rgba.get_pixel(x, y);
                // keep 45% brightness (55% dimmed) outside the crop box.
                rgba.put_pixel(
                    x,
                    y,
                    Rgba([
                        ((p[0] as f32) * 0.45) as u8,
                        ((p[1] as f32) * 0.45) as u8,
                        ((p[2] as f32) * 0.45) as u8,
                        p[3],
                    ]),
                );
            }
        }
    }

    DynamicImage::ImageRgba8(rgba)
}
