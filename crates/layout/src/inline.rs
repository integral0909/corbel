//! Inline formatting: white-space processing, line breaking, alignment and
//! vertical alignment of text, inline boxes and atomic inlines.

use crate::block::{
    layout_atomic_inline, layout_float, relative_offset, BlockCtx, FloatCtx, LayoutCtx,
};
use crate::boxtree::{BoxKind, LayoutBox};
use crate::fragment::{Edges, Fragment, FragmentKind, Rect, TextRun};
use corbel_style::{ComputedStyle, TextAlign, VerticalAlign, WhiteSpace};
use corbel_text::{FaceChoice, Metrics, ShapedGlyph};
use std::rc::Rc;

/// An inline box that is open over part of the content.
pub(crate) struct InlineBoxInfo<'a> {
    pub b: &'a LayoutBox,
    pub parent: Option<usize>,
    pub edges_start: f32,
    pub edges_end: f32,
    pub padding: Edges,
    pub border: Edges,
    pub margin: Edges,
}

/// A text item after white-space processing, shaped once.
pub(crate) struct TextItem {
    pub text: String,
    pub style: Rc<ComputedStyle>,
    pub face: FaceChoice,
    pub glyphs: Vec<ShapedGlyph>,
    pub owner: Option<usize>,
    pub wraps: bool,
}

pub(crate) enum Piece<'a> {
    /// A byte range of a text item.
    Text {
        item: usize,
        start: usize,
        end: usize,
        width: f32,
        /// Width of collapsible trailing spaces.
        trailing: f32,
        spaces: usize,
    },
    Open(usize),
    Close(usize),
    Atomic(&'a LayoutBox),
    Break,
    Float(&'a LayoutBox),
    Abs(&'a LayoutBox),
}

pub(crate) struct Content<'a> {
    pub texts: Vec<TextItem>,
    pub boxes: Vec<InlineBoxInfo<'a>>,
    pub pieces: Vec<(Piece<'a>, bool)>,
}

impl Content<'_> {
    pub fn piece_width(&self, p: &Piece) -> f32 {
        match p {
            Piece::Text { width, .. } => *width,
            Piece::Open(i) => self.boxes[*i].edges_start,
            Piece::Close(i) => self.boxes[*i].edges_end,
            _ => 0.0,
        }
    }
}

fn is_collapsible_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r' | '\x0C')
}

/// Collects and white-space-processes the inline content of a container.
pub(crate) fn collect<'a>(
    ctx: &LayoutCtx,
    children: &'a [LayoutBox],
    cb_width: f32,
) -> Content<'a> {
    let mut c = Content {
        texts: Vec::new(),
        boxes: Vec::new(),
        pieces: Vec::new(),
    };
    let mut last_space = true;
    let mut raw: Vec<Piece<'a>> = Vec::new();
    collect_rec(
        ctx,
        children,
        None,
        cb_width,
        &mut c,
        &mut raw,
        &mut last_space,
    );
    // Turn texts into pieces with break opportunities.
    for p in raw {
        match p {
            Piece::Text { item, .. } => {
                let t = &c.texts[item];
                let segs = segment(&t.text, t.wraps);
                for (s, e) in segs {
                    let (width, trailing, spaces) = measure_range(t, s, e);
                    let ends_with_space = t.text[..e].ends_with(' ');
                    let breakable = t.wraps && (ends_with_space || t.text[..e].ends_with('-'));
                    c.pieces.push((
                        Piece::Text {
                            item,
                            start: s,
                            end: e,
                            width,
                            trailing,
                            spaces,
                        },
                        breakable,
                    ));
                }
            }
            Piece::Atomic(b) => {
                if let Some(last) = c.pieces.last_mut() {
                    last.1 = true;
                }
                c.pieces.push((Piece::Atomic(b), true));
            }
            Piece::Break => {
                if let Some(last) = c.pieces.last_mut() {
                    last.1 = true;
                }
                c.pieces.push((Piece::Break, true));
            }
            other => c.pieces.push((other, false)),
        }
    }
    c
}

