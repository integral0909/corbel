//! Painting for corbel: a display list built from the fragment tree, a
//! software rasterizer with anti-aliasing and alpha blending, and the PNG
//! and DEFLATE codecs.

pub mod canvas;
pub mod deflate;
pub mod display;
pub mod png;

pub use canvas::{Canvas, RectF};
pub use display::{build_display_list, canvas_background, render, Item};

use corbel_layout::Fragment;

/// Paints a fragment tree into an RGBA image of the given size.
pub fn paint(
    root: &Fragment,
    width: usize,
    height: usize,
    loader: &display::UrlLoader,
) -> png::Image {
    let (bg, _) = canvas_background(root);
    // The canvas itself is opaque white underneath any root background.
    let mut canvas = Canvas::new(width, height, corbel_css::Color::WHITE);
    canvas.fill_rect(RectF::new(0.0, 0.0, width as f32, height as f32), bg);
    let items = build_display_list(root, loader);
    render(&items, &mut canvas);
    png::Image {
        width: width as u32,
        height: height as u32,
        rgba: canvas.to_rgba8(),
    }
}
