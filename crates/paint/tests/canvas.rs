//! Rasterizer and blending tests.

use corbel_css::Color;
use corbel_paint::canvas::{Canvas, Mask, RectF};

fn px(c: &Canvas, x: usize, y: usize) -> [u8; 4] {
    let rgba = c.to_rgba8();
    let i = (y * c.width + x) * 4;
    [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]
}

#[test]
fn fill_rect_covers_pixels_and_antialiases_edges() {
    let mut c = Canvas::new(10, 10, Color::WHITE);
    c.fill_rect(RectF::new(2.0, 2.0, 4.5, 3.0), Color::BLACK);
    assert_eq!(px(&c, 3, 3), [0, 0, 0, 255]);
    assert_eq!(px(&c, 1, 3), [255, 255, 255, 255]);
    // Half-covered column at x = 6.
    let edge = px(&c, 6, 3)[0];
    assert!((120..=135).contains(&edge), "{edge}");
}

#[test]
fn alpha_blending_is_source_over() {
    let mut c = Canvas::new(2, 2, Color::WHITE);
    c.fill_rect(RectF::new(0.0, 0.0, 2.0, 2.0), Color::rgba(255, 0, 0, 128));
    let p = px(&c, 0, 0);
    assert_eq!(p[0], 255);
    assert!((126..=128).contains(&p[1]));
    assert_eq!(p[3], 255);
}

#[test]
fn clip_limits_drawing() {
    let mut c = Canvas::new(10, 10, Color::WHITE);
    c.push_clip(RectF::new(0.0, 0.0, 5.0, 10.0));
    c.fill_rect(RectF::new(0.0, 0.0, 10.0, 10.0), Color::BLACK);
    c.pop_clip();
    assert_eq!(px(&c, 4, 4)[0], 0);
    assert_eq!(px(&c, 5, 4)[0], 255);
}

#[test]
fn layers_apply_opacity_once() {
    let mut c = Canvas::new(4, 4, Color::WHITE);
    c.push_layer(0.5);
    c.fill_rect(RectF::new(0.0, 0.0, 4.0, 4.0), Color::BLACK);
    c.fill_rect(RectF::new(0.0, 0.0, 4.0, 4.0), Color::BLACK);
    c.pop_layer();
    let v = px(&c, 1, 1)[0];
    assert!((126..=129).contains(&v), "{v}");
}

#[test]
fn rounded_rect_corners_are_empty() {
    let mut c = Canvas::new(20, 20, Color::WHITE);
    c.fill_rrect(RectF::new(0.0, 0.0, 20.0, 20.0), [8.0; 4], Color::BLACK);
    assert_eq!(px(&c, 0, 0)[0], 255);
    assert_eq!(px(&c, 10, 10)[0], 0);
    assert_eq!(px(&c, 10, 0)[0], 0);
}

#[test]
fn blur_spreads_and_keeps_mass() {
    let mut m = Mask::from_polygons(
        RectF::new(0.0, 0.0, 40.0, 40.0),
        &[vec![
            corbel_text::Vec2::new(15.0, 15.0),
            corbel_text::Vec2::new(25.0, 15.0),
            corbel_text::Vec2::new(25.0, 25.0),
            corbel_text::Vec2::new(15.0, 25.0),
        ]],
    );
    let before: f32 = m.data.iter().sum();
    m.blur(3.0);
    let after: f32 = m.data.iter().sum();
    assert!((before - after).abs() / before < 0.02);
    assert!(m.at(12, 20) > 0.05);
    assert!(m.at(20, 20) < 1.0);
}

#[test]
fn draw_image_scales_with_bilinear_filtering() {
    let mut c = Canvas::new(4, 1, Color::WHITE);
    // 2x1 image: black then white, drawn 4 px wide.
    let img = [0, 0, 0, 255, 255, 255, 255, 255];
    c.draw_image(&img, 2, 1, RectF::new(0.0, 0.0, 4.0, 1.0), None, 1.0);
    let row: Vec<u8> = (0..4).map(|x| px(&c, x, 0)[0]).collect();
    assert_eq!(row[0], 0);
    assert_eq!(row[3], 255);
    assert!(row[1] > 0 && row[1] < row[2]);
}
