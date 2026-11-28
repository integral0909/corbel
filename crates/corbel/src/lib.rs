//! corbel: an HTML and CSS rendering engine.
//!
//! The pipeline is: HTML parsing ([`corbel_html`]) → CSS parsing and the
//! cascade ([`corbel_css`], [`corbel_style`]) → box tree and layout
//! ([`corbel_layout`]) → display list, rasterization and PNG encoding
//! ([`corbel_paint`]). Text uses the bundled DejaVu fonts ([`corbel_text`]).
//!
//! ```
//! let page = corbel::Page::from_html("<p style='color:red'>Hi</p>", corbel::Options::default());
//! let img = page.render();
//! assert_eq!(img.width, 800);
//! ```

pub use corbel_css as css;
pub use corbel_html as html;
pub use corbel_layout as layout;
pub use corbel_paint as paint;
pub use corbel_style as style;
pub use corbel_text as text;

use corbel_html::{Document, NodeId};
use corbel_layout::{Fragment, ImageData};
use corbel_paint::png::Image;
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// Rendering options.
#[derive(Clone, Debug)]
pub struct Options {
    /// Viewport width in CSS px.
    pub width: u32,
    /// Viewport height. When set, the output is cropped to this height;
    /// otherwise the image is as tall as the page (at least 600px of viewport
    /// height is assumed for `vh` units).
    pub height: Option<u32>,
    /// Directory used to resolve relative image and stylesheet paths.
    pub base_dir: Option<PathBuf>,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            width: 800,
            height: None,
            base_dir: None,
        }
    }
}

/// Largest output height, to keep memory bounded.
pub const MAX_HEIGHT: u32 = 16384;

/// Resolves and caches images.
pub struct ImageCache {
    base: Option<PathBuf>,
    cache: RefCell<HashMap<String, Option<Rc<ImageData>>>>,
}

impl ImageCache {
    pub fn new(base: Option<PathBuf>) -> Self {
        ImageCache {
            base,
            cache: RefCell::new(HashMap::new()),
        }
    }

    /// Loads a PNG from a relative path or a `data:image/png;base64,` URL.
    pub fn load(&self, src: &str) -> Option<Rc<ImageData>> {
        if let Some(v) = self.cache.borrow().get(src) {
            return v.clone();
        }
        let bytes = if let Some(rest) = src.strip_prefix("data:") {
            let (meta, data) = rest.split_once(',')?;
            if meta.ends_with(";base64") {
                base64_decode(data)
            } else {
                None
            }
        } else if src.contains("://") {
            None
        } else {
            let p = match &self.base {
                Some(b) => b.join(src),
                None => PathBuf::from(src),
            };
            std::fs::read(p).ok()
        };
        let img = bytes
            .and_then(|b| corbel_paint::png::decode(&b).ok())
            .map(|i| {
                Rc::new(ImageData {
                    width: i.width,
                    height: i.height,
                    rgba: i.rgba,
                })
            });
        self.cache.borrow_mut().insert(src.to_string(), img.clone());
        img
    }
}

/// Decodes standard base64 (whitespace is ignored).
pub fn base64_decode(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let mut buf = 0u32;
    let mut bits = 0;
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' => break,
            b' ' | b'\n' | b'\r' | b'\t' => continue,
            _ => return None,
        };
        buf = (buf << 6) | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
        }
    }
    Some(out)
}