fn collect_rec<'a>(
    ctx: &LayoutCtx,
    children: &'a [LayoutBox],
    owner: Option<usize>,
    cb_width: f32,
    c: &mut Content<'a>,
    raw: &mut Vec<Piece<'a>>,
    last_space: &mut bool,
) {
    for b in children {
        if b.is_out_of_flow() {
            raw.push(Piece::Abs(b));
            continue;
        }
        if b.is_float() {
            raw.push(Piece::Float(b));
            continue;
        }
        match &b.kind {
            BoxKind::Text(t) => {
                let ws = b.style.white_space;
                let text = process_whitespace(t, ws, last_space);
                // Split on preserved newlines into forced breaks.
                let parts: Vec<&str> = if ws.keeps_newlines() {
                    text.split('\n').collect()
                } else {
                    vec![text.as_str()]
                };
                for (i, part) in parts.iter().enumerate() {
                    if i > 0 {
                        raw.push(Piece::Break);
                        if ws.collapses_spaces() {
                            *last_space = true;
                        }
                    }
                    let part = if ws.collapses_spaces() && i > 0 {
                        part.trim_start_matches(' ')
                    } else {
                        part
                    };
                    if part.is_empty() {
                        continue;
                    }
                    let face = ctx.face_for(&b.style);
                    let glyphs = ctx.fonts.shape(
                        face,
                        b.style.font_size,
                        part,
                        b.style.letter_spacing,
                        b.style.word_spacing,
                    );
                    c.texts.push(TextItem {
                        text: part.to_string(),
                        style: b.style.clone(),
                        face,
                        glyphs,
                        owner,
                        wraps: ws.wraps(),
                    });
                    raw.push(Piece::Text {
                        item: c.texts.len() - 1,
                        start: 0,
                        end: 0,
                        width: 0.0,
                        trailing: 0.0,
                        spaces: 0,
                    });
                }
            }
            BoxKind::LineBreak => {
                raw.push(Piece::Break);
                *last_space = true;
            }
            BoxKind::Inline => {
                let s = &b.style;
                let pad = Edges::new(
                    s.padding[0].resolve(cb_width),
                    s.padding[1].resolve(cb_width),
                    s.padding[2].resolve(cb_width),
                    s.padding[3].resolve(cb_width),
                );
                let bw = s.used_border();
                let border = Edges::new(bw[0], bw[1], bw[2], bw[3]);
                let m = |i: usize| s.margin[i].resolve(cb_width).unwrap_or(0.0);
                let margin = Edges::new(0.0, m(1), 0.0, m(3));
                c.boxes.push(InlineBoxInfo {
                    b,
                    parent: owner,
                    edges_start: margin.left + border.left + pad.left,
                    edges_end: margin.right + border.right + pad.right,
                    padding: pad,
                    border,
                    margin,
                });
                let idx = c.boxes.len() - 1;
                raw.push(Piece::Open(idx));
                collect_rec(ctx, &b.children, Some(idx), cb_width, c, raw, last_space);
                raw.push(Piece::Close(idx));
            }
            _ => {
                raw.push(Piece::Atomic(b));
                *last_space = false;
            }
        }
    }
}

/// Applies the white-space rules to one text run.
fn process_whitespace(t: &str, ws: WhiteSpace, last_space: &mut bool) -> String {
    let mut out = String::with_capacity(t.len());
    match ws {
        WhiteSpace::Normal | WhiteSpace::Nowrap | WhiteSpace::PreLine => {
            let keep_nl = ws == WhiteSpace::PreLine;
            for ch in t.chars() {
                if keep_nl && ch == '\n' {
                    // Remove spaces before a preserved newline.
                    while out.ends_with(' ') {
                        out.pop();
                    }
                    out.push('\n');
                    *last_space = true;
                } else if is_collapsible_space(ch) {
                    if !*last_space {
                        out.push(' ');
                        *last_space = true;
                    }
                } else {
                    out.push(ch);
                    *last_space = false;
                }
            }
        }
        _ => {
            let mut col = 0;
            for ch in t.chars() {
                match ch {
                    '\t' => {
                        let n = 8 - col % 8;
                        for _ in 0..n {
                            out.push(' ');
                        }
                        col += n;
                    }
                    '\n' => {
                        out.push('\n');
                        col = 0;
                    }
                    '\r' => {}
                    c => {
                        out.push(c);
                        col += 1;
                    }
                }
            }
            *last_space = out.ends_with(' ');
        }
    }
    out
}

