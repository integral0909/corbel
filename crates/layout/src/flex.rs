//! Flexbox layout (CSS Flexible Box Layout Level 1, simplified).
//!
//! Supports direction (with reverse), wrap, justify-content, align-items,
//! align-self, align-content, flex-grow/shrink/basis with min/max clamping
//! and freezing, order, gaps and auto margins.

use crate::block::{
    auto_width, box_metrics, clamp_height, clamp_width, layout_block_level, relative_offset,
    specified_height, specified_width, BlockOpts, BlockOut, CollapsedMargin, FloatCtx, LayoutCtx,
};
use crate::boxtree::LayoutBox;
use crate::fragment::{Fragment, FragmentKind, Rect};
use corbel_style::{AlignContent, AlignItems, AlignSelf, FlexWrap, JustifyContent, Overflow, Size};

struct Item<'a> {
    b: &'a LayoutBox,
    /// Main-axis margins (start, end) and whether each is auto.
    m_start: f32,
    m_end: f32,
    auto_start: bool,
    auto_end: bool,
    /// Cross-axis margins.
    c_start: f32,
    c_end: f32,
    c_auto_start: bool,
    c_auto_end: bool,
    /// Border-box sizes on the main axis.
    base: f32,
    hypo: f32,
    min: f32,
    max: f32,
    target: f32,
    frozen: bool,
    frag: Option<Fragment>,
    cross: f32,
    baseline: f32,
}

impl Item<'_> {
    fn outer_hypo(&self) -> f32 {
        self.hypo + self.m_start + self.m_end
    }
    fn outer_target(&self) -> f32 {
        self.target + self.m_start + self.m_end
    }
    fn outer_cross(&self) -> f32 {
        self.cross + self.c_start + self.c_end
    }
}

fn align_of(item: &LayoutBox, container: &LayoutBox) -> AlignItems {
    match item.style.align_self {
        AlignSelf::Auto => container.style.align_items,
        AlignSelf::Stretch => AlignItems::Stretch,
        AlignSelf::FlexStart => AlignItems::FlexStart,
        AlignSelf::FlexEnd => AlignItems::FlexEnd,
        AlignSelf::Center => AlignItems::Center,
        AlignSelf::Baseline => AlignItems::Baseline,
        AlignSelf::Start | AlignSelf::SelfStart => AlignItems::Start,
        AlignSelf::End | AlignSelf::SelfEnd => AlignItems::End,
        AlignSelf::Normal => AlignItems::Normal,
    }
}

fn is_stretch(a: AlignItems) -> bool {
    matches!(a, AlignItems::Stretch | AlignItems::Normal)
}

/// Min/max content widths of a flex container's content.
pub(crate) fn intrinsic(ctx: &LayoutCtx, b: &LayoutBox) -> (f32, f32) {
    let row = b.style.flex_direction.is_row();
    let gap = b.style.column_gap.px;
    let items: Vec<&LayoutBox> = b.children.iter().filter(|c| !c.is_out_of_flow()).collect();
    let mut min: f32 = 0.0;
    let mut max: f32 = 0.0;
    for (i, c) in items.iter().enumerate() {
        let (cmin, cmax) = ctx.intrinsic_outer(c);
        if row {
            let g = if i > 0 { gap } else { 0.0 };
            max += cmax + g;
            if b.style.flex_wrap == FlexWrap::Nowrap {
                min += cmin + g;
            } else {
                min = min.max(cmin);
            }
        } else {
            min = min.max(cmin);
            max = max.max(cmax);
        }
    }
    (min, max)
}

