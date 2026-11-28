//! Block layout: the block formatting context with margin collapsing,
//! floats, replaced elements, shrink-to-fit sizing, intrinsic sizes,
//! relative and absolute positioning, and list markers.

use crate::boxtree::{BoxKind, LayoutBox};
use crate::fragment::{Edges, Fragment, FragmentKind, Rect, TextRun};
use crate::{flex, inline, table};
use corbel_style::{BoxSizing, Clear, ComputedStyle, Float, Overflow, Position, Size};
use corbel_text::{FaceChoice, FontSet};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

type CacheKey = (usize, u32, u32, u32, u32, bool);

/// Shared state for one layout pass.
pub struct LayoutCtx<'a> {
    pub fonts: &'static FontSet,
    pub viewport: (f32, f32),
    intrinsic_cache: RefCell<HashMap<usize, (f32, f32)>>,
    /// Boxes referenced by placeholder fragments, indexed by placeholder id.
    abs_boxes: RefCell<Vec<&'a LayoutBox>>,
    /// Results of independent layouts (flex items, cells, atomics...).
    layout_cache: RefCell<HashMap<CacheKey, (Fragment, CollapsedMargin, CollapsedMargin)>>,
}

impl<'a> LayoutCtx<'a> {
    pub fn new(viewport: (f32, f32)) -> Self {
        LayoutCtx {
            fonts: FontSet::shared(),
            viewport,
            intrinsic_cache: RefCell::new(HashMap::new()),
            abs_boxes: RefCell::new(Vec::new()),
            layout_cache: RefCell::new(HashMap::new()),
        }
    }

    pub fn face_for(&self, s: &ComputedStyle) -> FaceChoice {
        self.fonts
            .select(&s.font_family, s.is_bold(), s.is_italic())
    }

    /// Creates a placeholder fragment marking the static position of an
    /// absolutely positioned box. The box is laid out later by its
    /// containing block, which finds the placeholder in its fragment tree.
    pub(crate) fn placeholder(&self, b: &'a LayoutBox) -> Fragment {
        let mut boxes = self.abs_boxes.borrow_mut();
        boxes.push(b);
        Fragment::new(
            FragmentKind::Placeholder(boxes.len() - 1),
            b.style.clone(),
            None,
        )
    }

    fn abs_box(&self, id: usize) -> Option<&'a LayoutBox> {
        self.abs_boxes.borrow().get(id).copied()
    }

    /// Min/max content widths of the border box.
    pub fn intrinsic(&self, b: &LayoutBox) -> (f32, f32) {
        let key = b as *const LayoutBox as usize;
        if let Some(v) = self.intrinsic_cache.borrow().get(&key) {
            return *v;
        }
        let v = compute_intrinsic(self, b);
        self.intrinsic_cache.borrow_mut().insert(key, v);
        v
    }

    /// Min-content width of the border box, ignoring the box's own `width`
    /// (the content size suggestion used for flex items).
    pub fn content_min(&self, b: &LayoutBox) -> f32 {
        let key = (b as *const LayoutBox as usize) ^ 1;
        if let Some(v) = self.intrinsic_cache.borrow().get(&key) {
            return v.0;
        }
        let v = compute_intrinsic_inner(self, b, true);
        self.intrinsic_cache.borrow_mut().insert(key, v);
        v.0
    }

    /// Intrinsic widths including fixed margins.
    pub fn intrinsic_outer(&self, b: &LayoutBox) -> (f32, f32) {
        let (min, max) = self.intrinsic(b);
        let m = |i: usize| match b.style.margin[i] {
            Size::Lp(l) => l.px,
            Size::Auto => 0.0,
        };
        let mh = m(1) + m(3);
        (min + mh, max + mh)
    }
}

/// Collapsible margins: the largest positive and most negative value.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CollapsedMargin {
    pos: f32,
    neg: f32,
}

impl CollapsedMargin {
    pub fn new(v: f32) -> Self {
        let mut m = CollapsedMargin::default();
        m.add(v);
        m
    }
    fn add(&mut self, v: f32) {
        if v >= 0.0 {
            self.pos = self.pos.max(v);
        } else {
            self.neg = self.neg.min(v);
        }
    }
    pub fn adjoin(&mut self, o: CollapsedMargin) {
        self.pos = self.pos.max(o.pos);
        self.neg = self.neg.min(o.neg);
    }
    pub fn resolve(&self) -> f32 {
        self.pos + self.neg
    }
}

/// Floats placed in one block formatting context (BFC coordinates).
#[derive(Default)]
pub struct FloatCtx {
    floats: Vec<(Rect, bool)>,
}

impl FloatCtx {
    pub fn has_floats(&self) -> bool {
        !self.floats.is_empty()
    }