/// Splits text into byte ranges ending at break opportunities.
fn segment(text: &str, wraps: bool) -> Vec<(usize, usize)> {
    if !wraps {
        return vec![(0, text.len())];
    }
    let mut segs = Vec::new();
    let mut start = 0;
    let bytes: Vec<(usize, char)> = text.char_indices().collect();
    let mut i = 0;
    while i < bytes.len() {
        let (pos, ch) = bytes[i];
        let next_pos = bytes.get(i + 1).map_or(text.len(), |b| b.0);
        if ch == ' ' {
            // Include the run of spaces, then break.
            let mut j = i;
            while j < bytes.len() && bytes[j].1 == ' ' {
                j += 1;
            }
            let end = bytes.get(j).map_or(text.len(), |b| b.0);
            segs.push((start, end));
            start = end;
            i = j;
            continue;
        }
        if ch == '-' && pos > start {
            let prev_alnum = bytes[i - 1].1.is_alphanumeric();
            let next_alnum = bytes.get(i + 1).is_some_and(|b| b.1.is_alphanumeric());
            if prev_alnum && next_alnum {
                segs.push((start, next_pos));
                start = next_pos;
            }
        }
        i += 1;
    }
    if start < text.len() {
        segs.push((start, text.len()));
    }
    segs
}

fn measure_range(t: &TextItem, s: usize, e: usize) -> (f32, f32, usize) {
    let mut trailing = 0.0;
    let mut spaces = 0;
    let collapsible =
        t.style.white_space.collapses_spaces() || t.style.white_space == WhiteSpace::PreWrap;
    let mut first_x = None;
    let mut end_x = 0.0;
    for g in t.glyphs.iter().filter(|g| g.cluster >= s && g.cluster < e) {
        if first_x.is_none() {
            first_x = Some(g.x);
        }
        end_x = g.x + g.advance;
        let ch = t.text[g.cluster..].chars().next().unwrap_or('x');
        if ch == ' ' {
            spaces += 1;
            if collapsible {
                trailing += g.advance;
            }
        } else {
            trailing = 0.0;
        }
    }
    // Include kerning with the following glyph by measuring to its origin.
    if let Some(next) = t.glyphs.iter().find(|g| g.cluster >= e) {
        end_x = next.x;
    }
    let width = first_x.map_or(0.0, |f| (end_x - f).max(0.0));
    (width, trailing, spaces)
}

/// Minimum and maximum content widths of inline content.
pub(crate) fn intrinsic(ctx: &LayoutCtx, children: &[LayoutBox]) -> (f32, f32) {
    let content = collect(ctx, children, 0.0);
    let mut min: f32 = 0.0;
    let mut max: f32 = 0.0;
    let mut line: f32 = 0.0;
    let mut word: f32 = 0.0;
    let mut word_trailing: f32 = 0.0;
    for (p, breakable) in &content.pieces {
        match p {
            Piece::Break => {
                max = max.max(line - word_trailing);
                min = min.max(word - word_trailing);
                line = 0.0;
                word = 0.0;
                word_trailing = 0.0;
                continue;
            }
            Piece::Atomic(b) => {
                let (amin, amax) = ctx.intrinsic_outer(b);
                min = min.max(word - word_trailing);
                min = min.max(amin);
                line += amax;
                word = 0.0;
                word_trailing = 0.0;
                continue;
            }
            Piece::Text { trailing, .. } => {
                let w = content.piece_width(p);
                word += w;
                line += w;
                word_trailing = *trailing;
            }
            Piece::Open(_) | Piece::Close(_) => {
                let w = content.piece_width(p);
                word += w;
                line += w;
                word_trailing = 0.0;
            }
            Piece::Float(b) => {
                let (fmin, fmax) = ctx.intrinsic_outer(b);
                min = min.max(fmin);
                line += fmax;
            }
            Piece::Abs(_) => {}
        }
        if *breakable {
            min = min.max(word - word_trailing);
            word = 0.0;
        }
    }
    max = max.max(line - word_trailing);
    min = min.max(word - word_trailing);
    (min, max)
}

/// Result of laying out an inline formatting context.
pub(crate) struct InlineResult {
    pub lines: Vec<Fragment>,
    pub height: f32,
    pub first_baseline: Option<f32>,
}

struct Placed<'a> {
    piece: usize,
    x: f32,
    width: f32,
    /// For atomics: the laid out fragment.
    frag: Option<Fragment>,
    _p: std::marker::PhantomData<&'a ()>,
}

struct VMetrics {
    ascent: f32,
    descent: f32,
    half_leading: f32,
}