/// Lays out a flex container.
pub(crate) fn layout_flex<'a>(
    ctx: &LayoutCtx<'a>,
    b: &'a LayoutBox,
    cb_w: f32,
    cb_h: Option<f32>,
    opts: BlockOpts,
) -> BlockOut {
    let s = &b.style;
    let mut m = box_metrics(s, cb_w);
    let bp_h = m.bp_h();
    let bp_v = m.bp_v();
    let content_w = match opts.force_width {
        Some(fw) => (fw - bp_h).max(0.0),
        None => {
            let spec = specified_width(s, cb_w, bp_h);
            let w = spec.unwrap_or(cb_w - m.margin.horizontal() - bp_h);
            let c = clamp_width(s, w, cb_w, bp_h);
            if !opts.no_auto_margins && (spec.is_some() || c != w) {
                let free = cb_w - c - bp_h - m.margin.horizontal();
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
            c
        }
    };
    let definite_h = opts
        .force_height
        .map(|h| (h - bp_v).max(0.0))
        .or_else(|| specified_height(s, cb_h, bp_v).map(|h| clamp_height(s, h, cb_h, bp_v)));
    let row = s.flex_direction.is_row();
    let reverse = s.flex_direction.is_reverse();
    let main_size = if row { Some(content_w) } else { definite_h };
    let cross_size = if row { definite_h } else { Some(content_w) };
    let gap_main = if row {
        s.column_gap.resolve(content_w)
    } else {
        s.row_gap.resolve(definite_h.unwrap_or(0.0))
    };
    let gap_cross = if row {
        s.row_gap.resolve(definite_h.unwrap_or(0.0))
    } else {
        s.column_gap.resolve(content_w)
    };

    let mut frag = Fragment::new(FragmentKind::Box, s.clone(), b.node);
    frag.border = m.border;
    frag.padding = m.padding;
    frag.margin = m.margin;
    let content_x = m.border.left + m.padding.left;
    let content_y = m.border.top + m.padding.top;

    // Collect items in order-modified document order.
    let mut kids: Vec<(i32, usize, &LayoutBox)> = Vec::new();
    for (i, c) in b.children.iter().enumerate() {
        if c.is_out_of_flow() {
            let mut ph = ctx.placeholder(c);
            ph.rect.x = content_x;
            ph.rect.y = content_y;
            frag.children.push(ph);
            continue;
        }
        kids.push((c.style.order, i, c));
    }
    kids.sort_by_key(|k| (k.0, k.1));

    let mut items: Vec<Item> = Vec::with_capacity(kids.len());
    for &(_, _, c) in &kids {
        let cs = &c.style;
        let im = box_metrics(cs, content_w);
        let (ms, me, as_, ae, cs0, ce0, cas, cae) = if row {
            (
                im.margin.left,
                im.margin.right,
                im.auto[3],
                im.auto[1],
                im.margin.top,
                im.margin.bottom,
                im.auto[0],
                im.auto[2],
            )
        } else {
            (
                im.margin.top,
                im.margin.bottom,
                im.auto[0],
                im.auto[2],
                im.margin.left,
                im.margin.right,
                im.auto[3],
                im.auto[1],
            )
        };
        let bp_main = if row { im.bp_h() } else { im.bp_v() };
        let to_border = |v: f32| match cs.box_sizing {
            corbel_style::BoxSizing::BorderBox => v.max(bp_main),
            corbel_style::BoxSizing::ContentBox => v + bp_main,
        };
        let main_prop = if row { cs.width } else { cs.height };
        let basis_v = match cs.flex_basis {
            Size::Lp(l) => {
                if l.has_pct() && main_size.is_none() {
                    None
                } else {
                    Some(to_border(l.resolve(main_size.unwrap_or(0.0))))
                }
            }
            Size::Auto => main_prop.resolve_opt(main_size).map(to_border),
        };
        let base = match basis_v {
            Some(v) => v,
            None => {
                if row {
                    ctx.intrinsic(c).1
                } else {
                    // Lay out at the cross size to find the content height.
                    let w = item_cross_width(ctx, c, b, content_w, ce0 + cs0, cae || cas);
                    let mut fl = FloatCtx::default();
                    let r = layout_block_level(
                        ctx,
                        c,
                        content_w,
                        None,
                        (0.0, 0.0),
                        &mut fl,
                        BlockOpts {
                            force_width: Some(w),
                            no_auto_margins: true,
                            ..Default::default()
                        },
                    );
                    r.frag.rect.h
                }
            }
        };
        let min_prop = if row { cs.min_width } else { cs.min_height };
        let max_prop = if row { cs.max_width } else { cs.max_height };
        let min = match min_prop {
            Size::Lp(l) => to_border(l.resolve(main_size.unwrap_or(0.0))),
            Size::Auto => {
                if row && cs.overflow_x == Overflow::Visible {
                    let mc = ctx.content_min(c);
                    match main_prop.resolve_opt(main_size) {
                        Some(sp) => mc.min(to_border(sp)),
                        None => mc,
                    }
                } else {
                    0.0
                }
            }
        };
        let max = max_prop
            .filter(|l| !l.has_pct() || main_size.is_some())
            .map(|l| to_border(l.resolve(main_size.unwrap_or(0.0))))
            .unwrap_or(f32::INFINITY);
        let hypo = base.min(max).max(min);
        items.push(Item {
            b: c,
            m_start: ms,
            m_end: me,
            auto_start: as_,
            auto_end: ae,
            c_start: cs0,
            c_end: ce0,
            c_auto_start: cas,
            c_auto_end: cae,
            base,
            hypo,
            min,
            max: max.max(min),
            target: hypo,
            frozen: false,
            frag: None,
            cross: 0.0,
            baseline: 0.0,
        });
    }

    // Break into lines.
    let mut lines: Vec<std::ops::Range<usize>> = Vec::new();
    let wrap = s.flex_wrap != FlexWrap::Nowrap;
    match (wrap, main_size) {
        (true, Some(ms)) => {
            let mut start = 0;
            let mut used = 0.0;
            for (i, it) in items.iter().enumerate() {
                let w = it.outer_hypo();
                let g = if i > start { gap_main } else { 0.0 };
                if i > start && used + g + w > ms + 0.01 {
                    lines.push(start..i);
                    start = i;
                    used = w;
                } else {
                    used += g + w;
                }
            }
            lines.push(start..items.len());
        }
        _ => lines.push(0..items.len()),
    }

    // Resolve flexible lengths per line.
    for line in &lines {
        let its = &mut items[line.clone()];
        let Some(ms) = main_size else {
            for it in its.iter_mut() {
                it.target = it.hypo;
            }
            continue;
        };
        resolve_flexible(its, ms, gap_main);
    }

    // Lay out items at their main size to find cross sizes.
    let single_line = lines.len() == 1 && !wrap;
    for it in items.iter_mut() {
        let c = it.b;
        let align = align_of(c, b);
        let mut fl = FloatCtx::default();
        let opts = if row {
            BlockOpts {
                force_width: Some(it.target),
                force_height: None,
                no_auto_margins: true,
                ..Default::default()
            }
        } else {
            let w = item_cross_width(
                ctx,
                c,
                b,
                content_w,
                it.c_start + it.c_end,
                it.c_auto_start || it.c_auto_end || !is_stretch(align),
            );
            BlockOpts {
                force_width: Some(w),
                force_height: Some(it.target),
                no_auto_margins: true,
                ..Default::default()
            }
        };
        let r = layout_block_level(ctx, c, content_w, definite_h, (0.0, 0.0), &mut fl, opts);
        let f = r.frag;
        it.cross = if row { f.rect.h } else { f.rect.w };
        it.baseline = f.baseline.unwrap_or(f.rect.h) + it.c_start;
        it.frag = Some(f);
    }

    // Line cross sizes.
    let mut line_cross: Vec<f32> = lines
        .iter()
        .map(|l| {
            let its = &items[l.clone()];
            let max_outer = its.iter().map(|i| i.outer_cross()).fold(0.0, f32::max);
            // Baseline-aligned items may need more room.
            let base_items: Vec<&Item> = its
                .iter()
                .filter(|i| row && align_of(i.b, b) == AlignItems::Baseline)
                .collect();
            if base_items.is_empty() {
                max_outer
            } else {
                let above = base_items.iter().map(|i| i.baseline).fold(0.0, f32::max);
                let below = base_items
                    .iter()
                    .map(|i| i.outer_cross() - i.baseline)
                    .fold(0.0, f32::max);
                max_outer.max(above + below)
            }
        })
        .collect();
    if single_line {
        if let Some(cs) = cross_size {
            line_cross[0] = cs;
        }
    }
    // align-content distribution for multi-line containers.
    let mut line_offsets = vec![0.0f32; lines.len()];
    {
        let total: f32 =
            line_cross.iter().sum::<f32>() + gap_cross * (lines.len().saturating_sub(1)) as f32;
        let free = cross_size.map_or(0.0, |c| c - total);
        let n = lines.len() as f32;
        let (mut start, mut between) = (0.0, 0.0);
        if !single_line && cross_size.is_some() {
            match s.align_content {
                AlignContent::Normal | AlignContent::Stretch => {
                    if free > 0.0 {
                        for lc in line_cross.iter_mut() {
                            *lc += free / n;
                        }
                    }
                }
                AlignContent::FlexEnd | AlignContent::End => start = free,
                AlignContent::Center => start = free / 2.0,
                AlignContent::SpaceBetween => {
                    if n > 1.0 && free > 0.0 {
                        between = free / (n - 1.0);
                    }
                }
                AlignContent::SpaceAround => {
                    if free > 0.0 {
                        between = free / n;
                        start = between / 2.0;
                    } else {
                        start = free / 2.0;
                    }
                }
                AlignContent::SpaceEvenly => {
                    if free > 0.0 {
                        between = free / (n + 1.0);
                        start = between;
                    } else {
                        start = free / 2.0;
                    }
                }
                AlignContent::FlexStart | AlignContent::Start => {}
            }
        }
        let mut pos = start;
        for (i, lc) in line_cross.iter().enumerate() {
            line_offsets[i] = pos;
            pos += lc + gap_cross + between;
        }
    }
    let total_cross: f32 = if lines.is_empty() {
        0.0
    } else {
        line_offsets.last().copied().unwrap_or(0.0) + line_cross.last().copied().unwrap_or(0.0)
    };
    if s.flex_wrap == FlexWrap::WrapReverse {
        let extent = cross_size.unwrap_or(total_cross);
        for (i, off) in line_offsets.iter_mut().enumerate() {
            *off = extent - *off - line_cross[i];
        }
    }

    // Stretch items with auto cross size.
    for (li, line) in lines.iter().enumerate() {
        for it in items[line.clone()].iter_mut() {
            let c = it.b;
            let align = align_of(c, b);
            let cross_auto = if row {
                c.style.height.is_auto()
            } else {
                c.style.width.is_auto()
            };
            if is_stretch(align) && cross_auto && !it.c_auto_start && !it.c_auto_end {
                let target = (line_cross[li] - it.c_start - it.c_end).max(0.0);
                if (target - it.cross).abs() > 0.01 {
                    let im = box_metrics(&c.style, content_w);
                    let target = if row {
                        clamp_height(
                            &c.style,
                            (target - im.bp_v()).max(0.0),
                            definite_h,
                            im.bp_v(),
                        ) + im.bp_v()
                    } else {
                        clamp_width(
                            &c.style,
                            (target - im.bp_h()).max(0.0),
                            content_w,
                            im.bp_h(),
                        ) + im.bp_h()
                    };
                    let mut fl = FloatCtx::default();
                    let opts = if row {
                        BlockOpts {
                            force_width: Some(it.target),
                            force_height: Some(target),
                            no_auto_margins: true,
                            ..Default::default()
                        }
                    } else {
                        BlockOpts {
                            force_width: Some(target),
                            force_height: Some(it.target),
                            no_auto_margins: true,
                            ..Default::default()
                        }
                    };
                    let r = layout_block_level(
                        ctx,
                        c,
                        content_w,
                        definite_h,
                        (0.0, 0.0),
                        &mut fl,
                        opts,
                    );
                    it.cross = target;
                    it.baseline = r.frag.baseline.unwrap_or(r.frag.rect.h) + it.c_start;
                    it.frag = Some(r.frag);
                }
            }
        }
    }

    // Main-axis placement.
    let mut first_baseline = None;
    let mut main_extent: f32 = 0.0;
    for (li, line) in lines.iter().enumerate() {
        let its = &mut items[line.clone()];
        let n = its.len();
        let used: f32 = its.iter().map(|i| i.outer_target()).sum::<f32>()
            + gap_main * n.saturating_sub(1) as f32;
        let avail = main_size.unwrap_or(used);
        let free = avail - used;
        let autos = its
            .iter()
            .map(|i| i.auto_start as usize + i.auto_end as usize)
            .sum::<usize>();
        let (mut start, mut between) = (0.0, 0.0);
        let mut auto_each = 0.0;
        if autos > 0 && free > 0.0 {
            auto_each = free / autos as f32;
        } else {
            let nf = n as f32;
            match s.justify_content {
                JustifyContent::FlexEnd | JustifyContent::End | JustifyContent::Right => {
                    start = free
                }
                JustifyContent::Center => start = free / 2.0,
                JustifyContent::SpaceBetween => {
                    if n > 1 && free > 0.0 {
                        between = free / (nf - 1.0);
                    }
                }
                JustifyContent::SpaceAround => {
                    if free > 0.0 {
                        between = free / nf;
                        start = between / 2.0;
                    } else {
                        start = free / 2.0;
                    }
                }
                JustifyContent::SpaceEvenly => {
                    if free > 0.0 {
                        between = free / (nf + 1.0);
                        start = between;
                    } else {
                        start = free / 2.0;
                    }
                }
                _ => {}
            }
        }
        // Baseline for baseline-aligned items in this line.
        let line_base = its
            .iter()
            .filter(|i| row && align_of(i.b, b) == AlignItems::Baseline)
            .map(|i| i.baseline)
            .fold(0.0, f32::max);
        let mut pos = start;
        for it in its.iter_mut() {
            let ms = it.m_start + if it.auto_start { auto_each } else { 0.0 };
            let me = it.m_end + if it.auto_end { auto_each } else { 0.0 };
            let main_pos = pos + ms;
            pos = main_pos + it.target + me + gap_main + between;
            let align = align_of(it.b, b);
            let lc = line_cross[li];
            let free_c = lc - it.outer_cross();
            let cross_pos = if it.c_auto_start && it.c_auto_end {
                (free_c / 2.0).max(0.0) + it.c_start
            } else if it.c_auto_start {
                free_c + it.c_start
            } else if it.c_auto_end {
                it.c_start
            } else {
                match align {
                    AlignItems::FlexEnd | AlignItems::End | AlignItems::SelfEnd => {
                        free_c + it.c_start
                    }
                    AlignItems::Center => free_c / 2.0 + it.c_start,
                    AlignItems::Baseline if row => line_base - it.baseline + it.c_start,
                    _ => it.c_start,
                }
            };
            let mut f = it
                .frag
                .take()
                .unwrap_or_else(|| Fragment::new(FragmentKind::Box, it.b.style.clone(), it.b.node));
            let main_len = if row { f.rect.w } else { f.rect.h };
            let main_pos = if reverse {
                avail - main_pos - main_len
            } else {
                main_pos
            };
            let cross_off = line_offsets[li];
            let (x, y) = if row {
                (main_pos, cross_off + cross_pos)
            } else {
                (cross_off + cross_pos, main_pos)
            };
            f.rect.x = content_x + x;
            f.rect.y = content_y + y;
            f.margin = if row {
                crate::fragment::Edges::new(it.c_start, me, it.c_end, ms)
            } else {
                crate::fragment::Edges::new(ms, it.c_end, me, it.c_start)
            };
            let (dx, dy) = relative_offset(&f.style, content_w, definite_h);
            f.rect.x += dx;
            f.rect.y += dy;
            if first_baseline.is_none() {
                first_baseline = f.baseline.map(|bl| bl + f.rect.y);
            }
            main_extent = main_extent.max(if row { x + f.rect.w } else { y + f.rect.h + me });
            frag.children.push(f);
        }
        let _ = used;
    }

    let content_h = match definite_h {
        Some(h) => h,
        None => {
            let h = if row { total_cross } else { main_extent };
            clamp_height(s, h, cb_h, bp_v)
        }
    };
    frag.rect = Rect::new(0.0, 0.0, content_w + bp_h, content_h + bp_v);
    frag.baseline = first_baseline;
    BlockOut {
        mt: CollapsedMargin::new(m.margin.top),
        mb: CollapsedMargin::new(m.margin.bottom),
        frag,
        through: false,
    }
}

/// Border-box width of an item in a column container.
fn item_cross_width(
    ctx: &LayoutCtx,
    c: &LayoutBox,
    container: &LayoutBox,
    content_w: f32,
    margins: f32,
    shrink: bool,
) -> f32 {
    let cs = &c.style;
    let im = box_metrics(cs, content_w);
    if let Some(w) = specified_width(cs, content_w, im.bp_h()) {
        return clamp_width(cs, w, content_w, im.bp_h()) + im.bp_h();
    }
    if shrink || !is_stretch(align_of(c, container)) {
        auto_width(ctx, c, content_w, margins)
    } else {
        clamp_width(
            cs,
            (content_w - margins - im.bp_h()).max(0.0),
            content_w,
            im.bp_h(),
        ) + im.bp_h()
    }
}

/// The "resolve flexible lengths" algorithm with freezing.
fn resolve_flexible(its: &mut [Item], main: f32, gap: f32) {
    let n = its.len();
    if n == 0 {
        return;
    }
    let gaps = gap * (n - 1) as f32;
    let used: f32 = its.iter().map(|i| i.outer_hypo()).sum::<f32>() + gaps;
    let grow = used < main;
    for it in its.iter_mut() {
        it.target = it.hypo;
        let factor = if grow {
            it.b.style.flex_grow
        } else {
            it.b.style.flex_shrink
        };
        it.frozen = factor == 0.0 || (grow && it.base > it.hypo) || (!grow && it.base < it.hypo);
    }
    for _ in 0..n + 1 {
        if its.iter().all(|i| i.frozen) {
            break;
        }
        let used: f32 = its
            .iter()
            .map(|i| i.m_start + i.m_end + if i.frozen { i.target } else { i.base })
            .sum::<f32>()
            + gaps;
        let mut free = main - used;
        let sum_grow: f32 = its
            .iter()
            .filter(|i| !i.frozen)
            .map(|i| i.b.style.flex_grow)
            .sum();
        if grow && sum_grow < 1.0 {
            // Fractional total grow factors use only part of the free space.
            let initial = main - (its.iter().map(|i| i.outer_hypo()).sum::<f32>() + gaps);
            free = free.min(initial * sum_grow);
        }
        let mut total_violation = 0.0;
        if grow {
            for it in its.iter_mut().filter(|i| !i.frozen) {
                let share = if sum_grow > 0.0 {
                    free * it.b.style.flex_grow / sum_grow
                } else {
                    0.0
                };
                it.target = it.base + share;
            }
        } else {
            let sum_scaled: f32 = its
                .iter()
                .filter(|i| !i.frozen)
                .map(|i| i.b.style.flex_shrink * i.base)
                .sum();
            for it in its.iter_mut().filter(|i| !i.frozen) {
                let scaled = it.b.style.flex_shrink * it.base;
                let share = if sum_scaled > 0.0 {
                    free * scaled / sum_scaled
                } else {
                    0.0
                };
                it.target = it.base + share;
            }
        }
        let mut viol = vec![0.0f32; n];
        for (k, it) in its.iter_mut().enumerate() {
            if it.frozen {
                continue;
            }
            let clamped = it.target.min(it.max).max(it.min).max(0.0);
            viol[k] = clamped - it.target;
            total_violation += viol[k];
            it.target = clamped;
        }
        for (k, it) in its.iter_mut().enumerate() {
            if it.frozen {
                continue;
            }
            let freeze = if total_violation.abs() < 0.001 {
                true
            } else if total_violation > 0.0 {
                viol[k] > 0.0
            } else {
                viol[k] < 0.0
            };
            if freeze {
                it.frozen = true;
            }
        }
    }
}