    /// Left and right edges available to a line at `y`..`y+h`, relative to a
    /// container whose content box starts at `origin_x` and is `width` wide.
    pub fn line_edges(&self, y: f32, h: f32, origin_x: f32, width: f32) -> (f32, f32) {
        let mut left = 0.0f32;
        let mut right = width;
        for (r, is_left) in &self.floats {
            if r.y < y + h.max(0.01) && r.bottom() > y {
                if *is_left {
                    left = left.max(r.right() - origin_x);
                } else {
                    right = right.min(r.x - origin_x);
                }
            }
        }
        (left.min(width), right.max(left.min(width)))
    }

    /// The smallest float bottom below `y`.
    pub fn next_bottom(&self, y: f32) -> Option<f32> {
        self.floats
            .iter()
            .map(|(r, _)| r.bottom())
            .filter(|&b| b > y + 0.01)
            .fold(None, |acc: Option<f32>, b| {
                Some(acc.map_or(b, |a| a.min(b)))
            })
    }

    /// Bottom edge for `clear`.
    pub fn clear_y(&self, clear: Clear) -> Option<f32> {
        self.floats
            .iter()
            .filter(|(_, l)| match clear {
                Clear::Left => *l,
                Clear::Right => !*l,
                Clear::Both => true,
                Clear::None => false,
            })
            .map(|(r, _)| r.bottom())
            .fold(None, |acc: Option<f32>, b| {
                Some(acc.map_or(b, |a| a.max(b)))
            })
    }

    pub fn bottom(&self) -> f32 {
        self.floats
            .iter()
            .map(|(r, _)| r.bottom())
            .fold(0.0, f32::max)
    }

    /// Places a float of margin-box size `w`x`h` at or below `y`.
    fn place(
        &mut self,
        left_side: bool,
        w: f32,
        h: f32,
        y: f32,
        origin_x: f32,
        width: f32,
    ) -> (f32, f32) {
        let mut y = y;
        for _ in 0..1000 {
            let (l, r) = self.line_edges(y, h, origin_x, width);
            if r - l >= w - 0.01 || (l <= 0.0 && r >= width) {
                let x = if left_side {
                    origin_x + l
                } else {
                    origin_x + r - w
                };
                self.floats.push((Rect::new(x, y, w, h), left_side));
                return (x, y);
            }
            match self.next_bottom(y) {
                Some(ny) => y = ny,
                None => break,
            }
        }
        let x = if left_side {
            origin_x
        } else {
            origin_x + width - w
        };
        self.floats.push((Rect::new(x, y, w, h), left_side));
        (x, y)
    }
}

/// Position of a container's content box in BFC coordinates.
#[derive(Clone, Copy, Debug, Default)]
pub struct BlockCtx {
    pub origin_x: f32,
    pub origin_y: f32,
}

/// Result of laying out a block-level box.
pub struct BlockOut {
    pub frag: Fragment,
    /// Collapsed top margin (own margin plus any collapsing child margins).
    pub mt: CollapsedMargin,
    pub mb: CollapsedMargin,
    /// Top and bottom margins collapse through the box.
    pub through: bool,
}

/// Used margin, border and padding.
#[derive(Clone, Copy, Debug)]
pub struct BoxMetrics {
    pub margin: Edges,
    pub auto: [bool; 4],
    pub border: Edges,
    pub padding: Edges,
}

impl BoxMetrics {
    pub fn bp_h(&self) -> f32 {
        self.border.horizontal() + self.padding.horizontal()
    }
    pub fn bp_v(&self) -> f32 {
        self.border.vertical() + self.padding.vertical()
    }
}

/// Resolves margins, borders and padding against the containing block width.
pub fn box_metrics(s: &ComputedStyle, cb_w: f32) -> BoxMetrics {
    let mut auto = [false; 4];
    let mut m = [0.0f32; 4];
    for i in 0..4 {
        match s.margin[i] {
            Size::Auto => auto[i] = true,
            Size::Lp(l) => m[i] = l.resolve(cb_w),
        }
    }
    let b = s.used_border();
    let p: Vec<f32> = s.padding.iter().map(|l| l.resolve(cb_w).max(0.0)).collect();
    BoxMetrics {
        margin: Edges::new(m[0], m[1], m[2], m[3]),
        auto,
        border: Edges::new(b[0], b[1], b[2], b[3]),
        padding: Edges::new(p[0], p[1], p[2], p[3]),
    }
}

/// Converts a specified width/height to a content-box size.
fn to_content(s: &ComputedStyle, v: f32, bp: f32) -> f32 {
    match s.box_sizing {
        BoxSizing::BorderBox => (v - bp).max(0.0),
        BoxSizing::ContentBox => v.max(0.0),
    }
}

/// Clamps a content width by min-width and max-width.
pub fn clamp_width(s: &ComputedStyle, w: f32, cb_w: f32, bp: f32) -> f32 {
    let mut w = w;
    if let Some(max) = s.max_width {
        w = w.min(to_content(s, max.resolve(cb_w), bp));
    }
    if let Some(min) = s.min_width.resolve(cb_w) {
        w = w.max(to_content(s, min, bp));
    }
    w.max(0.0)
}