/// Collects author CSS from `<style>` and `<link rel=stylesheet>` in
/// document order.
pub fn author_css(doc: &Document, base: Option<&Path>) -> Vec<String> {
    let mut out = Vec::new();
    for n in doc.descendants(doc.root()) {
        match doc.tag_name(n) {
            Some("style") => out.push(doc.text_content(n)),
            Some("link") => {
                let is_sheet = doc.attr(n, "rel").is_some_and(|r| {
                    r.split_ascii_whitespace()
                        .any(|w| w.eq_ignore_ascii_case("stylesheet"))
                });
                if let (true, Some(href)) = (is_sheet, doc.attr(n, "href")) {
                    if href.contains("://") {
                        continue;
                    }
                    let p = match base {
                        Some(b) => b.join(href),
                        None => PathBuf::from(href),
                    };
                    if let Ok(css) = std::fs::read_to_string(p) {
                        out.push(css);
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// A parsed, styled and laid-out page.
pub struct Page {
    pub doc: Document,
    pub styles: corbel_style::Styles,
    pub fragment: Option<Fragment>,
    pub options: Options,
    images: ImageCache,
}

impl Page {
    /// Parses, styles and lays out an HTML string.
    pub fn from_html(html: &str, options: Options) -> Page {
        let doc = corbel_html::parse(html);
        let width = options.width.clamp(1, 16384);
        let vh = options.height.unwrap_or(600).clamp(1, MAX_HEIGHT) as f32;
        let viewport = (width as f32, vh);
        let css = author_css(&doc, options.base_dir.as_deref());
        let styles = corbel_style::compute_styles(&doc, &css, viewport);
        let images = ImageCache::new(options.base_dir.clone());
        let loader = |s: &str| images.load(s);
        let fragment = corbel_layout::layout_document(&doc, &styles, viewport, &loader);
        Page {
            doc,
            styles,
            fragment,
            options,
            images,
        }
    }

    /// Reads and lays out an HTML file; relative paths resolve next to it.
    pub fn from_file(path: &Path, mut options: Options) -> std::io::Result<Page> {
        let bytes = std::fs::read(path)?;
        let html = String::from_utf8_lossy(&bytes);
        if options.base_dir.is_none() {
            options.base_dir = path.parent().map(|p| p.to_path_buf());
        }
        Ok(Page::from_html(&html, options))
    }

    /// Output image size.
    pub fn output_size(&self) -> (usize, usize) {
        let w = self.options.width.clamp(1, 16384) as usize;
        let h = match self.options.height {
            Some(h) => h.clamp(1, MAX_HEIGHT),
            None => self
                .fragment
                .as_ref()
                .map_or(600.0, |f| f.rect.h.ceil())
                .clamp(1.0, MAX_HEIGHT as f32) as u32,
        };
        (w, h as usize)
    }

    /// Paints the page.
    pub fn render(&self) -> Image {
        let (w, h) = self.output_size();
        match &self.fragment {
            Some(f) => {
                let loader = |s: &str| self.images.load(s);
                corbel_paint::paint(f, w, h, &loader)
            }
            None => Image {
                width: w as u32,
                height: h as u32,
                rgba: vec![255; w * h * 4],
            },
        }
    }

    /// Renders and encodes as PNG.
    pub fn render_png(&self) -> Vec<u8> {
        corbel_paint::png::encode(&self.render())
    }

    /// The DOM in html5lib test format.
    pub fn dump_dom(&self) -> String {
        self.doc.dump()
    }

    /// Computed styles (non-initial values) per element.
    pub fn dump_style(&self) -> String {
        corbel_style::dump_styles(&self.doc, &self.styles)
    }

    /// The fragment tree with absolute coordinates.
    pub fn dump_layout(&self) -> String {
        self.fragment
            .as_ref()
            .map(|f| f.dump(&self.doc))
            .unwrap_or_default()
    }

    /// Finds an element by id.
    pub fn element_by_id(&self, id: &str) -> Option<NodeId> {
        self.doc
            .descendants(self.doc.root())
            .find(|&n| self.doc.attr(n, "id") == Some(id))
    }

    /// The absolute border box of the first fragment generated by a node.
    pub fn box_of(&self, node: NodeId) -> Option<corbel_layout::Rect> {
        let root = self.fragment.as_ref()?;
        let mut found = None;
        root.visit(0.0, 0.0, &mut |f, x, y| {
            if found.is_none() && f.node == Some(node) {
                found = Some(corbel_layout::Rect::new(x, y, f.rect.w, f.rect.h));
            }
        });
        found
    }
}
