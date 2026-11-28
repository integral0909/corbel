//! Box tree generation: turns the styled DOM into layout boxes, adding
//! anonymous block boxes, list markers, generated content and table
//! wrapper boxes where needed.

use corbel_html::{Document, NodeData, NodeId};
use corbel_style::{
    ComputedStyle, ContentItem, Display, ListStylePosition, ListStyleType, Position, Styles,
    WhiteSpace,
};
use std::rc::Rc;

/// Decoded image pixels in 8-bit RGBA (not premultiplied).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImageData {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// The kind of a layout box.
#[derive(Clone, Debug)]
pub enum BoxKind {
    /// A block container (its children are all block-level or all inline-level).
    Block,
    /// An inline box such as `<span>`.
    Inline,
    /// An inline-level block container (atomic inline).
    InlineBlock,
    /// A run of text.
    Text(String),
    /// A flex container.
    Flex,
    /// A replaced element (`<img>`).
    Image(Option<Rc<ImageData>>),
    /// A forced line break (`<br>`).
    LineBreak,
    Table,
    TableRowGroup,
    TableRow,
    TableCell {
        colspan: usize,
        rowspan: usize,
    },
    TableCaption,
}

/// A box in the box tree.
#[derive(Clone, Debug)]
pub struct LayoutBox {
    pub kind: BoxKind,
    pub style: Rc<ComputedStyle>,
    pub node: Option<NodeId>,
    pub children: Vec<LayoutBox>,
    /// For list items: the marker text and whether it sits outside.
    pub marker: Option<(String, bool)>,
}

impl LayoutBox {
    pub fn new(kind: BoxKind, style: Rc<ComputedStyle>, node: Option<NodeId>) -> Self {
        LayoutBox {
            kind,
            style,
            node,
            children: Vec::new(),
            marker: None,
        }
    }

    /// Whether the box participates in an inline formatting context.
    pub fn is_inline_level(&self) -> bool {
        match self.kind {
            BoxKind::Inline | BoxKind::Text(_) | BoxKind::LineBreak | BoxKind::InlineBlock => true,
            BoxKind::Image(_) => self.style.display.is_inline_level(),
            BoxKind::Flex | BoxKind::Table => self.style.display.is_inline_level(),
            _ => false,
        }
    }

    pub fn is_out_of_flow(&self) -> bool {
        self.style.position.is_out_of_flow()
    }

    pub fn is_float(&self) -> bool {
        self.style.float != corbel_style::Float::None && !self.is_out_of_flow()
    }

    /// True for collapsible whitespace-only text.
    pub fn is_collapsible_whitespace(&self) -> bool {
        match &self.kind {
            BoxKind::Text(t) => {
                self.style.white_space.collapses_spaces()
                    && !self.style.white_space.keeps_newlines()
                    && t.chars()
                        .all(|c| matches!(c, ' ' | '\t' | '\n' | '\r' | '\x0C'))
            }
            _ => false,
        }
    }

    /// Whether every child is inline-level (or out of flow / floating).
    pub fn has_inline_children(&self) -> bool {
        self.children
            .iter()
            .any(|c| c.is_inline_level() && !c.is_out_of_flow() && !c.is_float())
    }

    /// Short label used in dumps.
    pub fn label(&self, doc: &Document) -> String {
        match self.node.and_then(|n| doc.tag_name(n)) {
            Some(t) => format!("<{t}>"),
            None => "(anonymous)".into(),
        }
    }
}

/// Loads an image for a `src` attribute or CSS `url()`.
pub type ImageLoader<'a> = dyn Fn(&str) -> Option<Rc<ImageData>> + 'a;

struct Builder<'a> {
    doc: &'a Document,
    styles: &'a Styles,
    images: &'a ImageLoader<'a>,
    /// Counter for ordered lists: (start, step) per list ancestor.
    list_counters: Vec<i64>,
    depth: usize,
}

/// Elements nested deeper than this are flattened into their ancestor so
/// that layout and painting recursion stay bounded.
pub const MAX_BOX_DEPTH: usize = 200;