/// Clamps a content height by min-height and max-height.
pub fn clamp_height(s: &ComputedStyle, h: f32, cb_h: Option<f32>, bp: f32) -> f32 {
    let mut h = h;
    if let Some(max) = s.max_height {
        if cb_h.is_some() || !max.has_pct() {
            h = h.min(to_content(s, max.resolve_opt(cb_h), bp));
        }
    }
    if let Some(min) = s.min_height.resolve_opt(cb_h) {
        h = h.max(to_content(s, min, bp));
    }
    h.max(0.0)
}

/// Specified content width, if not auto.
pub fn specified_width(s: &ComputedStyle, cb_w: f32, bp: f32) -> Option<f32> {
    s.width.resolve(cb_w).map(|w| to_content(s, w, bp))
}

/// Specified content height, if definite.
pub fn specified_height(s: &ComputedStyle, cb_h: Option<f32>, bp: f32) -> Option<f32> {
    s.height.resolve_opt(cb_h).map(|h| to_content(s, h, bp))
}

/// Offset for `position: relative` (and sticky, treated as relative).
pub fn relative_offset(s: &ComputedStyle, cb_w: f32, cb_h: Option<f32>) -> (f32, f32) {
    if !matches!(s.position, Position::Relative | Position::Sticky) {
        return (0.0, 0.0);
    }
    let left = s.inset[3].resolve(cb_w);
    let right = s.inset[1].resolve(cb_w);
    let top = s.inset[0].resolve_opt(cb_h);
    let bottom = s.inset[2].resolve_opt(cb_h);
    let dx = match (left, right) {
        (Some(l), _) => l,
        (None, Some(r)) => -r,
        _ => 0.0,
    };
    let dy = match (top, bottom) {
        (Some(t), _) => t,
        (None, Some(b)) => -b,
        _ => 0.0,
    };
    if s.position == Position::Sticky {
        return (0.0, 0.0);
    }
    (dx, dy)
}

/// Options for laying out a block-level box.
#[derive(Clone, Copy, Default)]
pub struct BlockOpts {
    /// Border-box width chosen by the parent (flex, table, shrink-to-fit).
    pub force_width: Option<f32>,
    /// Border-box height chosen by the parent.
    pub force_height: Option<f32>,
    /// The box is a flex item or table cell: do not resolve auto margins.
    pub no_auto_margins: bool,
    /// The box is the root element (always a BFC root).
    pub is_root: bool,
}

/// Lays out any block-level box. `pos` is the BFC position of the top of
/// the box's margin area.
pub fn layout_block_level<'a>(
    ctx: &LayoutCtx<'a>,
    b: &'a LayoutBox,
    cb_w: f32,
    cb_h: Option<f32>,
    pos: (f32, f32),
    floats: &mut FloatCtx,
    opts: BlockOpts,
) -> BlockOut {
    let cacheable = opts.no_auto_margins && pos == (0.0, 0.0) && !floats.has_floats();
    let key = (
        b as *const LayoutBox as usize,
        cb_w.to_bits(),
        cb_h.map_or(u32::MAX, f32::to_bits),
        opts.force_width.map_or(u32::MAX, f32::to_bits),
        opts.force_height.map_or(u32::MAX, f32::to_bits),
        opts.is_root,
    );
    if cacheable {
        if let Some((f, mt, mb)) = ctx.layout_cache.borrow().get(&key) {
            return BlockOut {
                frag: f.clone(),
                mt: *mt,
                mb: *mb,
                through: false,
            };
        }
    }
    let mut out = match b.kind {
        BoxKind::Flex => flex::layout_flex(ctx, b, cb_w, cb_h, opts),
        BoxKind::Table => table::layout_table(ctx, b, cb_w, cb_h, opts),
        BoxKind::Image(_) => layout_replaced(ctx, b, cb_w, cb_h, opts),
        _ => layout_block(ctx, b, cb_w, cb_h, pos, floats, opts),
    };
    if b.style.position != Position::Static {
        layout_absolutes(ctx, &mut out.frag, false);
    }
    if cacheable {
        ctx.layout_cache
            .borrow_mut()
            .insert(key, (out.frag.clone(), out.mt, out.mb));
    }
    out
}

/// Lays out the root element inside the initial containing block.
pub fn layout_root<'a>(ctx: &LayoutCtx<'a>, root: &'a LayoutBox) -> Fragment {
    let (vw, vh) = ctx.viewport;
    let mut floats = FloatCtx::default();
    let opts = BlockOpts {
        is_root: true,
        ..Default::default()
    };
    let r = layout_block_level(ctx, root, vw, Some(vh), (0.0, 0.0), &mut floats, opts);
    let mut vp = Fragment::new(
        FragmentKind::Viewport,
        Rc::new(ComputedStyle::initial()),
        None,
    );
    let mut html = r.frag;
    // The root's margins do not collapse with anything.
    html.rect.x = html.margin.left;
    html.rect.y = html.margin.top;
    let content_h = html.rect.bottom() + html.margin.bottom;
    vp.rect = Rect::new(0.0, 0.0, vw, vh.max(content_h).max(floats.bottom()));
    vp.children.push(html);
    layout_absolutes(ctx, &mut vp, true);
    vp
}

