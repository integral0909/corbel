//! Tests against the bundled DejaVu fonts.

use corbel_text::{classify_family, FontSet, Generic};

#[test]
fn parses_all_bundled_faces() {
    let fs = FontSet::shared();
    for i in 0..6u8 {
        let f = fs.face(i);
        assert_eq!(f.units_per_em, 2048, "{}", FontSet::face_name(i));
        assert!(f.num_glyphs > 2000);
        assert!(f.ascender > 0 && f.descender < 0);
    }
}

#[test]
fn cmap_lookup() {
    let f = FontSet::shared().face(0);
    let a = f.glyph_index('A').unwrap();
    let b = f.glyph_index('B').unwrap();
    assert_ne!(a, b);
    assert!(f.glyph_index('\u{00E9}').is_some());
    assert!(f.glyph_index('\u{2014}').is_some());
    assert!(f.glyph_index('\u{10FFFF}').is_none());
}

#[test]
fn advances_and_kerning() {
    let fs = FontSet::shared();
    let f = fs.face(0);
    let m = f.glyph_index('m').unwrap();
    let i = f.glyph_index('i').unwrap();
    assert!(f.advance(m) > f.advance(i));
    assert!(f.has_kerning());
    let a = f.glyph_index('A').unwrap();
    let v = f.glyph_index('V').unwrap();
    assert!(f.kerning(a, v) < 0, "AV should kern tighter");
    let face = fs.select(&["sans-serif".into()], false, false);
    let av = fs.measure(face, 20.0, "AV", 0.0, 0.0);
    let sum = fs.measure(face, 20.0, "A", 0.0, 0.0) + fs.measure(face, 20.0, "V", 0.0, 0.0);
    assert!(av < sum);
}

#[test]
fn monospace_has_equal_advances() {
    let fs = FontSet::shared();
    let face = fs.select(&["monospace".into()], false, false);
    let a = fs.measure(face, 16.0, "iiii", 0.0, 0.0);
    let b = fs.measure(face, 16.0, "MMMM", 0.0, 0.0);
    assert!((a - b).abs() < 0.01);
}

#[test]
fn outlines_have_contours_and_bbox() {
    let f = FontSet::shared().face(0);
    let o = f.outline(f.glyph_index('O').unwrap()).unwrap();
    let closes = o
        .segments
        .iter()
        .filter(|s| matches!(s, corbel_text::Segment::Close))
        .count();
    assert_eq!(closes, 2, "O has an outer and an inner contour");
    assert!(o.x_max > o.x_min && o.y_max > o.y_min);
    let space = f.outline(f.glyph_index(' ').unwrap()).unwrap();
    assert!(space.segments.is_empty());
}

#[test]
fn composite_glyph_outline() {
    // Accented letters are composite glyphs in DejaVu.
    let f = FontSet::shared().face(0);
    let e = f.outline(f.glyph_index('e').unwrap()).unwrap();
    let e_acute = f.outline(f.glyph_index('\u{E9}').unwrap()).unwrap();
    assert!(e_acute.segments.len() > e.segments.len());
    assert!(e_acute.y_max > e.y_max);
}

#[test]
fn glyph_bitmaps_are_cached_and_antialiased() {
    let fs = FontSet::shared();
    let face = fs.select(&["sans-serif".into()], false, false);
    let g = fs.face(0).glyph_index('o').unwrap();
    let b1 = fs.glyph_bitmap(face, g, 24.0, 0.0).unwrap();
    let b2 = fs.glyph_bitmap(face, g, 24.0, 0.0).unwrap();
    assert!(std::sync::Arc::ptr_eq(&b1, &b2));
    assert!(b1.coverage.contains(&255));
    assert!(b1.coverage.iter().any(|&c| c > 0 && c < 255));
    // The 'o' has a hole in the middle.
    let mid = (b1.height / 2) * b1.width + b1.width / 2;
    assert_eq!(b1.coverage[mid], 0);
    // Glyph top is above the baseline.
    assert!(b1.top < 0);
}

#[test]
fn synthetic_bold_is_wider() {
    let fs = FontSet::shared();
    let serif = fs.select(&["serif".into()], false, false);
    let serif_bold = fs.select(&["serif".into()], true, false);
    assert!(serif_bold.synth_bold);
    let g = fs.face(serif.face).glyph_index('l').unwrap();
    let ink = |b: &corbel_text::GlyphBitmap| b.coverage.iter().map(|&c| c as u32).sum::<u32>();
    let a = fs.glyph_bitmap(serif, g, 30.0, 0.0).unwrap();
    let b = fs.glyph_bitmap(serif_bold, g, 30.0, 0.0).unwrap();
    assert!(ink(&b) > ink(&a));
}

#[test]
fn family_classification() {
    assert_eq!(classify_family("Helvetica Neue"), Some(Generic::SansSerif));
    assert_eq!(classify_family("Georgia"), Some(Generic::Serif));
    assert_eq!(classify_family("\"Fira Code\""), Some(Generic::Monospace));
    assert_eq!(classify_family("monospace"), Some(Generic::Monospace));
    assert_eq!(classify_family("Wingdings"), None);
    let fs = FontSet::shared();
    let c = fs.select(&["Wingdings".into(), "serif".into()], true, true);
    assert_eq!(c.face, 5);
    let c = fs.select(&["Arial".into()], true, true);
    assert_eq!(c.face, 3);
}

#[test]
fn metrics_are_scaled() {
    let fs = FontSet::shared();
    let face = fs.select(&["sans-serif".into()], false, false);
    let m = fs.metrics(face, 20.48);
    assert!((m.ascent - 19.01).abs() < 0.05);
    assert!((m.descent - 4.83).abs() < 0.05);
    assert!(m.x_height > 5.0 && m.x_height < m.cap_height);
}

#[test]
fn missing_glyph_falls_back() {
    let fs = FontSet::shared();
    let mono = fs.select(&["monospace".into()], false, false);
    // U+2665 (heart) exists in DejaVu Sans; check shaping does not panic and gives width.
    let w = fs.measure(mono, 16.0, "\u{2665}\u{1F600}", 0.0, 0.0);
    assert!(w > 0.0);
}
