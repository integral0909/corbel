//! A software canvas with premultiplied RGBA pixels, anti-aliased shape
//! filling, glyph and image drawing, gradients, blur and layers.

use corbel_css::Color;
use corbel_text::{GlyphBitmap, Rasterizer, Vec2};

/// A rectangle in device pixels.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct RectF {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl RectF {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        RectF { x, y, w, h }
    }
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
    pub fn intersect(&self, o: &RectF) -> RectF {
        let x0 = self.x.max(o.x);
        let y0 = self.y.max(o.y);
        let x1 = self.right().min(o.right());
        let y1 = self.bottom().min(o.bottom());
        RectF::new(x0, y0, (x1 - x0).max(0.0), (y1 - y0).max(0.0))
    }
    pub fn is_empty(&self) -> bool {
        self.w <= 0.0 || self.h <= 0.0
    }
    pub fn inflate(&self, d: f32) -> RectF {
        RectF::new(self.x - d, self.y - d, self.w + 2.0 * d, self.h + 2.0 * d)
    }
}

/// Corner radii (top-left, top-right, bottom-right, bottom-left).
pub type Radii = [f32; 4];

/// Scales radii down so adjacent radii fit within the box (CSS 3 rule).
pub fn fit_radii(r: &RectF, radii: Radii) -> Radii {
    let mut f: f32 = 1.0;
    let sums = [
        (radii[0] + radii[1], r.w),
        (radii[3] + radii[2], r.w),
        (radii[0] + radii[3], r.h),
        (radii[1] + radii[2], r.h),
    ];
    for (s, l) in sums {
        if s > l && s > 0.0 {
            f = f.min(l / s);
        }
    }
    radii.map(|v| (v * f).max(0.0))
}

/// Points of a rounded rectangle outline, clockwise.
pub fn rrect_points(r: &RectF, radii: Radii) -> Vec<Vec2> {
    let radii = fit_radii(r, radii);
    let mut pts = Vec::new();
    let arc = |pts: &mut Vec<Vec2>, cx: f32, cy: f32, rad: f32, a0: f32| {
        if rad <= 0.0 {
            pts.push(Vec2::new(cx, cy));
            return;
        }
        let n = ((rad * 0.8).ceil() as usize).clamp(3, 48);
        for i in 0..=n {
            let a = a0 + std::f32::consts::FRAC_PI_2 * i as f32 / n as f32;
            pts.push(Vec2::new(cx + rad * a.cos(), cy + rad * a.sin()));
        }
    };
    use std::f32::consts::PI;
    // Top-left corner: angle from PI to 3PI/2 (y down).
    arc(&mut pts, r.x + radii[0], r.y + radii[0], radii[0], PI);
    arc(
        &mut pts,
        r.right() - radii[1],
        r.y + radii[1],
        radii[1],
        1.5 * PI,
    );
    arc(
        &mut pts,
        r.right() - radii[2],
        r.bottom() - radii[2],
        radii[2],
        0.0,
    );
    arc(
        &mut pts,
        r.x + radii[3],
        r.bottom() - radii[3],
        radii[3],
        0.5 * PI,
    );
    pts
}

/// A coverage mask over a pixel region.
pub struct Mask {
    pub x0: i32,
    pub y0: i32,
    pub w: usize,
    pub h: usize,
    pub data: Vec<f32>,
}

impl Mask {
    fn new(x0: i32, y0: i32, w: usize, h: usize) -> Mask {
        Mask {
            x0,
            y0,
            w,
            h,
            data: vec![0.0; w * h],
        }
    }

    pub fn at(&self, x: i32, y: i32) -> f32 {
        let lx = x - self.x0;
        let ly = y - self.y0;
        if lx < 0 || ly < 0 || lx as usize >= self.w || ly as usize >= self.h {
            0.0
        } else {
            self.data[ly as usize * self.w + lx as usize]
        }
    }

    /// Rasterizes polygons (each a closed contour) over the given region.
    pub fn from_polygons(region: RectF, polys: &[Vec<Vec2>]) -> Mask {
        // Nothing outside this range can reach a canvas.
        let region = region.intersect(&RectF::new(-64.0, -64.0, 16512.0, 16512.0));
        if !(region.w.is_finite() && region.h.is_finite()) || region.w * region.h > 64e6 {
            return Mask::new(0, 0, 0, 0);
        }
        let x0 = region.x.floor() as i32;
        let y0 = region.y.floor() as i32;
        let w = ((region.right().ceil() as i32 - x0).max(0) as usize).min(16384);
        let h = ((region.bottom().ceil() as i32 - y0).max(0) as usize).min(16384);
        let mut m = Mask::new(x0, y0, w, h);
        if w == 0 || h == 0 {
            return m;
        }
        let mut r = Rasterizer::new(w, h);
        for p in polys {
            let shifted: Vec<Vec2> = p
                .iter()
                .map(|v| Vec2::new(v.x - x0 as f32, v.y - y0 as f32))
                .collect();
            r.polygon(&shifted);
        }
        r.for_each_row(|row, cov| {
            m.data[row * w..row * w + w].copy_from_slice(cov);
        });
        m
    }