/// Builds the box tree for a document. Returns `None` if the root element
/// generates no box.
pub fn build_box_tree(doc: &Document, styles: &Styles, images: &ImageLoader) -> Option<LayoutBox> {
    let root = doc.document_element()?;
    let mut b = Builder {
        doc,
        styles,
        images,
        list_counters: Vec::new(),
        depth: 0,
    };
    let mut out = Vec::new();
    b.element(root, &mut out);
    let mut root_box = out.into_iter().next()?;
    // The root is always a block container.
    if root_box.is_inline_level() {
        root_box.kind = BoxKind::Block;
    }
    Some(root_box)
}

fn marker_text(ty: ListStyleType, n: i64) -> Option<String> {
    let alpha = |n: i64, upper: bool| {
        let mut n = n.max(1);
        let mut s = Vec::new();
        while n > 0 {
            n -= 1;
            let c = (b'a' + (n % 26) as u8) as char;
            s.push(if upper { c.to_ascii_uppercase() } else { c });
            n /= 26;
        }
        s.iter().rev().collect::<String>()
    };
    let roman = |n: i64, upper: bool| {
        if !(1..4000).contains(&n) {
            return n.to_string();
        }
        let table = [
            (1000, "m"),
            (900, "cm"),
            (500, "d"),
            (400, "cd"),
            (100, "c"),
            (90, "xc"),
            (50, "l"),
            (40, "xl"),
            (10, "x"),
            (9, "ix"),
            (5, "v"),
            (4, "iv"),
            (1, "i"),
        ];
        let mut n = n;
        let mut s = String::new();
        for (v, r) in table {
            while n >= v {
                s.push_str(r);
                n -= v;
            }
        }
        if upper {
            s.to_ascii_uppercase()
        } else {
            s
        }
    };
    Some(match ty {
        ListStyleType::None => return None,
        ListStyleType::Disc => "\u{2022} ".into(),
        ListStyleType::Circle => "\u{25E6} ".into(),
        ListStyleType::Square => "\u{25AA} ".into(),
        ListStyleType::Decimal => format!("{n}. "),
        ListStyleType::DecimalLeadingZero => format!("{n:02}. "),
        ListStyleType::LowerAlpha | ListStyleType::LowerLatin => format!("{}. ", alpha(n, false)),
        ListStyleType::UpperAlpha | ListStyleType::UpperLatin => format!("{}. ", alpha(n, true)),
        ListStyleType::LowerRoman => format!("{}. ", roman(n, false)),
        ListStyleType::UpperRoman => format!("{}. ", roman(n, true)),
    })
}

fn transform_text(s: &str, style: &ComputedStyle) -> String {
    use corbel_style::TextTransform;
    match style.text_transform {
        TextTransform::None => s.to_string(),
        TextTransform::Uppercase => s.to_uppercase(),
        TextTransform::Lowercase => s.to_lowercase(),
        TextTransform::Capitalize => {
            let mut out = String::with_capacity(s.len());
            let mut start = true;
            for c in s.chars() {
                if start && c.is_alphanumeric() {
                    out.extend(c.to_uppercase());
                    start = false;
                } else {
                    if c.is_whitespace() {
                        start = true;
                    }
                    out.push(c);
                }
            }
            out
        }
    }
}