fn vmetrics(m: &Metrics, style: &ComputedStyle) -> VMetrics {
    let content = m.ascent + m.descent;
    let lh = match style.line_height {
        corbel_style::LineHeight::Normal => content + m.line_gap,
        l => l.resolve(style.font_size),
    };
    VMetrics {
        ascent: m.ascent,
        descent: m.descent,
        half_leading: (lh - content) / 2.0,
    }
}

/// Lays out inline content into line boxes.
#[allow(clippy::too_many_arguments)]
pub(crate) fn layout_inline<'a>(
    ctx: &LayoutCtx<'a>,
    container: &'a LayoutBox,
    width: f32,
    bfc: &mut BlockCtx,
    floats: &mut FloatCtx,
    out_floats: &mut Vec<Fragment>,
    cb_height: Option<f32>,
) -> InlineResult {
    let style = &container.style;
    let content = collect(ctx, &container.children, width);
    let root_face = ctx.face_for(style);
    let root_m = ctx.fonts.metrics(root_face, style.font_size);
    let root_v = vmetrics(&root_m, style);
    let strut_h = root_v.ascent + root_v.descent + 2.0 * root_v.half_leading;

    let mut lines: Vec<Fragment> = Vec::new();
    let mut y = 0.0f32;
    let mut i = 0;
    let n = content.pieces.len();
    let mut first_line = true;
    let mut open_stack: Vec<usize> = Vec::new();
    let mut first_baseline = None;
    let indent = style.text_indent.resolve(width);

    while i < n {
        // Available space for this line, avoiding floats.
        let (mut left, mut right) =
            floats.line_edges(bfc.origin_y + y, strut_h, bfc.origin_x, width);
        let line_indent = if first_line { indent } else { 0.0 };
        let mut placed: Vec<Placed> = Vec::new();
        let mut x = 0.0f32;
        let mut had_content = false;
        let mut forced = false;
        let line_start_stack = open_stack.clone();
        let mut pending_floats: Vec<&LayoutBox> = Vec::new();
        let mut avail = right - left - line_indent;
        // Place groups of pieces that cannot be split.
        'fill: while i < n {
            // Find the extent of the next unbreakable group.
            let mut j = i;
            let mut gw = 0.0;
            let mut gtrail = 0.0;
            let mut atomics: Vec<(usize, Fragment)> = Vec::new();
            loop {
                let (p, brk) = &content.pieces[j];
                match p {
                    Piece::Break => {
                        if j == i {
                            j += 1;
                            forced = true;
                            i = j;
                            break 'fill;
                        }
                        break;
                    }
                    Piece::Atomic(b) => {
                        let f = layout_atomic_inline(ctx, b, width, cb_height);
                        gw += f.outer_width();
                        gtrail = 0.0;
                        atomics.push((j, f));
                    }
                    Piece::Text { trailing, .. } => {
                        gw += content.piece_width(p);
                        gtrail = *trailing;
                    }
                    Piece::Float(_) | Piece::Abs(_) => {}
                    _ => {
                        gw += content.piece_width(p);
                    }
                }
                j += 1;
                if *brk || j >= n {
                    break;
                }
                if matches!(content.pieces[j].0, Piece::Break) {
                    break;
                }
            }
            // Leading collapsible spaces at the start of a line are dropped.
            let fits = x + gw - gtrail <= avail + 0.01;
            if !fits && had_content {
                // Put back any atomics we laid out; they are laid out again.
                break 'fill;
            }
            if !fits && !had_content && floats.has_floats() && left + (width - right) > 0.0 {
                // Try below the next float.
                if let Some(ny) = floats.next_bottom(bfc.origin_y + y) {
                    y = ny - bfc.origin_y;
                    let e = floats.line_edges(bfc.origin_y + y, strut_h, bfc.origin_x, width);
                    left = e.0;
                    right = e.1;
                    avail = right - left - line_indent;
                    continue 'fill;
                }
            }
            let mut atomics = atomics.into_iter().peekable();
            for k in i..j {
                let p = &content.pieces[k].0;
                match p {
                    Piece::Float(b) => {
                        if had_content {
                            pending_floats.push(b);
                        } else {
                            let f = layout_float(ctx, b, width, cb_height, bfc, floats, y);
                            out_floats.push(f);
                            let e =
                                floats.line_edges(bfc.origin_y + y, strut_h, bfc.origin_x, width);
                            left = e.0;
                            right = e.1;
                            avail = right - left - line_indent;
                        }
                        continue;
                    }
                    Piece::Abs(_) => {
                        placed.push(Placed {
                            piece: k,
                            x,
                            width: 0.0,
                            frag: None,
                            _p: Default::default(),
                        });
                        continue;
                    }
                    _ => {}
                }
                let mut w = content.piece_width(p);
                let mut frag = None;
                if let Piece::Atomic(_) = p {
                    if let Some((_, f)) = atomics.next_if(|(idx, _)| *idx == k) {
                        w = f.outer_width();
                        frag = Some(f);
                    }
                    had_content = true;
                }
                if let Piece::Text { .. } = p {
                    had_content = true;
                }
                if let Piece::Open(b) | Piece::Close(b) = p {
                    if content.boxes[*b].edges_start + content.boxes[*b].edges_end > 0.0 {
                        had_content = true;
                    }
                    if matches!(p, Piece::Open(_)) {
                        open_stack.push(*b);
                    } else if let Some(pos) = open_stack.iter().rposition(|x| x == b) {
                        open_stack.truncate(pos);
                    }
                }
                placed.push(Placed {
                    piece: k,
                    x,
                    width: w,
                    frag,
                    _p: Default::default(),
                });
                x += w;
            }
            i = j;
            if i < n && matches!(content.pieces[i].0, Piece::Break) {
                i += 1;
                forced = true;
                break 'fill;
            }
        }
        // Trim trailing collapsible spaces.
        let mut line_w = x;
        for pl in placed.iter_mut().rev() {
            match &content.pieces[pl.piece].0 {
                Piece::Text {
                    trailing, width, ..
                } => {
                    let t = trailing.min(*width);
                    if t > 0.0 {
                        pl.width -= t;
                        line_w -= t;
                    }
                    if t < *width {
                        break;
                    }
                }
                Piece::Close(_) | Piece::Abs(_) => continue,
                _ => break,
            }
        }
        let has_text = placed.iter().any(|p| match &content.pieces[p.piece].0 {
            Piece::Text { .. } => p.width > 0.0,
            Piece::Atomic(_) => true,
            Piece::Open(b) | Piece::Close(b) => {
                content.boxes[*b].edges_start + content.boxes[*b].edges_end > 0.0
            }
            _ => false,
        });
        if !has_text && !forced {
            // Only abs placeholders or collapsed spaces: no line box.
            for pl in &placed {
                if let Piece::Abs(b) = &content.pieces[pl.piece].0 {
                    let mut ph = ctx.placeholder(b);
                    ph.rect.y = y;
                    ph.rect.x = left;
                    out_floats.push(ph);
                }
            }
            for b in pending_floats {
                let f = layout_float(ctx, b, width, cb_height, bfc, floats, y);
                out_floats.push(f);
            }
            if i >= n {
                break;
            }
            continue;
        }
        // Alignment.
        let avail_w = right - left - line_indent;
        let last_line = forced || i >= n;
        let align = match style.text_align {
            TextAlign::Left | TextAlign::Start => 0.0,
            TextAlign::Right | TextAlign::End => 1.0,
            TextAlign::Center => 0.5,
            TextAlign::Justify => 0.0,
        };
        let extra = (avail_w - line_w).max(0.0);
        let mut offset = left + line_indent + extra * align;
        if avail_w < line_w && align > 0.0 {
            offset = left + line_indent;
        }
        let mut justify_per_space = 0.0;
        if style.text_align == TextAlign::Justify && !last_line {
            let spaces: usize = placed
                .iter()
                .enumerate()
                .filter(|(idx, _)| *idx + 1 < placed.len())
                .map(|(_, p)| match &content.pieces[p.piece].0 {
                    Piece::Text {
                        spaces, trailing, ..
                    } if *trailing > 0.0 => *spaces,
                    _ => 0,
                })
                .sum();
            if spaces > 0 {
                justify_per_space = extra / spaces as f32;
            }
        }
        if justify_per_space > 0.0 {
            let mut shift = 0.0;
            let count = placed.len();
            for (idx, p) in placed.iter_mut().enumerate() {
                p.x += shift;
                if idx + 1 < count {
                    if let Piece::Text {
                        spaces, trailing, ..
                    } = &content.pieces[p.piece].0
                    {
                        if *trailing > 0.0 {
                            let add = justify_per_space * *spaces as f32;
                            p.width += add;
                            shift += add;
                        }
                    }
                }
            }
        }

        let line = build_line(
            ctx,
            &content,
            &mut placed,
            &line_start_stack,
            style,
            &root_v,
            offset,
            width,
        );
        let mut line = line;
        line.rect.y = y;
        if first_baseline.is_none() {
            first_baseline = line.baseline.map(|b| b + y);
        }
        y += line.rect.h;
        lines.push(line);
        first_line = false;
        for b in pending_floats {
            let f = layout_float(ctx, b, width, cb_height, bfc, floats, y);
            out_floats.push(f);
        }
    }
    InlineResult {
        lines,
        height: y,
        first_baseline,
    }
}

