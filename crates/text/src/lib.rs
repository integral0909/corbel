//! Text support for corbel: a TrueType parser, an anti-aliased scanline
//! rasterizer and the bundled DejaVu font set with a glyph cache.

pub mod font;
pub mod raster;
pub mod ttf;

pub use font::{classify_family, FaceChoice, FontSet, Generic, GlyphBitmap, Metrics, ShapedGlyph};
pub use raster::{Rasterizer, Vec2};
pub use ttf::{Font, FontError, Outline, Segment};