impl Builder<'_> {
    fn style_of(&self, id: NodeId) -> Option<Rc<ComputedStyle>> {
        self.styles.get(id).cloned()
    }

    /// Generates boxes for a node into `out`.
    fn node(&mut self, id: NodeId, out: &mut Vec<LayoutBox>) {
        match self.doc.data(id) {
            NodeData::Element { .. } => self.element(id, out),
            NodeData::Text(t) => {
                if t.is_empty() {
                    return;
                }
                let Some(style) = self.style_of(id) else {
                    return;
                };
                let text = transform_text(t, &style);
                out.push(LayoutBox::new(BoxKind::Text(text), style, Some(id)));
            }
            _ => {}
        }
    }

    fn children(&mut self, id: NodeId, out: &mut Vec<LayoutBox>) {
        let kids = self.doc.children(id).to_vec();
        for c in kids {
            self.node(c, out);
        }
    }

    fn generated(&self, id: NodeId, style: &Rc<ComputedStyle>, before: bool) -> Option<LayoutBox> {
        let items = style.content.as_ref()?;
        let mut text = String::new();
        for it in items {
            match it {
                ContentItem::Text(t) => text.push_str(t),
                ContentItem::Attr(a) => text.push_str(self.doc.attr(id, a).unwrap_or("")),
                ContentItem::OpenQuote => text.push('\u{201C}'),
                ContentItem::CloseQuote => text.push('\u{201D}'),
            }
        }
        let kind = match style.display {
            Display::Block | Display::ListItem | Display::FlowRoot => BoxKind::Block,
            Display::InlineBlock => BoxKind::InlineBlock,
            Display::Flex | Display::InlineFlex => BoxKind::Flex,
            _ => BoxKind::Inline,
        };
        let mut b = LayoutBox::new(kind, style.clone(), None);
        let _ = before;
        if !text.is_empty() {
            let t = transform_text(&text, style);
            let ts = Rc::new(ComputedStyle::inherit_from(style));
            b.children.push(LayoutBox::new(BoxKind::Text(t), ts, None));
        }
        Some(b)
    }

    fn element(&mut self, id: NodeId, out: &mut Vec<LayoutBox>) {
        let Some(style) = self.style_of(id) else {
            return;
        };
        if style.display == Display::None {
            return;
        }
        if self.depth >= MAX_BOX_DEPTH {
            // Too deep: keep only the text content.
            let text = self.doc.text_content(id);
            if !text.is_empty() {
                let ts = Rc::new(ComputedStyle::inherit_from(&style));
                out.push(LayoutBox::new(BoxKind::Text(text), ts, None));
            }
            return;
        }
        self.depth += 1;
        self.element_inner(id, style, out);
        self.depth -= 1;
    }

    fn element_inner(&mut self, id: NodeId, style: Rc<ComputedStyle>, out: &mut Vec<LayoutBox>) {
        let tag = self.doc.tag_name(id).unwrap_or("").to_string();
        if style.display == Display::Contents {
            self.children(id, out);
            return;
        }
        match tag.as_str() {
            "br" => {
                out.push(LayoutBox::new(BoxKind::LineBreak, style, Some(id)));
                return;
            }
            "img" => {
                let img = self.doc.attr(id, "src").and_then(|s| (self.images)(s));
                if img.is_none() {
                    // Show the alt text when the image is missing.
                    if let Some(alt) = self.doc.attr(id, "alt").filter(|a| !a.is_empty()) {
                        if style.width.is_auto() && style.height.is_auto() {
                            let mut b = LayoutBox::new(BoxKind::Inline, style.clone(), Some(id));
                            let ts = Rc::new(ComputedStyle::inherit_from(&style));
                            b.children.push(LayoutBox::new(
                                BoxKind::Text(alt.to_string()),
                                ts,
                                None,
                            ));
                            out.push(b);
                            return;
                        }
                    }
                }
                out.push(LayoutBox::new(BoxKind::Image(img), style, Some(id)));
                return;
            }
            "input" | "textarea" | "select" => {
                let text = match tag.as_str() {
                    "input" => {
                        let ty = self
                            .doc
                            .attr(id, "type")
                            .unwrap_or("text")
                            .to_ascii_lowercase();
                        match ty.as_str() {
                            "checkbox" | "radio" => {
                                if self.doc.attr(id, "checked").is_some() {
                                    if ty == "checkbox" {
                                        "\u{2713}".to_string()
                                    } else {
                                        "\u{25CF}".to_string()
                                    }
                                } else {
                                    String::new()
                                }
                            }
                            "submit" => self.doc.attr(id, "value").unwrap_or("Submit").to_string(),
                            "button" | "reset" => {
                                self.doc.attr(id, "value").unwrap_or("").to_string()
                            }
                            _ => self
                                .doc
                                .attr(id, "value")
                                .or_else(|| self.doc.attr(id, "placeholder"))
                                .unwrap_or("")
                                .to_string(),
                        }
                    }
                    "textarea" => self.doc.text_content(id),
                    _ => {
                        let opts: Vec<NodeId> = self
                            .doc
                            .descendants(id)
                            .filter(|&n| self.doc.tag_name(n) == Some("option"))
                            .collect();
                        let sel = opts
                            .iter()
                            .find(|&&o| self.doc.attr(o, "selected").is_some())
                            .or(opts.first());
                        let mut t = sel.map(|&o| self.doc.text_content(o)).unwrap_or_default();
                        t.push_str(" \u{25BE}");
                        t
                    }
                };
                let mut b = LayoutBox::new(BoxKind::InlineBlock, style.clone(), Some(id));
                if style.display.is_inline_level() {
                    b.kind = BoxKind::InlineBlock;
                } else {
                    b.kind = BoxKind::Block;
                }
                let mut ts = ComputedStyle::inherit_from(&style);
                if tag == "input" && self.doc.attr(id, "value").is_none() {
                    // Placeholder text is grey.
                    ts.color = corbel_css::Color::rgb(117, 117, 117);
                }
                ts.white_space = WhiteSpace::Pre;
                if !text.is_empty() {
                    b.children
                        .push(LayoutBox::new(BoxKind::Text(text), Rc::new(ts), None));
                }
                out.push(b);
                return;
            }
            _ => {}
        }

        let kind = match style.display {
            Display::Inline => BoxKind::Inline,
            Display::InlineBlock => BoxKind::InlineBlock,
            Display::Flex | Display::InlineFlex => BoxKind::Flex,
            Display::Table | Display::InlineTable => BoxKind::Table,
            Display::TableRowGroup | Display::TableHeaderGroup | Display::TableFooterGroup => {
                BoxKind::TableRowGroup
            }
            Display::TableRow => BoxKind::TableRow,
            Display::TableCell => {
                let span = |a: &str| {
                    self.doc
                        .attr(id, a)
                        .and_then(|v| v.trim().parse::<usize>().ok())
                        .unwrap_or(1)
                        .clamp(1, 1000)
                };
                BoxKind::TableCell {
                    colspan: span("colspan"),
                    rowspan: span("rowspan"),
                }
            }
            Display::TableCaption => BoxKind::TableCaption,
            Display::TableColumn | Display::TableColumnGroup => return,
            _ => BoxKind::Block,
        };
        let mut b = LayoutBox::new(kind, style.clone(), Some(id));

        // List numbering.
        let is_list = matches!(tag.as_str(), "ol" | "ul" | "menu" | "dir");
        if is_list {
            let start = if tag == "ol" {
                self.doc
                    .attr(id, "start")
                    .and_then(|s| s.trim().parse::<i64>().ok())
                    .unwrap_or(1)
            } else {
                1
            };
            self.list_counters.push(start - 1);
        }
        if style.display == Display::ListItem {
            let n = match self.list_counters.last_mut() {
                Some(c) => {
                    if let Some(v) = self
                        .doc
                        .attr(id, "value")
                        .and_then(|v| v.trim().parse().ok())
                    {
                        *c = v;
                    } else {
                        *c += 1;
                    }
                    *c
                }
                None => 1,
            };
            if let Some(text) = marker_text(style.list_style_type, n) {
                let outside = style.list_style_position == ListStylePosition::Outside;
                if outside {
                    b.marker = Some((text, true));
                } else {
                    let ts = Rc::new(ComputedStyle::inherit_from(&style));
                    b.children
                        .push(LayoutBox::new(BoxKind::Text(text), ts, None));
                }
            }
        }

        if let Some(bs) = self.styles.before.get(&id).cloned() {
            if let Some(g) = self.generated(id, &bs, true) {
                b.children.push(g);
            }
        }
        let kids = self.doc.children(id).to_vec();
        for c in kids {
            self.node(c, &mut b.children);
        }
        if let Some(as_) = self.styles.after.get(&id).cloned() {
            if let Some(g) = self.generated(id, &as_, false) {
                b.children.push(g);
            }
        }
        if is_list {
            self.list_counters.pop();
        }
        fixup(&mut b);
        out.push(b);
    }
}

