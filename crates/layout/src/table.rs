//! Basic automatic table layout: captions, row groups, rows and cells with
//! colspan and rowspan, border-spacing, a simple collapsed-border mode and
//! vertical alignment inside cells.

use crate::block::{
    box_metrics, layout_block_level, relative_offset, specified_height, specified_width, BlockOpts,
    BlockOut, CollapsedMargin, FloatCtx, LayoutCtx,
};
use crate::boxtree::{BoxKind, LayoutBox};
use crate::fragment::{Fragment, FragmentKind, Rect};
use corbel_style::{BorderCollapse, Display, VerticalAlign};

struct Cell<'a> {
    b: &'a LayoutBox,
    row: usize,
    col: usize,
    colspan: usize,
    rowspan: usize,
}

struct Grid<'a> {
    rows: Vec<&'a LayoutBox>,
    cells: Vec<Cell<'a>>,
    ncols: usize,
    captions: Vec<&'a LayoutBox>,
}

fn build_grid(b: &LayoutBox) -> Grid<'_> {
    let mut captions = Vec::new();
    let mut heads = Vec::new();
    let mut bodies = Vec::new();
    let mut foots = Vec::new();
    for c in &b.children {
        match c.kind {
            BoxKind::TableCaption => captions.push(c),
            BoxKind::TableRowGroup => match c.style.display {
                Display::TableHeaderGroup => heads.push(c),
                Display::TableFooterGroup => foots.push(c),
                _ => bodies.push(c),
            },
            _ => {}
        }
    }
    let mut rows: Vec<&LayoutBox> = Vec::new();
    for g in heads.iter().chain(bodies.iter()).chain(foots.iter()) {
        for r in &g.children {
            if matches!(r.kind, BoxKind::TableRow) {
                rows.push(r);
            }
        }
    }
    let mut cells = Vec::new();
    // occupied[row] = set of columns taken by rowspans from above.
    let mut occupied: Vec<Vec<bool>> = vec![Vec::new(); rows.len()];
    let mut ncols = 0;
    for (ri, r) in rows.iter().enumerate() {
        let mut col = 0;
        for c in &r.children {
            let BoxKind::TableCell { colspan, rowspan } = c.kind else {
                continue;
            };
            while occupied[ri].get(col).copied().unwrap_or(false) {
                col += 1;
            }
            let rowspan = rowspan.min(rows.len() - ri).max(1);
            for occ in occupied.iter_mut().skip(ri).take(rowspan) {
                if occ.len() < col + colspan {
                    occ.resize(col + colspan, false);
                }
                for slot in occ.iter_mut().skip(col).take(colspan) {
                    *slot = true;
                }
            }
            cells.push(Cell {
                b: c,
                row: ri,
                col,
                colspan,
                rowspan,
            });
            col += colspan;
            ncols = ncols.max(col);
        }
    }
    Grid {
        rows,
        cells,
        ncols,
        captions,
    }
}

struct Spacing {
    edge: f32,
    between: f32,
}

fn spacing(b: &LayoutBox, grid: &Grid) -> Spacing {
    if b.style.border_collapse == BorderCollapse::Collapse {
        let bw = grid
            .cells
            .iter()
            .map(|c| {
                let u = c.b.style.used_border();
                u[0].max(u[3])
            })
            .fold(0.0, f32::max);
        Spacing {
            edge: 0.0,
            between: -bw,
        }
    } else {
        Spacing {
            edge: b.style.border_spacing,
            between: b.style.border_spacing,
        }
    }
}

/// Column minimum and maximum widths.
fn columns(ctx: &LayoutCtx, grid: &Grid, sp: &Spacing) -> (Vec<f32>, Vec<f32>) {
    let n = grid.ncols;
    let mut min = vec![0.0f32; n];
    let mut max = vec![0.0f32; n];
    let mut sorted: Vec<&Cell> = grid.cells.iter().collect();
    sorted.sort_by_key(|c| c.colspan);
    for c in sorted {
        let (cmin, cmax) = ctx.intrinsic(c.b);
        if c.colspan == 1 {
            min[c.col] = min[c.col].max(cmin);
            max[c.col] = max[c.col].max(cmax);
        } else {
            let span = c.col..(c.col + c.colspan).min(n);
            let k = span.len() as f32;
            let extra_sp = sp.between * (c.colspan as f32 - 1.0);
            let cur_min: f32 = min[span.clone()].iter().sum::<f32>() + extra_sp;
            let cur_max: f32 = max[span.clone()].iter().sum::<f32>() + extra_sp;
            if cmin > cur_min {
                for v in &mut min[span.clone()] {
                    *v += (cmin - cur_min) / k;
                }
            }
            if cmax > cur_max {
                for v in &mut max[span.clone()] {
                    *v += (cmax - cur_max) / k;
                }
            }
        }
    }
    for i in 0..n {
        max[i] = max[i].max(min[i]);
    }
    (min, max)
}