fn establishes_bfc(b: &LayoutBox) -> bool {
    b.style.establishes_bfc() || matches!(b.kind, BoxKind::InlineBlock | BoxKind::TableCell { .. })
}

/// Block container layout.
fn layout_block<'a>(
    ctx: &LayoutCtx<'a>,
    b: &'a LayoutBox,
    cb_w: f32,
    cb_h: Option<f32>,
    pos: (f32, f32),
    outer_floats: &mut FloatCtx,
    opts: BlockOpts,
) -> BlockOut {
    let s = &b.style;
    let mut m = box_metrics(s, cb_w);
    let bp_h = m.bp_h();
    let bp_v = m.bp_v();
    let is_bfc = opts.is_root || opts.no_auto_margins || establishes_bfc(b);

    // A BFC root next to floats is narrowed to avoid them.
    let mut float_shift = 0.0;
    let mut avail_w = cb_w;
    if is_bfc && outer_floats.has_floats() && opts.force_width.is_none() {
        let (l, r) = outer_floats.line_edges(pos.1, 1.0, pos.0, cb_w);
        float_shift = l;
        avail_w = (r - l).max(0.0);
    }

    // Width.
    let content_w = if let Some(fw) = opts.force_width {
        (fw - bp_h).max(0.0)
    } else {
        let spec = specified_width(s, cb_w, bp_h);
        let w = match spec {
            Some(w) => w,
            None => avail_w - m.margin.left - m.margin.right - bp_h,
        };
        let clamped = clamp_width(s, w, cb_w, bp_h);
        if !opts.no_auto_margins && (spec.is_some() || clamped != w) {
            let used = clamped + bp_h + m.margin.left + m.margin.right;
            let free = avail_w - used;
            match (m.auto[3], m.auto[1]) {
                (true, true) => {
                    m.margin.left = (free / 2.0).max(0.0);
                    m.margin.right = free - m.margin.left;
                }
                (true, false) => m.margin.left = free.max(0.0),
                (false, true) => m.margin.right = free,
                _ => {}
            }
        }
        clamped.max(0.0)
    };
    m.margin.left += float_shift;

    let spec_h = specified_height(s, cb_h, bp_v);
    let definite_h = opts
        .force_height
        .map(|h| (h - bp_v).max(0.0))
        .or(spec_h.map(|h| clamp_height(s, h, cb_h, bp_v)));

    let mut frag = Fragment::new(FragmentKind::Box, s.clone(), b.node);
    frag.border = m.border;
    frag.padding = m.padding;
    frag.margin = m.margin;
    let content_x = m.border.left + m.padding.left;
    let content_y = m.border.top + m.padding.top;

    let own_mt = CollapsedMargin::new(m.margin.top);
    let own_mb = CollapsedMargin::new(m.margin.bottom);
    let mut local_floats = FloatCtx::default();
    let floats: &mut FloatCtx = if is_bfc {
        &mut local_floats
    } else {
        outer_floats
    };
    let border_y_bfc = pos.1 + m.margin.top;
    let border_x_bfc = pos.0 + m.margin.left;
    let (bfc_ox, bfc_oy) = if is_bfc {
        (-content_x, -content_y)
    } else {
        (border_x_bfc, border_y_bfc)
    };
    let bctx = BlockCtx {
        origin_x: bfc_ox + content_x,
        origin_y: bfc_oy + content_y,
    };

    let can_collapse_top = !is_bfc && m.border.top == 0.0 && m.padding.top == 0.0;
    let can_collapse_bottom =
        !is_bfc && m.border.bottom == 0.0 && m.padding.bottom == 0.0 && definite_h.is_none();

    let mut mt = own_mt;
    let mut mb = own_mb;
    let mut through = false;
    let mut first_baseline = None;
    let content_h;

    if b.has_inline_children() || b.children.is_empty() {
        let mut bctx = bctx;
        let mut out_floats = Vec::new();
        let r = inline::layout_inline(
            ctx,
            b,
            content_w,
            &mut bctx,
            floats,
            &mut out_floats,
            definite_h,
        );
        let mut h = r.height;
        for mut l in r.lines {
            l.rect.x += content_x;
            l.rect.y += content_y;
            frag.children.push(l);
        }
        for mut f in out_floats {
            f.rect.x += content_x;
            f.rect.y += content_y;
            frag.children.push(f);
        }
        first_baseline = r.first_baseline.map(|v| v + content_y);
        if is_bfc {
            h = h.max(floats.bottom() - bctx.origin_y);
        }
        content_h = h;
        if h == 0.0
            && definite_h.unwrap_or(0.0) == 0.0
            && bp_v == 0.0
            && min_h_zero(s, cb_h)
            && !is_bfc
        {
            through = true;
        }
    } else {
        let mut y = 0.0f32;
        let mut pending = CollapsedMargin::default();
        let mut at_top = can_collapse_top;
        for child in &b.children {
            if child.is_out_of_flow() {
                let mut ph = ctx.placeholder(child);
                ph.rect.x = content_x;
                ph.rect.y = content_y + y + if at_top { 0.0 } else { pending.resolve() };
                frag.children.push(ph);
                continue;
            }
            if child.is_float() {
                let mut bc = bctx;
                let fy = y + if at_top { 0.0 } else { pending.resolve() };
                let mut f = layout_float(ctx, child, content_w, definite_h, &mut bc, floats, fy);
                f.rect.x += content_x;
                f.rect.y += content_y;
                frag.children.push(f);
                continue;
            }
            // Clearance.
            if child.style.clear != Clear::None {
                if let Some(cy) = floats.clear_y(child.style.clear) {
                    let cy_local = cy - bctx.origin_y;
                    let next_y = y + if at_top { 0.0 } else { pending.resolve() };
                    if cy_local > next_y {
                        y = cy_local;
                        pending = CollapsedMargin::default();
                        at_top = false;
                    }
                }
            }
            let child_pos_y = bctx.origin_y + y + if at_top { 0.0 } else { pending.resolve() };
            let r = layout_block_level(
                ctx,
                child,
                content_w,
                definite_h,
                (bctx.origin_x, child_pos_y),
                floats,
                BlockOpts::default(),
            );
            let mut cf = r.frag;
            let child_y;
            if at_top {
                mt.adjoin(r.mt);
                if r.through {
                    mt.adjoin(r.mb);
                    child_y = y;
                    place_child(
                        &mut cf,
                        content_x,
                        content_y + child_y,
                        content_w,
                        definite_h,
                    );
                    frag.children.push(cf);
                    continue;
                }
                at_top = false;
                child_y = y;
            } else {
                pending.adjoin(r.mt);
                if r.through {
                    pending.adjoin(r.mb);
                    child_y = y + pending.resolve();
                    place_child(
                        &mut cf,
                        content_x,
                        content_y + child_y,
                        content_w,
                        definite_h,
                    );
                    frag.children.push(cf);
                    continue;
                }
                y += pending.resolve();
                child_y = y;
            }
            if first_baseline.is_none() {
                first_baseline = cf.baseline.map(|bl| bl + content_y + child_y);
            }
            let h = cf.rect.h;
            place_child(
                &mut cf,
                content_x,
                content_y + child_y,
                content_w,
                definite_h,
            );
            frag.children.push(cf);
            y += h;
            pending = r.mb;
        }
        if at_top {
            // No in-flow content separated the margins.
            if definite_h.unwrap_or(0.0) == 0.0 && bp_v == 0.0 && min_h_zero(s, cb_h) && !is_bfc {
                through = true;
                mt.adjoin(own_mb);
                mt.adjoin(pending);
                mb = mt;
            }
            content_h = y;
        } else if can_collapse_bottom {
            mb.adjoin(pending);
            content_h = y;
        } else {
            content_h = y + pending.resolve();
        }
    }
    let mut content_h = if is_bfc {
        content_h.max(floats.bottom() - bctx.origin_y)
    } else {
        content_h
    };
    if through && b.has_inline_children() {
        mt.adjoin(own_mb);
        mb = mt;
    }
    content_h = match definite_h {
        Some(h) => h,
        None => clamp_height(s, content_h, cb_h, bp_v),
    };
    if !through && !can_collapse_top {
        // Margins inside stay inside.
    }
    frag.rect = Rect::new(0.0, 0.0, content_w + bp_h, content_h + bp_v);
    frag.baseline = first_baseline;
    if let Some((text, true)) = &b.marker {
        add_marker(ctx, &mut frag, text);
    }
    BlockOut {
        frag,
        mt,
        mb,
        through,
    }
}