fn anon_style(parent: &ComputedStyle, display: Display) -> Rc<ComputedStyle> {
    let mut s = ComputedStyle::inherit_from(parent);
    s.display = display;
    Rc::new(s)
}

/// Normalises children so that each container holds a valid mix.
fn fixup(b: &mut LayoutBox) {
    match b.kind {
        BoxKind::Inline => {
            // Block-in-inline: treat the inline as a block container.
            if b.children
                .iter()
                .any(|c| !c.is_inline_level() && !c.is_out_of_flow() && !c.is_float())
            {
                b.kind = BoxKind::Block;
                wrap_inline_runs(b);
            }
        }
        BoxKind::Block
        | BoxKind::InlineBlock
        | BoxKind::TableCell { .. }
        | BoxKind::TableCaption => wrap_inline_runs(b),
        BoxKind::Flex => {
            let style = b.style.clone();
            let kids = std::mem::take(&mut b.children);
            let mut run: Vec<LayoutBox> = Vec::new();
            let flush = |run: &mut Vec<LayoutBox>, out: &mut Vec<LayoutBox>| {
                if run.iter().all(|c| c.is_collapsible_whitespace()) {
                    run.clear();
                    return;
                }
                let mut anon =
                    LayoutBox::new(BoxKind::Block, anon_style(&style, Display::Block), None);
                anon.children = std::mem::take(run);
                out.push(anon);
            };
            for c in kids {
                let item_like = !matches!(c.kind, BoxKind::Text(_) | BoxKind::LineBreak)
                    && !matches!(c.kind, BoxKind::Inline)
                    || c.is_out_of_flow();
                if item_like {
                    flush(&mut run, &mut b.children);
                    let mut c = c;
                    if matches!(c.kind, BoxKind::InlineBlock) {
                        c.kind = BoxKind::Block;
                    }
                    b.children.push(c);
                } else {
                    run.push(c);
                }
            }
            flush(&mut run, &mut b.children);
        }
        BoxKind::Table => fix_table(b),
        BoxKind::TableRowGroup => fix_row_group(b),
        BoxKind::TableRow => fix_row(b),
        _ => {}
    }
}