/// Min/max content widths of a table (border box).
pub(crate) fn intrinsic(ctx: &LayoutCtx, b: &LayoutBox) -> (f32, f32) {
    let grid = build_grid(b);
    let sp = spacing(b, &grid);
    let (min, max) = columns(ctx, &grid, &sp);
    let n = grid.ncols as f32;
    let total_sp = if grid.ncols > 0 {
        2.0 * sp.edge + sp.between * (n - 1.0)
    } else {
        0.0
    };
    let mut cmin: f32 = min.iter().sum::<f32>() + total_sp;
    let mut cmax: f32 = max.iter().sum::<f32>() + total_sp;
    for c in &grid.captions {
        let (a, bb) = ctx.intrinsic_outer(c);
        cmin = cmin.max(a);
        cmax = cmax.max(bb).max(cmin);
    }
    (cmin, cmax)
}

/// Lays out a table box.
pub(crate) fn layout_table<'a>(
    ctx: &LayoutCtx<'a>,
    b: &'a LayoutBox,
    cb_w: f32,
    cb_h: Option<f32>,
    opts: BlockOpts,
) -> BlockOut {
    let s = &b.style;
    let mut m = box_metrics(s, cb_w);
    if s.border_collapse == BorderCollapse::Collapse {
        m.padding = Default::default();
    }
    let bp_h = m.bp_h();
    let bp_v = m.bp_v();
    let grid = build_grid(b);
    let sp = spacing(b, &grid);
    let (cmin, cmax) = columns(ctx, &grid, &sp);
    let n = grid.ncols;
    let total_sp = if n > 0 {
        2.0 * sp.edge + sp.between * (n as f32 - 1.0)
    } else {
        0.0
    };
    let sum_min: f32 = cmin.iter().sum();
    let sum_max: f32 = cmax.iter().sum();
    let spec = specified_width(s, cb_w, bp_h);
    let content_w = match opts.force_width {
        Some(fw) => (fw - bp_h).max(0.0),
        None => match spec {
            Some(w) => w.max(sum_min + total_sp),
            None => {
                let avail = cb_w - m.margin.horizontal() - bp_h;
                (sum_max + total_sp).min(avail).max(sum_min + total_sp)
            }
        },
    };
    // Center with auto margins.
    if !opts.no_auto_margins {
        let free = cb_w - content_w - bp_h - m.margin.horizontal();
        match (m.auto[3], m.auto[1]) {
            (true, true) => {
                m.margin.left = (free / 2.0).max(0.0);
                m.margin.right = free - m.margin.left;
            }
            (true, false) => m.margin.left = free.max(0.0),
            _ => {}
        }
    }
    let grid_w = (content_w - total_sp).max(0.0);
    let widths: Vec<f32> = if n == 0 {
        Vec::new()
    } else if grid_w >= sum_max {
        let extra = grid_w - sum_max;
        if sum_max > 0.0 {
            cmax.iter().map(|w| w + extra * w / sum_max).collect()
        } else {
            vec![grid_w / n as f32; n]
        }
    } else if grid_w >= sum_min && sum_max > sum_min {
        let f = (grid_w - sum_min) / (sum_max - sum_min);
        cmin.iter()
            .zip(&cmax)
            .map(|(a, bb)| a + (bb - a) * f)
            .collect()
    } else {
        cmin.clone()
    };
    let col_x: Vec<f32> = {
        let mut xs = Vec::with_capacity(n);
        let mut x = sp.edge;
        for w in &widths {
            xs.push(x);
            x += w + sp.between;
        }
        xs
    };
    let span_w = |c: &Cell| -> f32 {
        let end = (c.col + c.colspan).min(n);
        widths[c.col..end].iter().sum::<f32>() + sp.between * (end - c.col).saturating_sub(1) as f32
    };

    let mut frag = Fragment::new(FragmentKind::Box, s.clone(), b.node);
    frag.border = m.border;
    frag.padding = m.padding;
    frag.margin = m.margin;
    let content_x = m.border.left + m.padding.left;
    let mut y = m.border.top + m.padding.top;

    // Captions above the table.
    for c in &grid.captions {
        let mut fl = FloatCtx::default();
        let r = layout_block_level(
            ctx,
            c,
            content_w,
            None,
            (0.0, 0.0),
            &mut fl,
            BlockOpts::default(),
        );
        let mut f = r.frag;
        y += f.margin.top;
        f.rect.x = content_x + f.margin.left;
        f.rect.y = y;
        y += f.rect.h + f.margin.bottom;
        frag.children.push(f);
    }

    // First pass: natural cell heights.
    let nrows = grid.rows.len();
    let mut row_h = vec![0.0f32; nrows];
    for (ri, r) in grid.rows.iter().enumerate() {
        let rm = box_metrics(&r.style, cb_w);
        if let Some(h) = specified_height(&r.style, cb_h, rm.bp_v()) {
            row_h[ri] = h;
        }
    }
    let mut natural: Vec<f32> = Vec::with_capacity(grid.cells.len());
    for c in &grid.cells {
        let mut fl = FloatCtx::default();
        let r = layout_block_level(
            ctx,
            c.b,
            content_w,
            None,
            (0.0, 0.0),
            &mut fl,
            BlockOpts {
                force_width: Some(span_w(c)),
                no_auto_margins: true,
                ..Default::default()
            },
        );
        let h = r.frag.rect.h;
        natural.push(h);
        if c.rowspan == 1 {
            row_h[c.row] = row_h[c.row].max(h);
        }
    }
    for (k, c) in grid.cells.iter().enumerate() {
        if c.rowspan > 1 {
            let end = (c.row + c.rowspan).min(nrows);
            let cur: f32 =
                row_h[c.row..end].iter().sum::<f32>() + sp.between * (end - c.row - 1) as f32;
            if natural[k] > cur {
                row_h[end - 1] += natural[k] - cur;
            }
        }
    }
    let grid_top = y;
    let mut row_y = Vec::with_capacity(nrows);
    let mut yy = sp.edge;
    for h in &row_h {
        row_y.push(yy);
        yy += h + sp.between;
    }
    let grid_h = if nrows > 0 {
        yy - sp.between + sp.edge
    } else {
        0.0
    };

    // Row fragments.
    let mut row_frags: Vec<Fragment> = grid
        .rows
        .iter()
        .enumerate()
        .map(|(ri, r)| {
            let mut f = Fragment::new(FragmentKind::Box, r.style.clone(), r.node);
            f.rect = Rect::new(
                content_x + sp.edge,
                grid_top + row_y[ri],
                grid_w + sp.between * (n.max(1) - 1) as f32,
                row_h[ri],
            );
            f
        })
        .collect();

    // Second pass: lay out cells at their final height.
    let mut first_baseline = None;
    for (k, c) in grid.cells.iter().enumerate() {
        let end = (c.row + c.rowspan).min(nrows);
        let h: f32 = row_h[c.row..end].iter().sum::<f32>() + sp.between * (end - c.row - 1) as f32;
        let mut fl = FloatCtx::default();
        let r = layout_block_level(
            ctx,
            c.b,
            content_w,
            Some(h),
            (0.0, 0.0),
            &mut fl,
            BlockOpts {
                force_width: Some(span_w(c)),
                force_height: Some(h),
                no_auto_margins: true,
                ..Default::default()
            },
        );
        let mut f = r.frag;
        let free = h - natural[k];
        let shift = match c.b.style.vertical_align {
            VerticalAlign::Middle => free / 2.0,
            VerticalAlign::Bottom => free,
            _ => 0.0,
        };
        if shift > 0.0 {
            for ch in f.children.iter_mut() {
                ch.rect.y += shift;
            }
            f.baseline = f.baseline.map(|b| b + shift);
        }
        f.rect.x = col_x[c.col] - sp.edge;
        f.rect.y = 0.0;
        let (dx, dy) = relative_offset(&f.style, span_w(c), Some(h));
        f.rect.x += dx;
        f.rect.y += dy;
        if c.row == 0 && first_baseline.is_none() {
            first_baseline = f.baseline.map(|bl| bl + grid_top + row_y[0]);
        }
        row_frags[c.row].children.push(f);
    }
    frag.children.extend(row_frags);
    let mut content_h = y - (m.border.top + m.padding.top) + grid_h;
    if let Some(h) = opts
        .force_height
        .map(|h| h - bp_v)
        .or(specified_height(s, cb_h, bp_v))
    {
        content_h = content_h.max(h);
    }
    frag.rect = Rect::new(0.0, 0.0, content_w + bp_h, content_h + bp_v);
    frag.baseline = first_baseline;
    BlockOut {
        mt: CollapsedMargin::new(m.margin.top),
        mb: CollapsedMargin::new(m.margin.bottom),
        frag,
        through: false,
    }
}