fn min_h_zero(s: &ComputedStyle, cb_h: Option<f32>) -> bool {
    s.min_height.resolve_opt(cb_h).unwrap_or(0.0) == 0.0
}

/// Positions a child's border box at the given content offset, adding its
/// left margin and relative offset.
fn place_child(cf: &mut Fragment, x: f32, y: f32, cb_w: f32, cb_h: Option<f32>) {
    cf.rect.x = x + cf.margin.left;
    cf.rect.y = y;
    let (dx, dy) = relative_offset(&cf.style, cb_w, cb_h);
    cf.rect.x += dx;
    cf.rect.y += dy;
}

/// Adds an outside list marker next to the first line.
fn add_marker(ctx: &LayoutCtx, frag: &mut Fragment, text: &str) {
    let s = frag.style.clone();
    let face = ctx.face_for(&s);
    let glyphs = ctx.fonts.shape(face, s.font_size, text, 0.0, 0.0);
    let w = glyphs.last().map_or(0.0, |g| g.x + g.advance);
    let m = ctx.fonts.metrics(face, s.font_size);
    let content = frag.content_rect();
    let baseline = frag
        .baseline
        .unwrap_or(content.y + m.ascent + (s.line_height_px() - m.ascent - m.descent) / 2.0);
    let mut f = Fragment::new(
        FragmentKind::Text(TextRun {
            text: text.to_string(),
            glyphs,
            face,
            size: s.font_size,
            baseline: m.ascent,
        }),
        s,
        None,
    );
    f.rect = Rect::new(content.x - w, baseline - m.ascent, w, m.ascent + m.descent);
    f.baseline = Some(m.ascent);
    frag.children.push(f);
}