/// In a block container with block-level children, wraps runs of
/// inline-level children in anonymous block boxes.
fn wrap_inline_runs(b: &mut LayoutBox) {
    let has_block = b
        .children
        .iter()
        .any(|c| !c.is_inline_level() && !c.is_out_of_flow() && !c.is_float());
    if !has_block {
        return;
    }
    let style = b.style.clone();
    let kids = std::mem::take(&mut b.children);
    let mut run: Vec<LayoutBox> = Vec::new();
    let flush = |run: &mut Vec<LayoutBox>, out: &mut Vec<LayoutBox>| {
        if run.is_empty() {
            return;
        }
        if run
            .iter()
            .all(|c| c.is_collapsible_whitespace() || c.is_out_of_flow() || c.is_float())
        {
            // Keep out-of-flow and floating boxes, drop collapsible whitespace.
            out.extend(run.drain(..).filter(|c| !c.is_collapsible_whitespace()));
            return;
        }
        let mut anon = LayoutBox::new(BoxKind::Block, anon_style(&style, Display::Block), None);
        anon.children = std::mem::take(run);
        out.push(anon);
    };
    for c in kids {
        if c.is_inline_level() || c.is_out_of_flow() || c.is_float() {
            run.push(c);
        } else {
            flush(&mut run, &mut b.children);
            b.children.push(c);
        }
    }
    flush(&mut run, &mut b.children);
}

