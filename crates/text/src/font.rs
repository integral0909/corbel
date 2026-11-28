//! The bundled font set: face selection, text shaping (advances and
//! kerning only), metrics and a glyph bitmap cache.

use crate::raster::{Rasterizer, Vec2};
use crate::ttf::{Font, Segment};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

static SANS: &[u8] = include_bytes!("../../../fonts/DejaVuSans.ttf");
static SANS_BOLD: &[u8] = include_bytes!("../../../fonts/DejaVuSans-Bold.ttf");
static SANS_OBLIQUE: &[u8] = include_bytes!("../../../fonts/DejaVuSans-Oblique.ttf");
static SANS_BOLD_OBLIQUE: &[u8] = include_bytes!("../../../fonts/DejaVuSans-BoldOblique.ttf");
static MONO: &[u8] = include_bytes!("../../../fonts/DejaVuSansMono.ttf");
static SERIF: &[u8] = include_bytes!("../../../fonts/DejaVuSerif.ttf");

/// Generic family a font-family list resolves to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Generic {
    SansSerif,
    Serif,
    Monospace,
}

/// A concrete face plus synthetic styling.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FaceChoice {
    pub face: u8,
    pub synth_bold: bool,
    pub synth_italic: bool,
}

/// Font metrics scaled to a size, in px.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Metrics {
    pub ascent: f32,
    pub descent: f32,
    pub line_gap: f32,
    pub x_height: f32,
    pub cap_height: f32,
    pub underline_position: f32,
    pub underline_thickness: f32,
}

/// One positioned glyph of a shaped run.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShapedGlyph {
    pub face: FaceChoice,
    pub glyph: u16,
    /// Offset of the glyph origin from the start of the run.
    pub x: f32,
    pub advance: f32,
    /// Byte index of the source character in the text.
    pub cluster: usize,
}

/// A coverage bitmap for one glyph.
#[derive(Clone, Debug, PartialEq)]
pub struct GlyphBitmap {
    /// Offset from the pen position to the bitmap's left edge.
    pub left: i32,
    /// Offset from the baseline to the bitmap's top edge (negative is up).
    pub top: i32,
    pub width: usize,
    pub height: usize,
    pub coverage: Vec<u8>,
}

type CacheKey = (FaceChoice, u16, u32, u8);

/// The set of bundled faces.
pub struct FontSet {
    faces: Vec<Font<'static>>,
    cache: Mutex<HashMap<CacheKey, Option<Arc<GlyphBitmap>>>>,
}

const FACE_NAMES: [&str; 6] = [
    "DejaVu Sans",
    "DejaVu Sans Bold",
    "DejaVu Sans Oblique",
    "DejaVu Sans Bold Oblique",
    "DejaVu Sans Mono",
    "DejaVu Serif",
];

/// Maps a family name to a generic family, if it is one we recognise.
pub fn classify_family(name: &str) -> Option<Generic> {
    let n = name
        .trim()
        .trim_matches(|c| c == '"' || c == '\'')
        .to_ascii_lowercase();
    if n.is_empty() {
        return None;
    }
    match n.as_str() {
        "serif" => return Some(Generic::Serif),
        "sans-serif" | "system-ui" | "-apple-system" | "blinkmacsystemfont" | "ui-sans-serif" => {
            return Some(Generic::SansSerif)
        }
        "monospace" | "ui-monospace" => return Some(Generic::Monospace),
        "cursive" | "fantasy" => return Some(Generic::Serif),
        _ => {}
    }
    const MONO: &[&str] = &[
        "mono", "courier", "consol", "menlo", "monaco", "code", "fira",
    ];
    const SERIF: &[&str] = &[
        "serif",
        "georgia",
        "times",
        "garamond",
        "cambria",
        "palatino",
        "baskerville",
        "book",
        "charter",
        "merriweather",
        "lora",
        "playfair",
    ];
    if MONO.iter().any(|m| n.contains(m)) {
        return Some(Generic::Monospace);
    }
    if n.contains("sans") {
        return Some(Generic::SansSerif);
    }
    if SERIF.iter().any(|m| n.contains(m)) {
        return Some(Generic::Serif);
    }
    const SANS: &[&str] = &[
        "arial",
        "helvetica",
        "verdana",
        "segoe",
        "roboto",
        "inter",
        "tahoma",
        "trebuchet",
        "ubuntu",
        "lato",
        "calibri",
        "lucida",
        "noto",
        "avenir",
        "futura",
        "gill",
        "montserrat",
        "poppins",
        "source",
        "nunito",
        "geneva",
    ];
    if SANS.iter().any(|m| n.contains(m)) {
        return Some(Generic::SansSerif);
    }
    None
}