/// Shrink-to-fit border-box width.
fn shrink_to_fit(ctx: &LayoutCtx, b: &LayoutBox, avail: f32) -> f32 {
    let (min, max) = ctx.intrinsic(b);
    max.min(avail.max(min))
}

/// Border-box width for floats, inline-blocks and absolutes with auto width.
pub(crate) fn auto_width(ctx: &LayoutCtx, b: &LayoutBox, cb_w: f32, margins: f32) -> f32 {
    let s = &b.style;
    let m = box_metrics(s, cb_w);
    let bp = m.bp_h();
    match specified_width(s, cb_w, bp) {
        Some(w) => clamp_width(s, w, cb_w, bp) + bp,
        None => {
            if matches!(b.kind, BoxKind::Image(_)) {
                return replaced_size(ctx, b, cb_w, None).0 + bp;
            }
            let w = shrink_to_fit(ctx, b, cb_w - margins);
            clamp_width(s, (w - bp).max(0.0), cb_w, bp) + bp
        }
    }
}

/// Lays out an atomic inline (inline-block, inline flex/table, image).
pub(crate) fn layout_atomic_inline<'a>(
    ctx: &LayoutCtx<'a>,
    b: &'a LayoutBox,
    cb_w: f32,
    cb_h: Option<f32>,
) -> Fragment {
    let m = box_metrics(&b.style, cb_w);
    let w = auto_width(ctx, b, cb_w, m.margin.horizontal());
    let mut floats = FloatCtx::default();
    let opts = BlockOpts {
        force_width: Some(w),
        no_auto_margins: true,
        ..Default::default()
    };
    let r = layout_block_level(ctx, b, cb_w, cb_h, (0.0, 0.0), &mut floats, opts);
    let mut f = r.frag;
    // Inline-blocks that clip use the bottom margin edge as baseline.
    if f.style.overflow_x != Overflow::Visible {
        f.baseline = None;
    }
    f
}

/// Lays out and places a float. Returns its fragment relative to the
/// container's content box.
pub(crate) fn layout_float<'a>(
    ctx: &LayoutCtx<'a>,
    b: &'a LayoutBox,
    cb_w: f32,
    cb_h: Option<f32>,
    bctx: &mut BlockCtx,
    floats: &mut FloatCtx,
    y: f32,
) -> Fragment {
    let m = box_metrics(&b.style, cb_w);
    let w = auto_width(ctx, b, cb_w, m.margin.horizontal());
    let mut own = FloatCtx::default();
    let opts = BlockOpts {
        force_width: Some(w),
        no_auto_margins: true,
        ..Default::default()
    };
    let r = layout_block_level(ctx, b, cb_w, cb_h, (0.0, 0.0), &mut own, opts);
    let mut f = r.frag;
    let mut y_bfc = bctx.origin_y + y;
    if b.style.clear != Clear::None {
        if let Some(cy) = floats.clear_y(b.style.clear) {
            y_bfc = y_bfc.max(cy);
        }
    }
    let ow = f.outer_width();
    let oh = f.outer_height();
    let left = b.style.float == Float::Left;
    let (x, fy) = floats.place(left, ow, oh, y_bfc, bctx.origin_x, cb_w);
    f.rect.x = x - bctx.origin_x + f.margin.left;
    f.rect.y = fy - bctx.origin_y + f.margin.top;
    let (dx, dy) = relative_offset(&f.style, cb_w, cb_h);
    f.rect.x += dx;
    f.rect.y += dy;
    f
}

/// Used content size of a replaced element.
pub(crate) fn replaced_size(
    _ctx: &LayoutCtx,
    b: &LayoutBox,
    cb_w: f32,
    cb_h: Option<f32>,
) -> (f32, f32) {
    let s = &b.style;
    let m = box_metrics(s, cb_w);
    let (iw, ih) = match &b.kind {
        BoxKind::Image(Some(img)) => (img.width as f32, img.height as f32),
        _ => (0.0, 0.0),
    };
    let ratio = s
        .aspect_ratio
        .or(if ih > 0.0 { Some(iw / ih) } else { None });
    let sw = specified_width(s, cb_w, m.bp_h());
    let sh = specified_height(s, cb_h, m.bp_v());
    let (w, h) = match (sw, sh) {
        (Some(w), Some(h)) => (w, h),
        (Some(w), None) => (w, ratio.map_or(ih, |r| if r > 0.0 { w / r } else { ih })),
        (None, Some(h)) => (ratio.map_or(iw, |r| h * r), h),
        (None, None) => {
            if iw == 0.0 && ih == 0.0 {
                // Missing image without size: a small placeholder box.
                (0.0, 0.0)
            } else {
                (iw, ih)
            }
        }
    };
    let w2 = clamp_width(s, w, cb_w, m.bp_h());
    let h2 = clamp_height(s, h, cb_h, m.bp_v());
    // Keep the ratio when only one dimension was clamped.
    match ratio {
        Some(r) if w2 != w && sh.is_none() && r > 0.0 => (w2, w2 / r),
        Some(r) if h2 != h && sw.is_none() => (h2 * r, h2),
        _ => (w2, h2),
    }
}