fn fix_table(b: &mut LayoutBox) {
    let style = b.style.clone();
    let kids = std::mem::take(&mut b.children);
    let mut loose_rows: Vec<LayoutBox> = Vec::new();
    let flush = |rows: &mut Vec<LayoutBox>, out: &mut Vec<LayoutBox>| {
        if rows.is_empty() {
            return;
        }
        let mut g = LayoutBox::new(
            BoxKind::TableRowGroup,
            anon_style(&style, Display::TableRowGroup),
            None,
        );
        g.children = std::mem::take(rows);
        fix_row_group(&mut g);
        out.push(g);
    };
    for c in kids {
        match c.kind {
            BoxKind::TableRowGroup | BoxKind::TableCaption => {
                flush(&mut loose_rows, &mut b.children);
                b.children.push(c);
            }
            BoxKind::TableRow | BoxKind::TableCell { .. } => loose_rows.push(c),
            _ => {
                if c.is_collapsible_whitespace() {
                    continue;
                }
                loose_rows.push(c);
            }
        }
    }
    flush(&mut loose_rows, &mut b.children);
}

fn fix_row_group(g: &mut LayoutBox) {
    let style = g.style.clone();
    let kids = std::mem::take(&mut g.children);
    let mut loose: Vec<LayoutBox> = Vec::new();
    let flush = |loose: &mut Vec<LayoutBox>, out: &mut Vec<LayoutBox>| {
        if loose.is_empty() {
            return;
        }
        let mut r = LayoutBox::new(
            BoxKind::TableRow,
            anon_style(&style, Display::TableRow),
            None,
        );
        r.children = std::mem::take(loose);
        fix_row(&mut r);
        out.push(r);
    };
    for c in kids {
        match c.kind {
            BoxKind::TableRow => {
                flush(&mut loose, &mut g.children);
                g.children.push(c);
            }
            _ => {
                if c.is_collapsible_whitespace() {
                    continue;
                }
                loose.push(c);
            }
        }
    }
    flush(&mut loose, &mut g.children);
}

fn fix_row(r: &mut LayoutBox) {
    let style = r.style.clone();
    let kids = std::mem::take(&mut r.children);
    let mut loose: Vec<LayoutBox> = Vec::new();
    let flush = |loose: &mut Vec<LayoutBox>, out: &mut Vec<LayoutBox>| {
        if loose.is_empty() {
            return;
        }
        let mut c = LayoutBox::new(
            BoxKind::TableCell {
                colspan: 1,
                rowspan: 1,
            },
            anon_style(&style, Display::TableCell),
            None,
        );
        c.children = std::mem::take(loose);
        wrap_inline_runs(&mut c);
        out.push(c);
    };
    for c in kids {
        match c.kind {
            BoxKind::TableCell { .. } => {
                flush(&mut loose, &mut r.children);
                r.children.push(c);
            }
            _ => {
                if c.is_collapsible_whitespace() {
                    continue;
                }
                loose.push(c);
            }
        }
    }
    flush(&mut loose, &mut r.children);
}

/// Whether the style makes the box a containing block for absolute boxes.
pub fn is_abs_containing_block(style: &ComputedStyle) -> bool {
    style.position != Position::Static
}

/// Dumps the box tree (for debugging).
pub fn dump_boxes(b: &LayoutBox, doc: &Document) -> String {
    fn go(b: &LayoutBox, doc: &Document, depth: usize, out: &mut String) {
        let indent = "  ".repeat(depth);
        let kind = match &b.kind {
            BoxKind::Text(t) => format!("text {:?}", t),
            k => format!("{:?}", k)
                .split(['(', ' ', '{'])
                .next()
                .unwrap_or("")
                .to_lowercase(),
        };
        out.push_str(&format!("{indent}{kind} {}\n", b.label(doc)));
        for c in &b.children {
            go(c, doc, depth + 1, out);
        }
    }
    let mut s = String::new();
    go(b, doc, 0, &mut s);
    s
}