impl FontSet {
    /// The shared font set, parsed on first use.
    pub fn shared() -> &'static FontSet {
        static SET: OnceLock<FontSet> = OnceLock::new();
        SET.get_or_init(|| {
            let faces = [
                SANS,
                SANS_BOLD,
                SANS_OBLIQUE,
                SANS_BOLD_OBLIQUE,
                MONO,
                SERIF,
            ]
            .iter()
            .map(|d| Font::parse(d).expect("bundled font parses"))
            .collect();
            FontSet {
                faces,
                cache: Mutex::new(HashMap::new()),
            }
        })
    }

    pub fn face(&self, i: u8) -> &Font<'static> {
        &self.faces[i as usize]
    }

    pub fn face_name(i: u8) -> &'static str {
        FACE_NAMES[i as usize]
    }

    /// Chooses a face for a family list and style.
    pub fn select(&self, families: &[String], bold: bool, italic: bool) -> FaceChoice {
        let generic = families
            .iter()
            .find_map(|f| classify_family(f))
            .unwrap_or(Generic::SansSerif);
        match generic {
            Generic::SansSerif => FaceChoice {
                face: match (bold, italic) {
                    (false, false) => 0,
                    (true, false) => 1,
                    (false, true) => 2,
                    (true, true) => 3,
                },
                synth_bold: false,
                synth_italic: false,
            },
            Generic::Monospace => FaceChoice {
                face: 4,
                synth_bold: bold,
                synth_italic: italic,
            },
            Generic::Serif => FaceChoice {
                face: 5,
                synth_bold: bold,
                synth_italic: italic,
            },
        }
    }

    /// Metrics for a face at a size.
    pub fn metrics(&self, face: FaceChoice, size: f32) -> Metrics {
        let f = self.face(face.face);
        let s = size / f.units_per_em as f32;
        Metrics {
            ascent: f.ascender as f32 * s,
            descent: -(f.descender as f32) * s,
            line_gap: f.line_gap as f32 * s,
            x_height: f.x_height.unwrap_or((f.units_per_em / 2) as i16) as f32 * s,
            cap_height: f.cap_height.unwrap_or((f.units_per_em * 7 / 10) as i16) as f32 * s,
            underline_position: -(f.underline_position as f32) * s,
            underline_thickness: (f.underline_thickness as f32 * s).max(1.0),
        }
    }

    /// Finds a glyph for `c`, falling back to other faces.
    fn lookup(&self, face: FaceChoice, c: char) -> (FaceChoice, u16) {
        if let Some(g) = self.face(face.face).glyph_index(c) {
            return (face, g);
        }
        for i in [0u8, 5, 4] {
            if i == face.face {
                continue;
            }
            if let Some(g) = self.face(i).glyph_index(c) {
                return (
                    FaceChoice {
                        face: i,
                        synth_bold: face.synth_bold || (face.face == 1 || face.face == 3),
                        synth_italic: face.synth_italic || (face.face == 2 || face.face == 3),
                    },
                    g,
                );
            }
        }
        (face, 0)
    }

    /// Lays out a run of text on one line: advances, kerning and spacing.
    pub fn shape(
        &self,
        face: FaceChoice,
        size: f32,
        text: &str,
        letter_spacing: f32,
        word_spacing: f32,
    ) -> Vec<ShapedGlyph> {
        let mut out = Vec::with_capacity(text.len());
        let mut x = 0.0;
        let mut prev: Option<(FaceChoice, u16)> = None;
        for (i, c) in text.char_indices() {
            if c == '\u{AD}' || c == '\u{200B}' || c == '\u{200C}' || c == '\u{200D}' {
                continue;
            }
            let c = if c == '\t' { ' ' } else { c };
            let (fc, g) = self.lookup(face, c);
            let font = self.face(fc.face);
            let scale = size / font.units_per_em as f32;
            if let Some((pf, pg)) = prev {
                if pf == fc {
                    x += font.kerning(pg, g) as f32 * scale;
                }
            }
            let mut adv = font.advance(g) as f32 * scale;
            if fc.synth_bold {
                adv += (size / 24.0).max(0.5);
            }
            adv += letter_spacing;
            if c == ' ' || c == '\u{A0}' {
                adv += word_spacing;
            }
            out.push(ShapedGlyph {
                face: fc,
                glyph: g,
                x,
                advance: adv,
                cluster: i,
            });
            x += adv;
            prev = Some((fc, g));
        }
        out
    }

    /// Width of a run of text.
    pub fn measure(
        &self,
        face: FaceChoice,
        size: f32,
        text: &str,
        letter_spacing: f32,
        word_spacing: f32,
    ) -> f32 {
        self.shape(face, size, text, letter_spacing, word_spacing)
            .last()
            .map_or(0.0, |g| g.x + g.advance)
    }

    /// Returns the (cached) coverage bitmap of a glyph. `subpixel` is the
    /// fractional x offset of the pen in 0..1.
    pub fn glyph_bitmap(
        &self,
        face: FaceChoice,
        glyph: u16,
        size: f32,
        subpixel: f32,
    ) -> Option<Arc<GlyphBitmap>> {
        let sub = ((subpixel.clamp(0.0, 0.999)) * 4.0) as u8;
        let key = (face, glyph, (size * 16.0).round() as u32, sub);
        if let Ok(cache) = self.cache.lock() {
            if let Some(v) = cache.get(&key) {
                return v.clone();
            }
        }
        let bmp = self
            .render_glyph(face, glyph, size, sub as f32 / 4.0)
            .map(Arc::new);
        if let Ok(mut cache) = self.cache.lock() {
            if cache.len() > 50_000 {
                cache.clear();
            }
            cache.insert(key, bmp.clone());
        }
        bmp
    }

    /// Number of cached glyph bitmaps.
    pub fn cache_len(&self) -> usize {
        self.cache.lock().map(|c| c.len()).unwrap_or(0)
    }

    fn render_glyph(
        &self,
        face: FaceChoice,
        glyph: u16,
        size: f32,
        dx: f32,
    ) -> Option<GlyphBitmap> {
        if !(size > 0.0 && size < 2000.0) {
            return None;
        }
        let font = self.face(face.face);
        let outline = font.outline(glyph).ok()?;
        if outline.segments.is_empty() {
            return None;
        }
        let scale = size / font.units_per_em as f32;
        let skew = if face.synth_italic { 0.2 } else { 0.0 };
        let bold = if face.synth_bold {
            (size / 24.0).max(0.5)
        } else {
            0.0
        };
        let tf = |x: f32, y: f32| Vec2::new((x + skew * y) * scale + dx, -y * scale);
        let corners = [
            tf(outline.x_min, outline.y_min),
            tf(outline.x_min, outline.y_max),
            tf(outline.x_max, outline.y_min),
            tf(outline.x_max, outline.y_max),
        ];
        let min_x = corners.iter().map(|p| p.x).fold(f32::MAX, f32::min);
        let max_x = corners.iter().map(|p| p.x).fold(f32::MIN, f32::max) + bold;
        let min_y = corners.iter().map(|p| p.y).fold(f32::MAX, f32::min);
        let max_y = corners.iter().map(|p| p.y).fold(f32::MIN, f32::max);
        let left = min_x.floor() as i32 - 1;
        let top = min_y.floor() as i32 - 1;
        let width = (max_x.ceil() as i32 - left + 1).max(1) as usize;
        let height = (max_y.ceil() as i32 - top + 1).max(1) as usize;
        if width > 4096 || height > 4096 {
            return None;
        }
        let mut r = Rasterizer::new(width, height);
        let passes: &[f32] = if bold > 0.0 { &[0.0, bold] } else { &[0.0] };
        for &off in passes {
            let map = |p: crate::ttf::Point| {
                let v = tf(p.x, p.y);
                Vec2::new(v.x - left as f32 + off, v.y - top as f32)
            };
            let mut start = Vec2::default();
            let mut cur = Vec2::default();
            for s in &outline.segments {
                match *s {
                    Segment::Move(p) => {
                        start = map(p);
                        cur = start;
                    }
                    Segment::Line(p) => {
                        let p = map(p);
                        r.line(cur, p);
                        cur = p;
                    }
                    Segment::Quad(c, p) => {
                        let c = map(c);
                        let p = map(p);
                        r.quad(cur, c, p);
                        cur = p;
                    }
                    Segment::Close => {
                        r.line(cur, start);
                        cur = start;
                    }
                }
            }
        }
        Some(GlyphBitmap {
            left,
            top,
            width,
            height,
            coverage: r.to_bytes(),
        })
    }
}