fn layout_replaced<'a>(
    ctx: &LayoutCtx<'a>,
    b: &'a LayoutBox,
    cb_w: f32,
    cb_h: Option<f32>,
    opts: BlockOpts,
) -> BlockOut {
    let s = &b.style;
    let mut m = box_metrics(s, cb_w);
    let (mut w, mut h) = replaced_size(ctx, b, cb_w, cb_h);
    if let Some(fw) = opts.force_width {
        w = (fw - m.bp_h()).max(0.0);
    }
    if let Some(fh) = opts.force_height {
        h = (fh - m.bp_v()).max(0.0);
    }
    if !opts.no_auto_margins && !s.display.is_inline_level() {
        let free = cb_w - w - m.bp_h() - m.margin.left - m.margin.right;
        match (m.auto[3], m.auto[1]) {
            (true, true) => {
                m.margin.left = (free / 2.0).max(0.0);
                m.margin.right = free - m.margin.left;
            }
            (true, false) => m.margin.left = free.max(0.0),
            _ => {}
        }
    }
    let img = match &b.kind {
        BoxKind::Image(i) => i.clone(),
        _ => None,
    };
    let mut frag = Fragment::new(FragmentKind::Image(img), s.clone(), b.node);
    frag.border = m.border;
    frag.padding = m.padding;
    frag.margin = m.margin;
    frag.rect = Rect::new(0.0, 0.0, w + m.bp_h(), h + m.bp_v());
    BlockOut {
        frag,
        mt: CollapsedMargin::new(m.margin.top),
        mb: CollapsedMargin::new(m.margin.bottom),
        through: false,
    }
}

/// Collects placeholder ids under `f`. Descends into positioned boxes only
/// when looking for fixed boxes (whose containing block is the viewport).
fn collect_placeholders(ctx: &LayoutCtx, f: &Fragment, root: bool, out: &mut Vec<usize>) {
    for c in &f.children {
        if let FragmentKind::Placeholder(id) = c.kind {
            if let Some(b) = ctx.abs_box(id) {
                let fixed = b.style.position == Position::Fixed;
                if fixed == root || (root && !fixed) {
                    out.push(id);
                }
            }
            continue;
        }
        let positioned =
            matches!(c.kind, FragmentKind::Box) && c.style.position != Position::Static;
        if positioned {
            if root {
                collect_fixed(ctx, c, out);
            }
            continue;
        }
        collect_placeholders(ctx, c, root, out);
    }
}

fn collect_fixed(ctx: &LayoutCtx, f: &Fragment, out: &mut Vec<usize>) {
    for c in &f.children {
        if let FragmentKind::Placeholder(id) = c.kind {
            if ctx
                .abs_box(id)
                .is_some_and(|b| b.style.position == Position::Fixed)
            {
                out.push(id);
            }
            continue;
        }
        collect_fixed(ctx, c, out);
    }
}

/// Lays out the absolutely positioned boxes whose containing block is `cb`.
/// For the viewport (`root`), this includes all fixed boxes.
pub(crate) fn layout_absolutes<'a>(ctx: &LayoutCtx<'a>, cb: &mut Fragment, root: bool) {
    let mut ids = Vec::new();
    collect_placeholders(ctx, cb, root, &mut ids);
    if ids.is_empty() {
        return;
    }
    let pr = if matches!(cb.kind, FragmentKind::Viewport) {
        Rect::new(0.0, 0.0, ctx.viewport.0, ctx.viewport.1)
    } else {
        let p = cb.padding_rect();
        Rect::new(p.x - cb.rect.x, p.y - cb.rect.y, p.w, p.h)
    };
    for id in ids {
        let Some(b) = ctx.abs_box(id) else {
            continue;
        };
        let (sx, sy) = cb.find_placeholder(id).unwrap_or((pr.x, pr.y));
        let f = layout_abs_box(ctx, b, pr, (sx, sy));
        cb.children.push(f);
    }
}