struct BoxV {
    /// Baseline offset relative to the line's root baseline (positive = down).
    shift: f32,
    v: VMetrics,
    metrics: Metrics,
}

#[allow(clippy::too_many_arguments)]
fn build_line<'a>(
    ctx: &LayoutCtx<'a>,
    content: &Content<'a>,
    placed: &mut [Placed],
    start_stack: &[usize],
    root_style: &Rc<ComputedStyle>,
    root_v: &VMetrics,
    offset: f32,
    width: f32,
) -> Fragment {
    // Vertical metrics of every inline box used on this line.
    let mut bv: Vec<Option<BoxV>> = (0..content.boxes.len()).map(|_| None).collect();
    let root_face = ctx.face_for(root_style);
    let root_metrics = ctx.fonts.metrics(root_face, root_style.font_size);
    fn compute(
        ctx: &LayoutCtx,
        content: &Content,
        bv: &mut Vec<Option<BoxV>>,
        idx: usize,
        root_metrics: &Metrics,
        root_size: f32,
    ) -> f32 {
        if let Some(b) = &bv[idx] {
            return b.shift;
        }
        let info = &content.boxes[idx];
        let style = &info.b.style;
        let (parent_shift, parent_m, parent_size) = match info.parent {
            Some(p) => {
                let s = compute(ctx, content, bv, p, root_metrics, root_size);
                let pb = bv[p].as_ref().map(|b| b.metrics).unwrap_or(*root_metrics);
                (s, pb, content.boxes[p].b.style.font_size)
            }
            None => (0.0, *root_metrics, root_size),
        };
        let face = ctx.face_for(style);
        let m = ctx.fonts.metrics(face, style.font_size);
        let v = vmetrics(&m, style);
        let own = match style.vertical_align {
            VerticalAlign::Baseline | VerticalAlign::Top | VerticalAlign::Bottom => 0.0,
            VerticalAlign::Sub => parent_size * 0.2,
            VerticalAlign::Super => -parent_size * 0.35,
            VerticalAlign::TextTop => m.ascent - parent_m.ascent,
            VerticalAlign::TextBottom => parent_m.descent - m.descent,
            VerticalAlign::Middle => -(parent_m.x_height / 2.0) + (m.ascent - m.descent) / 2.0,
            VerticalAlign::Length(l) => -l,
        };
        let shift = parent_shift + own;
        bv[idx] = Some(BoxV {
            shift,
            v,
            metrics: m,
        });
        shift
    }
    for i in 0..content.boxes.len() {
        let used = placed.iter().any(|p| match &content.pieces[p.piece].0 {
            Piece::Open(b) | Piece::Close(b) => *b == i,
            Piece::Text { item, .. } => content.texts[*item].owner == Some(i),
            _ => false,
        }) || start_stack.contains(&i);
        if used {
            compute(
                ctx,
                content,
                &mut bv,
                i,
                &root_metrics,
                root_style.font_size,
            );
        }
    }
    // Line extent relative to the root baseline.
    let mut top = -(root_v.ascent + root_v.half_leading);
    let mut bottom = root_v.descent + root_v.half_leading;
    for b in bv.iter().flatten() {
        top = top.min(b.shift - b.v.ascent - b.v.half_leading);
        bottom = bottom.max(b.shift + b.v.descent + b.v.half_leading);
    }
    // Atomic inlines.
    let mut deferred_top_bottom = Vec::new();
    for (k, p) in placed.iter().enumerate() {
        if let (Piece::Atomic(b), Some(f)) = (&content.pieces[p.piece].0, &p.frag) {
            let parent_shift = atomic_parent_shift(content, p.piece, &bv);
            let h = f.outer_height();
            let base = f.baseline.map(|b| b + f.margin.top).unwrap_or(h);
            match b.style.vertical_align {
                VerticalAlign::Top | VerticalAlign::Bottom => deferred_top_bottom.push(k),
                VerticalAlign::Middle => {
                    let mid = parent_shift - root_metrics.x_height / 2.0;
                    top = top.min(mid - h / 2.0);
                    bottom = bottom.max(mid + h / 2.0);
                }
                _ => {
                    let shift = parent_shift + atomic_own_shift(&b.style, root_style.font_size);
                    top = top.min(shift - base);
                    bottom = bottom.max(shift - base + h);
                }
            }
        }
    }
    let mut line_h = bottom - top;
    for &k in &deferred_top_bottom {
        if let Some(f) = &placed[k].frag {
            line_h = line_h.max(f.outer_height());
        }
    }
    let baseline = -top;

    let mut line = Fragment::new(FragmentKind::Line, root_style.clone(), None);
    line.rect = Rect::new(0.0, 0.0, width, line_h);
    line.baseline = Some(baseline);

    // Build children with nesting. Each open inline box collects children
    // in line coordinates, converted at the end.
    struct Open {
        idx: usize,
        frag: Fragment,
        x0: f32,
        children: Vec<Fragment>,
    }
    let mut stack: Vec<Open> = Vec::new();
    let mut root_children: Vec<Fragment> = Vec::new();
    let make_open = |idx: usize, x0: f32, starts: bool| -> Open {
        let mut f = Fragment::new(
            FragmentKind::Inline,
            content.boxes[idx].b.style.clone(),
            content.boxes[idx].b.node,
        );
        f.inline_edges = (starts, true);
        Open {
            idx,
            frag: f,
            x0,
            children: Vec::new(),
        }
    };
    fn close(
        o: Open,
        x1: f32,
        ends: bool,
        content: &Content,
        bv: &[Option<BoxV>],
        baseline: f32,
    ) -> Fragment {
        let info = &content.boxes[o.idx];
        let mut f = o.frag;
        f.inline_edges.1 = ends;
        let (shift, asc, desc) = match &bv[o.idx] {
            Some(b) => (b.shift, b.v.ascent, b.v.descent),
            None => (0.0, 0.0, 0.0),
        };
        let mut border = info.border;
        let mut padding = info.padding;
        let mut margin = info.margin;
        if !f.inline_edges.0 {
            border.left = 0.0;
            padding.left = 0.0;
            margin.left = 0.0;
        }
        if !ends {
            border.right = 0.0;
            padding.right = 0.0;
            margin.right = 0.0;
        }
        let x = o.x0 + margin.left;
        let w = (x1 - margin.right - x).max(0.0);
        let y = baseline + shift - asc - padding.top - border.top;
        let h = asc + desc + padding.vertical() + border.vertical();
        f.rect = Rect::new(x, y, w, h);
        f.border = border;
        f.padding = padding;
        f.margin = margin;
        f.baseline = Some(asc + padding.top + border.top);
        for mut c in o.children {
            c.rect.x -= x;
            c.rect.y -= y;
            f.children.push(c);
        }
        f
    }
    for &idx in start_stack {
        let x0 = placed.first().map_or(0.0, |p| p.x) + offset;
        stack.push(make_open(idx, x0, false));
    }
    let count = placed.len();
    #[allow(clippy::needless_range_loop)]
    for k in 0..count {
        let x = placed[k].x + offset;
        let w = placed[k].width;
        let piece = &content.pieces[placed[k].piece].0;
        match piece {
            Piece::Open(idx) => stack.push(make_open(*idx, x, true)),
            Piece::Close(idx) => {
                // Close boxes down to and including idx.
                while let Some(o) = stack.pop() {
                    let this = o.idx;
                    let f = close(o, x + w, this == *idx, content, &bv, baseline);
                    match stack.last_mut() {
                        Some(parent) => parent.children.push(f),
                        None => root_children.push(f),
                    }
                    if this == *idx {
                        break;
                    }
                }
            }
            Piece::Text {
                item, start, end, ..
            } => {
                let t = &content.texts[*item];
                let m = ctx.fonts.metrics(t.face, t.style.font_size);
                let shift = t
                    .owner
                    .and_then(|o| bv[o].as_ref())
                    .map_or(0.0, |b| b.shift);
                let base_x = t
                    .glyphs
                    .iter()
                    .find(|g| g.cluster >= *start)
                    .map_or(0.0, |g| g.x);
                let glyphs: Vec<ShapedGlyph> = t
                    .glyphs
                    .iter()
                    .filter(|g| g.cluster >= *start && g.cluster < *end)
                    .map(|g| ShapedGlyph {
                        x: g.x - base_x,
                        cluster: g.cluster - start,
                        ..*g
                    })
                    .collect();
                let mut f = Fragment::new(
                    FragmentKind::Text(TextRun {
                        text: t.text[*start..*end].to_string(),
                        glyphs,
                        face: t.face,
                        size: t.style.font_size,
                        baseline: m.ascent,
                    }),
                    t.style.clone(),
                    None,
                );
                f.rect = Rect::new(x, baseline + shift - m.ascent, w, m.ascent + m.descent);
                f.baseline = Some(m.ascent);
                match stack.last_mut() {
                    Some(parent) => parent.children.push(f),
                    None => root_children.push(f),
                }
            }
            Piece::Atomic(b) => {
                if let Some(mut f) = placed[k].frag.take() {
                    let parent_shift = atomic_parent_shift(content, placed[k].piece, &bv);
                    let h = f.outer_height();
                    let base = f.baseline.map(|bb| bb + f.margin.top).unwrap_or(h);
                    let top_margin_edge = match b.style.vertical_align {
                        VerticalAlign::Top => 0.0,
                        VerticalAlign::Bottom => line_h - h,
                        VerticalAlign::Middle => {
                            baseline + parent_shift - root_metrics.x_height / 2.0 - h / 2.0
                        }
                        _ => {
                            baseline
                                + parent_shift
                                + atomic_own_shift(&b.style, root_style.font_size)
                                - base
                        }
                    };
                    f.rect.x = x + f.margin.left;
                    f.rect.y = top_margin_edge + f.margin.top;
                    let (dx, dy) = relative_offset(&f.style, width, None);
                    f.rect.x += dx;
                    f.rect.y += dy;
                    match stack.last_mut() {
                        Some(parent) => parent.children.push(f),
                        None => root_children.push(f),
                    }
                }
            }
            Piece::Abs(b) => {
                let mut ph = ctx.placeholder(b);
                ph.rect.x = x;
                ph.rect.y = 0.0;
                match stack.last_mut() {
                    Some(parent) => parent.children.push(ph),
                    None => root_children.push(ph),
                }
            }
            _ => {}
        }
    }
    // Boxes still open continue on the next line.
    let end_x = placed.last().map_or(offset, |p| p.x + p.width + offset);
    while let Some(o) = stack.pop() {
        let f = close(o, end_x, false, content, &bv, baseline);
        match stack.last_mut() {
            Some(parent) => parent.children.push(f),
            None => root_children.push(f),
        }
    }
    // Relative positioning of inline boxes.
    for c in root_children.iter_mut() {
        apply_inline_relative(c, width);
    }
    line.children = root_children;
    line
}