    /// Multiplies this mask by another (intersection).
    pub fn multiply(&mut self, o: &Mask) {
        for y in 0..self.h {
            for x in 0..self.w {
                let v = o.at(self.x0 + x as i32, self.y0 + y as i32);
                self.data[y * self.w + x] *= v;
            }
        }
    }

    /// Multiplies by (1 - other): removes the other shape.
    pub fn subtract(&mut self, o: &Mask) {
        for y in 0..self.h {
            for x in 0..self.w {
                let v = o.at(self.x0 + x as i32, self.y0 + y as i32);
                self.data[y * self.w + x] *= 1.0 - v;
            }
        }
    }

    /// Approximate Gaussian blur with three box blur passes.
    pub fn blur(&mut self, sigma: f32) {
        if sigma < 0.5 || self.w == 0 || self.h == 0 {
            return;
        }
        // Box sizes for 3 passes (W3C filter effects formula).
        let d = (sigma * 3.0 * (2.0 * std::f32::consts::PI).sqrt() / 4.0 + 0.5).floor() as usize;
        let r = (d / 2).max(1);
        let mut tmp = vec![0.0f32; self.data.len()];
        for _ in 0..3 {
            box_blur_h(&self.data, &mut tmp, self.w, self.h, r);
            box_blur_v(&tmp, &mut self.data, self.w, self.h, r);
        }
    }
}

fn box_blur_h(src: &[f32], dst: &mut [f32], w: usize, h: usize, r: usize) {
    let norm = 1.0 / (2 * r + 1) as f32;
    for y in 0..h {
        let row = &src[y * w..y * w + w];
        let mut acc: f32 = row.iter().take(r.min(w - 1) + 1).sum();
        for x in 0..w {
            dst[y * w + x] = acc * norm;
            if x + r + 1 < w {
                acc += row[x + r + 1];
            }
            if x >= r {
                acc -= row[x - r];
            }
        }
    }
}

fn box_blur_v(src: &[f32], dst: &mut [f32], w: usize, h: usize, r: usize) {
    let norm = 1.0 / (2 * r + 1) as f32;
    for x in 0..w {
        let mut acc = 0.0;
        for y in 0..=r.min(h - 1) {
            acc += src[y * w + x];
        }
        for y in 0..h {
            dst[y * w + x] = acc * norm;
            if y + r + 1 < h {
                acc += src[(y + r + 1) * w + x];
            }
            if y >= r {
                acc -= src[(y - r) * w + x];
            }
        }
    }
}

/// Premultiplied RGBA canvas.
pub struct Canvas {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<[f32; 4]>,
    clips: Vec<RectF>,
    layers: Vec<(Vec<[f32; 4]>, f32)>,
}

fn premul(c: Color, alpha: f32) -> [f32; 4] {
    let a = c.a as f32 / 255.0 * alpha;
    [
        c.r as f32 / 255.0 * a,
        c.g as f32 / 255.0 * a,
        c.b as f32 / 255.0 * a,
        a,
    ]
}

#[inline]
fn over(dst: &mut [f32; 4], src: [f32; 4]) {
    let ia = 1.0 - src[3];
    dst[0] = src[0] + dst[0] * ia;
    dst[1] = src[1] + dst[1] * ia;
    dst[2] = src[2] + dst[2] * ia;
    dst[3] = src[3] + dst[3] * ia;
}

impl Canvas {
    /// Creates a canvas filled with a color.
    pub fn new(width: usize, height: usize, bg: Color) -> Canvas {
        let p = premul(bg, 1.0);
        Canvas {
            width,
            height,
            pixels: vec![p; width * height],
            clips: Vec::new(),
            layers: Vec::new(),
        }
    }

    /// The current clip rectangle.
    pub fn clip(&self) -> RectF {
        let full = RectF::new(0.0, 0.0, self.width as f32, self.height as f32);
        self.clips.last().copied().unwrap_or(full)
    }

    pub fn push_clip(&mut self, r: RectF) {
        let c = self.clip().intersect(&r);
        self.clips.push(c);
    }

    pub fn pop_clip(&mut self) {
        self.clips.pop();
    }

    /// Starts a transparent layer composited with `opacity` on pop.
    pub fn push_layer(&mut self, opacity: f32) {
        let fresh = vec![[0.0; 4]; self.width * self.height];
        let old = std::mem::replace(&mut self.pixels, fresh);
        self.layers.push((old, opacity));
    }