fn layout_abs_box<'a>(
    ctx: &LayoutCtx<'a>,
    b: &'a LayoutBox,
    pr: Rect,
    stat: (f32, f32),
) -> Fragment {
    let s = &b.style;
    let cb_w = pr.w;
    let cb_h = pr.h;
    let m = box_metrics(s, cb_w);
    let left = s.inset[3].resolve(cb_w);
    let right = s.inset[1].resolve(cb_w);
    let top = s.inset[0].resolve(cb_h);
    let bottom = s.inset[2].resolve(cb_h);
    let bp_h = m.bp_h();
    let margins_h = m.margin.left + m.margin.right;
    let width = match specified_width(s, cb_w, bp_h) {
        Some(w) => clamp_width(s, w, cb_w, bp_h) + bp_h,
        None => match (left, right) {
            (Some(l), Some(r)) if !matches!(b.kind, BoxKind::Image(_)) => {
                clamp_width(s, (cb_w - l - r - margins_h - bp_h).max(0.0), cb_w, bp_h) + bp_h
            }
            _ => {
                let avail = match (left, right) {
                    (Some(l), None) => cb_w - l,
                    (None, Some(r)) => cb_w - r,
                    _ => cb_w,
                };
                auto_width(ctx, b, avail.max(0.0), margins_h)
            }
        },
    };
    let bp_v = m.bp_v();
    let force_h = match specified_height(s, Some(cb_h), bp_v) {
        Some(h) => Some(clamp_height(s, h, Some(cb_h), bp_v) + bp_v),
        None => match (top, bottom) {
            (Some(t), Some(bt)) if !matches!(b.kind, BoxKind::Image(_)) => Some(
                clamp_height(
                    s,
                    (cb_h - t - bt - m.margin.vertical() - bp_v).max(0.0),
                    Some(cb_h),
                    bp_v,
                ) + bp_v,
            ),
            _ => None,
        },
    };
    let mut floats = FloatCtx::default();
    let opts = BlockOpts {
        force_width: Some(width),
        force_height: force_h,
        no_auto_margins: true,
        ..Default::default()
    };
    let r = layout_block_level(ctx, b, cb_w, Some(cb_h), (0.0, 0.0), &mut floats, opts);
    let mut f = r.frag;
    let w = f.rect.w;
    let h = f.rect.h;
    let mut ml = m.margin.left;
    let mut mt = m.margin.top;
    // Auto margins center the box when both insets are set.
    if let (Some(l), Some(rr)) = (left, right) {
        if m.auto[1] && m.auto[3] {
            ml = ((cb_w - l - rr - w) / 2.0).max(0.0);
        }
    }
    if let (Some(t), Some(bt)) = (top, bottom) {
        if m.auto[0] && m.auto[2] {
            mt = ((cb_h - t - bt - h) / 2.0).max(0.0);
        }
    }
    let x = match (left, right) {
        (Some(l), _) => pr.x + l + ml,
        (None, Some(rr)) => pr.x + cb_w - rr - m.margin.right - w,
        (None, None) => stat.0 + ml,
    };
    let y = match (top, bottom) {
        (Some(t), _) => pr.y + t + mt,
        (None, Some(bt)) => pr.y + cb_h - bt - m.margin.bottom - h,
        (None, None) => stat.1 + mt,
    };
    f.rect.x = x;
    f.rect.y = y;
    f.margin.left = ml;
    f.margin.top = mt;
    f
}

/// Min/max content widths (border box) of a box.
fn compute_intrinsic(ctx: &LayoutCtx, b: &LayoutBox) -> (f32, f32) {
    compute_intrinsic_inner(ctx, b, false)
}

fn compute_intrinsic_inner(ctx: &LayoutCtx, b: &LayoutBox, ignore_width: bool) -> (f32, f32) {
    let s = &b.style;
    let m = box_metrics(s, 0.0);
    let bp = m.bp_h();
    if !ignore_width && !matches!(b.kind, BoxKind::Text(_) | BoxKind::Inline) {
        if let Size::Lp(l) = s.width {
            if !l.has_pct() {
                let w = clamp_width(s, to_content(s, l.px, bp), 0.0, bp);
                return (w + bp, w + bp);
            }
        }
    }
    let (min, max) = match &b.kind {
        BoxKind::Image(_) => {
            let (w, _) = replaced_size(ctx, b, 0.0, None);
            if s.width.resolve(0.0).is_none() || !matches!(s.width, Size::Lp(l) if l.has_pct()) {
                (w, w)
            } else {
                (0.0, w)
            }
        }
        BoxKind::Text(_) | BoxKind::Inline | BoxKind::LineBreak => {
            inline::intrinsic(ctx, std::slice::from_ref(b))
        }
        BoxKind::Flex => flex::intrinsic(ctx, b),
        BoxKind::Table => table::intrinsic(ctx, b),
        _ => {
            if b.has_inline_children() {
                inline::intrinsic(ctx, &b.children)
            } else {
                let mut min: f32 = 0.0;
                let mut max: f32 = 0.0;
                let mut float_line: f32 = 0.0;
                for c in &b.children {
                    if c.is_out_of_flow() {
                        continue;
                    }
                    let (cmin, cmax) = ctx.intrinsic_outer(c);
                    min = min.max(cmin);
                    if c.is_float() {
                        float_line += cmax;
                        max = max.max(float_line);
                    } else {
                        float_line = 0.0;
                        max = max.max(cmax);
                    }
                }
                (min, max)
            }
        }
    };
    let min = clamp_width(s, min, 0.0, bp);
    let max = clamp_width(s, max, 0.0, bp);
    (min + bp, max.max(min) + bp)
}
