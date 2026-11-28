//! The fragment tree: the output of layout.

use crate::boxtree::ImageData;
use corbel_css::tokenizer::fmt_num;
use corbel_html::{Document, NodeId};
use corbel_style::ComputedStyle;
use corbel_text::{FaceChoice, ShapedGlyph};
use std::fmt::Write as _;
use std::rc::Rc;

/// An axis-aligned rectangle.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
    pub fn translate(&self, dx: f32, dy: f32) -> Rect {
        Rect::new(self.x + dx, self.y + dy, self.w, self.h)
    }
    pub fn inset(&self, e: &Edges) -> Rect {
        Rect::new(
            self.x + e.left,
            self.y + e.top,
            (self.w - e.left - e.right).max(0.0),
            (self.h - e.top - e.bottom).max(0.0),
        )
    }
    pub fn outset(&self, e: &Edges) -> Rect {
        Rect::new(
            self.x - e.left,
            self.y - e.top,
            self.w + e.left + e.right,
            self.h + e.top + e.bottom,
        )
    }
    pub fn intersect(&self, o: &Rect) -> Rect {
        let x0 = self.x.max(o.x);
        let y0 = self.y.max(o.y);
        let x1 = self.right().min(o.right());
        let y1 = self.bottom().min(o.bottom());
        Rect::new(x0, y0, (x1 - x0).max(0.0), (y1 - y0).max(0.0))
    }
    pub fn is_empty(&self) -> bool {
        self.w <= 0.0 || self.h <= 0.0
    }
}

/// Four edge sizes.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Edges {
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub left: f32,
}

impl Edges {
    pub fn new(top: f32, right: f32, bottom: f32, left: f32) -> Edges {
        Edges {
            top,
            right,
            bottom,
            left,
        }
    }
    pub fn horizontal(&self) -> f32 {
        self.left + self.right
    }
    pub fn vertical(&self) -> f32 {
        self.top + self.bottom
    }
    pub fn add(&self, o: &Edges) -> Edges {
        Edges::new(
            self.top + o.top,
            self.right + o.right,
            self.bottom + o.bottom,
            self.left + o.left,
        )
    }
}

/// A piece of shaped text.
#[derive(Clone, Debug)]
pub struct TextRun {
    pub text: String,
    pub glyphs: Vec<ShapedGlyph>,
    pub face: FaceChoice,
    pub size: f32,
    /// Baseline position from the fragment's top edge.
    pub baseline: f32,
}

/// What a fragment is.
#[derive(Clone, Debug)]
pub enum FragmentKind {
    /// The initial containing block.
    Viewport,
    /// A block-level or atomic box (block, inline-block, flex, table, cell...).
    Box,
    /// The part of an inline box on one line.
    Inline,
    /// A line box.
    Line,
    Text(TextRun),
    Image(Option<Rc<ImageData>>),
    /// Marks the static position of an absolutely positioned box.
    Placeholder(usize),
}

/// A laid-out box. `rect` is the border box relative to the parent
/// fragment's border box origin.
#[derive(Clone, Debug)]
pub struct Fragment {
    pub kind: FragmentKind,
    pub style: Rc<ComputedStyle>,
    pub node: Option<NodeId>,
    pub rect: Rect,
    pub border: Edges,
    pub padding: Edges,
    pub margin: Edges,
    pub children: Vec<Fragment>,
    /// The first baseline of the content, relative to `rect.y`, if any.
    pub baseline: Option<f32>,
    /// Set for inline fragments: whether this piece starts/ends the box.
    pub inline_edges: (bool, bool),
}

impl Fragment {
    pub fn new(kind: FragmentKind, style: Rc<ComputedStyle>, node: Option<NodeId>) -> Fragment {
        Fragment {
            kind,
            style,
            node,
            rect: Rect::default(),
            border: Edges::default(),
            padding: Edges::default(),
            margin: Edges::default(),
            children: Vec::new(),
            baseline: None,
            inline_edges: (true, true),
        }
    }

    /// The padding box, relative to the same origin as `rect`.
    pub fn padding_rect(&self) -> Rect {
        self.rect.inset(&self.border)
    }

    /// The content box, relative to the same origin as `rect`.
    pub fn content_rect(&self) -> Rect {
        self.rect.inset(&self.border).inset(&self.padding)
    }

    /// Margin box height.
    pub fn outer_height(&self) -> f32 {
        self.rect.h + self.margin.vertical()
    }

    /// Margin box width.
    pub fn outer_width(&self) -> f32 {
        self.rect.w + self.margin.horizontal()
    }

    /// Finds a placeholder and returns its position relative to this fragment.
    pub fn find_placeholder(&self, id: usize) -> Option<(f32, f32)> {
        for c in &self.children {
            if let FragmentKind::Placeholder(p) = c.kind {
                if p == id {
                    return Some((c.rect.x, c.rect.y));
                }
            }
            if let Some((x, y)) = c.find_placeholder(id) {
                return Some((c.rect.x + x, c.rect.y + y));
            }
        }
        None
    }

    /// The bottom of the deepest descendant content (for overflow checks).
    pub fn visit<'a>(&'a self, ox: f32, oy: f32, f: &mut dyn FnMut(&'a Fragment, f32, f32)) {
        let x = ox + self.rect.x;
        let y = oy + self.rect.y;
        f(self, x, y);
        for c in &self.children {
            c.visit(x, y, f);
        }
    }

    /// Dumps the tree with absolute coordinates.
    pub fn dump(&self, doc: &Document) -> String {
        let mut out = String::new();
        self.dump_into(doc, 0.0, 0.0, 0, &mut out);
        out
    }

    fn dump_into(&self, doc: &Document, ox: f32, oy: f32, depth: usize, out: &mut String) {
        let x = ox + self.rect.x;
        let y = oy + self.rect.y;
        let label = match self.node.and_then(|n| doc.tag_name(n)) {
            Some(t) => format!(" <{t}>"),
            None => String::new(),
        };
        let kind = match &self.kind {
            FragmentKind::Viewport => "viewport".to_string(),
            FragmentKind::Box => {
                if self.node.is_none() {
                    "block (anonymous)".to_string()
                } else {
                    format!("{}{label}", box_kind_name(&self.style))
                }
            }
            FragmentKind::Inline => format!("inline{label}"),
            FragmentKind::Line => "line".to_string(),
            FragmentKind::Text(t) => format!("text {:?}", t.text),
            FragmentKind::Image(_) => format!("image{label}"),
            FragmentKind::Placeholder(_) => return,
        };
        let _ = writeln!(
            out,
            "{}{} {},{} {}x{}",
            "  ".repeat(depth),
            kind,
            fmt_num(round2(x)),
            fmt_num(round2(y)),
            fmt_num(round2(self.rect.w)),
            fmt_num(round2(self.rect.h))
        );
        if matches!(self.kind, FragmentKind::Text(_)) {
            return;
        }
        for c in &self.children {
            c.dump_into(doc, x, y, depth + 1, out);
        }
    }
}

fn box_kind_name(s: &ComputedStyle) -> &'static str {
    use corbel_style::Display;
    match s.display {
        Display::Flex | Display::InlineFlex => "flex",
        Display::InlineBlock => "inline-block",
        Display::Table | Display::InlineTable => "table",
        Display::TableRow => "row",
        Display::TableCell => "cell",
        Display::ListItem => "list-item",
        _ => "block",
    }
}

fn round2(v: f32) -> f32 {
    (v * 100.0).round() / 100.0
}