fn apply_inline_relative(f: &mut Fragment, width: f32) {
    if matches!(f.kind, FragmentKind::Inline) {
        let (dx, dy) = relative_offset(&f.style, width, None);
        f.rect.x += dx;
        f.rect.y += dy;
        for c in f.children.iter_mut() {
            apply_inline_relative(c, width);
        }
    }
}

fn atomic_own_shift(style: &ComputedStyle, parent_size: f32) -> f32 {
    match style.vertical_align {
        VerticalAlign::Sub => parent_size * 0.2,
        VerticalAlign::Super => -parent_size * 0.35,
        VerticalAlign::Length(l) => -l,
        _ => 0.0,
    }
}

fn atomic_parent_shift(content: &Content, piece: usize, bv: &[Option<BoxV>]) -> f32 {
    // The innermost open box before this piece.
    let mut depth: Vec<usize> = Vec::new();
    for (p, _) in content.pieces.iter().take(piece) {
        match p {
            Piece::Open(i) => depth.push(*i),
            Piece::Close(i) => {
                if let Some(pos) = depth.iter().rposition(|x| x == i) {
                    depth.truncate(pos);
                }
            }
            _ => {}
        }
    }
    depth
        .last()
        .and_then(|&i| bv[i].as_ref())
        .map_or(0.0, |b| b.shift)
}