    pub fn pop_layer(&mut self) {
        if let Some((mut below, opacity)) = self.layers.pop() {
            for (d, s) in below.iter_mut().zip(self.pixels.iter()) {
                if s[3] > 0.0 {
                    over(
                        d,
                        [
                            s[0] * opacity,
                            s[1] * opacity,
                            s[2] * opacity,
                            s[3] * opacity,
                        ],
                    );
                }
            }
            self.pixels = below;
        }
    }

    fn clip_bounds(&self) -> (i32, i32, i32, i32) {
        let c = self.clip();
        (
            c.x.floor().max(0.0) as i32,
            c.y.floor().max(0.0) as i32,
            (c.right().ceil() as i32).min(self.width as i32),
            (c.bottom().ceil() as i32).min(self.height as i32),
        )
    }

    /// Coverage of the clip rectangle for a pixel (handles fractional clips).
    fn clip_cov(&self, x: i32, y: i32) -> f32 {
        let c = self.clip();
        let cx = ((c.right().min(x as f32 + 1.0)) - c.x.max(x as f32)).clamp(0.0, 1.0);
        let cy = ((c.bottom().min(y as f32 + 1.0)) - c.y.max(y as f32)).clamp(0.0, 1.0);
        cx * cy
    }

    #[inline]
    fn blend_px(&mut self, x: i32, y: i32, src: [f32; 4], cov: f32) {
        if cov <= 0.0 {
            return;
        }
        let i = y as usize * self.width + x as usize;
        let s = [src[0] * cov, src[1] * cov, src[2] * cov, src[3] * cov];
        over(&mut self.pixels[i], s);
    }

    /// Fills an axis-aligned rectangle with anti-aliased edges.
    pub fn fill_rect(&mut self, r: RectF, color: Color) {
        if color.a == 0 || r.is_empty() {
            return;
        }
        let src = premul(color, 1.0);
        let (cx0, cy0, cx1, cy1) = self.clip_bounds();
        let x0 = (r.x.floor() as i32).max(cx0);
        let y0 = (r.y.floor() as i32).max(cy0);
        let x1 = (r.right().ceil() as i32).min(cx1);
        let y1 = (r.bottom().ceil() as i32).min(cy1);
        for y in y0..y1 {
            let cy = (r.bottom().min(y as f32 + 1.0) - r.y.max(y as f32)).clamp(0.0, 1.0);
            for x in x0..x1 {
                let cx = (r.right().min(x as f32 + 1.0) - r.x.max(x as f32)).clamp(0.0, 1.0);
                let cov = cx * cy * self.clip_cov(x, y);
                self.blend_px(x, y, src, cov);
            }
        }
    }

    /// Fills a mask with a solid color.
    pub fn fill_mask(&mut self, m: &Mask, color: Color) {
        if color.a == 0 {
            return;
        }
        let src = premul(color, 1.0);
        self.fill_mask_with(m, |_, _| src);
    }

    /// Fills a mask with a per-pixel premultiplied color function.
    pub fn fill_mask_with(&mut self, m: &Mask, mut f: impl FnMut(i32, i32) -> [f32; 4]) {
        let (cx0, cy0, cx1, cy1) = self.clip_bounds();
        let x0 = m.x0.max(cx0);
        let y0 = m.y0.max(cy0);
        let x1 = (m.x0 + m.w as i32).min(cx1);
        let y1 = (m.y0 + m.h as i32).min(cy1);
        for y in y0..y1 {
            for x in x0..x1 {
                let cov = m.data[(y - m.y0) as usize * m.w + (x - m.x0) as usize];
                if cov > 0.0 {
                    let c = cov * self.clip_cov(x, y);
                    let src = f(x, y);
                    self.blend_px(x, y, src, c);
                }
            }
        }
    }

    /// Fills polygons with a color.
    pub fn fill_polygons(&mut self, polys: &[Vec<Vec2>], color: Color) {
        let Some(b) = bounds(polys) else {
            return;
        };
        let region = b.intersect(&self.clip().inflate(1.0));
        if region.is_empty() {
            return;
        }
        let m = Mask::from_polygons(region, polys);
        self.fill_mask(&m, color);
    }

    /// Fills a rounded rectangle.
    pub fn fill_rrect(&mut self, r: RectF, radii: Radii, color: Color) {
        if radii.iter().all(|&v| v <= 0.0) {
            self.fill_rect(r, color);
        } else {
            self.fill_polygons(&[rrect_points(&r, radii)], color);
        }
    }

    /// Draws a glyph bitmap with its pen at `(pen_x, baseline)` in whole pixels.
    pub fn draw_glyph(&mut self, g: &GlyphBitmap, pen_x: i32, baseline: i32, color: Color) {
        let src = premul(color, 1.0);
        let (cx0, cy0, cx1, cy1) = self.clip_bounds();
        let gx = pen_x + g.left;
        let gy = baseline + g.top;
        for row in 0..g.height as i32 {
            let y = gy + row;
            if y < cy0 || y >= cy1 {
                continue;
            }
            for col in 0..g.width as i32 {
                let x = gx + col;
                if x < cx0 || x >= cx1 {
                    continue;
                }
                let cov = g.coverage[(row as usize) * g.width + col as usize];
                if cov > 0 {
                    let c = cov as f32 / 255.0 * self.clip_cov(x, y);
                    self.blend_px(x, y, src, c);
                }
            }
        }
    }

    /// Draws an RGBA image (not premultiplied) scaled into `dest` with
    /// bilinear filtering, optionally masked.
    pub fn draw_image(
        &mut self,
        rgba: &[u8],
        iw: usize,
        ih: usize,
        dest: RectF,
        mask: Option<&Mask>,
        opacity: f32,
    ) {
        if iw == 0 || ih == 0 || dest.is_empty() || rgba.len() < iw * ih * 4 {
            return;
        }
        let (cx0, cy0, cx1, cy1) = self.clip_bounds();
        let x0 = (dest.x.floor() as i32).max(cx0);
        let y0 = (dest.y.floor() as i32).max(cy0);
        let x1 = (dest.right().ceil() as i32).min(cx1);
        let y1 = (dest.bottom().ceil() as i32).min(cy1);
        let sx = iw as f32 / dest.w;
        let sy = ih as f32 / dest.h;
        let fetch = |x: i32, y: i32| -> [f32; 4] {
            let x = x.clamp(0, iw as i32 - 1) as usize;
            let y = y.clamp(0, ih as i32 - 1) as usize;
            let p = &rgba[(y * iw + x) * 4..(y * iw + x) * 4 + 4];
            let a = p[3] as f32 / 255.0;
            [
                p[0] as f32 / 255.0 * a,
                p[1] as f32 / 255.0 * a,
                p[2] as f32 / 255.0 * a,
                a,
            ]
        };
        for y in y0..y1 {
            let cy = (dest.bottom().min(y as f32 + 1.0) - dest.y.max(y as f32)).clamp(0.0, 1.0);
            let v = ((y as f32 + 0.5 - dest.y) * sy - 0.5).max(0.0);
            let vy = v.floor() as i32;
            let fy = v - vy as f32;
            for x in x0..x1 {
                let cx = (dest.right().min(x as f32 + 1.0) - dest.x.max(x as f32)).clamp(0.0, 1.0);
                let mut cov = cx * cy * self.clip_cov(x, y) * opacity;
                if let Some(m) = mask {
                    cov *= m.at(x, y);
                }
                if cov <= 0.0 {
                    continue;
                }
                let u = ((x as f32 + 0.5 - dest.x) * sx - 0.5).max(0.0);
                let ux = u.floor() as i32;
                let fx = u - ux as f32;
                let a = fetch(ux, vy);
                let b = fetch(ux + 1, vy);
                let c = fetch(ux, vy + 1);
                let d = fetch(ux + 1, vy + 1);
                let mut s = [0.0f32; 4];
                for k in 0..4 {
                    let top = a[k] + (b[k] - a[k]) * fx;
                    let bot = c[k] + (d[k] - c[k]) * fx;
                    s[k] = top + (bot - top) * fy;
                }
                self.blend_px(x, y, s, cov);
            }
        }
    }

    /// Converts to non-premultiplied 8-bit RGBA.
    pub fn to_rgba8(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.pixels.len() * 4);
        for p in &self.pixels {
            let a = p[3].clamp(0.0, 1.0);
            if a <= 0.0 {
                out.extend_from_slice(&[0, 0, 0, 0]);
                continue;
            }
            let c = |v: f32| ((v / a).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            out.extend_from_slice(&[c(p[0]), c(p[1]), c(p[2]), (a * 255.0 + 0.5) as u8]);
        }
        out
    }
}

/// Bounding box of polygons.
pub fn bounds(polys: &[Vec<Vec2>]) -> Option<RectF> {
    let mut x0 = f32::MAX;
    let mut y0 = f32::MAX;
    let mut x1 = f32::MIN;
    let mut y1 = f32::MIN;
    for p in polys {
        for v in p {
            x0 = x0.min(v.x);
            y0 = y0.min(v.y);
            x1 = x1.max(v.x);
            y1 = y1.max(v.y);
        }
    }
    if x0 > x1 || !x0.is_finite() || !x1.is_finite() || !y0.is_finite() || !y1.is_finite() {
        None
    } else {
        Some(RectF::new(x0, y0, x1 - x0, y1 - y0))
    }
}

/// Converts a color to premultiplied floats (public for gradient fills).
pub fn premultiply(c: Color) -> [f32; 4] {
    premul(c, 1.0)
}
