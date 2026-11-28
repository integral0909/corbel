//! An anti-aliased scanline rasterizer.
//!
//! Each line segment adds its signed area to an accumulation buffer; a
//! running sum along each row then gives the exact coverage of every pixel.
//! Quadratic curves are flattened into lines first. The result treats
//! overlapping contours of the same direction as covered once and contours of
//! opposite direction as holes, which suits glyphs and the shapes used by the
//! painter (rectangles, rounded rectangles and rings).

/// A 2D point in pixel space (y down).
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Vec2 {
    pub x: f32,
    pub y: f32,
}

impl Vec2 {
    pub fn new(x: f32, y: f32) -> Self {
        Vec2 { x, y }
    }
    fn lerp(self, o: Vec2, t: f32) -> Vec2 {
        Vec2::new(self.x + (o.x - self.x) * t, self.y + (o.y - self.y) * t)
    }
}

/// Accumulates path coverage for a `width` x `height` area.
pub struct Rasterizer {
    width: usize,
    height: usize,
    acc: Vec<f32>,
    stride: usize,
    /// Rows touched, to skip empty work.
    min_row: usize,
    max_row: usize,
}

impl Rasterizer {
    pub fn new(width: usize, height: usize) -> Self {
        let stride = width + 3;
        Rasterizer {
            width,
            height,
            acc: vec![0.0; stride * height],
            stride,
            min_row: usize::MAX,
            max_row: 0,
        }
    }

    pub fn width(&self) -> usize {
        self.width
    }

    pub fn height(&self) -> usize {
        self.height
    }

    /// Adds a straight edge.
    pub fn line(&mut self, p0: Vec2, p1: Vec2) {
        if !(p0.x.is_finite() && p0.y.is_finite() && p1.x.is_finite() && p1.y.is_finite()) {
            return;
        }
        if (p0.y - p1.y).abs() < 1e-6 {
            return;
        }
        let (dir, p0, p1) = if p0.y < p1.y {
            (1.0f32, p0, p1)
        } else {
            (-1.0f32, p1, p0)
        };
        let h = self.height as f32;
        if p1.y <= 0.0 || p0.y >= h {
            return;
        }
        let w = self.width as f32;
        let dxdy = (p1.x - p0.x) / (p1.y - p0.y);
        let mut x = p0.x;
        let y_start = if p0.y < 0.0 {
            x -= p0.y * dxdy;
            0.0
        } else {
            p0.y
        };
        let y_end = p1.y.min(h);
        let row0 = y_start as usize;
        let row1 = (y_end.ceil() as usize).min(self.height);
        self.min_row = self.min_row.min(row0);
        self.max_row = self.max_row.max(row1);
        for row in row0..row1 {
            let line_start = row * self.stride;
            let dy = ((row + 1) as f32).min(y_end) - (row as f32).max(y_start);
            let xnext = x + dxdy * dy;
            let d = dy * dir;
            let (xa, xb) = if x < xnext { (x, xnext) } else { (xnext, x) };
            // Clamp into the buffer. Coverage left of 0 piles up at column 0,
            // which gives the same running sums.
            let x0 = xa.clamp(0.0, w);
            let x1 = xb.clamp(0.0, w);
            let x0floor = x0.floor();
            let x0i = x0floor as usize;
            let x1ceil = x1.ceil();
            let x1i = x1ceil as usize;
            let a = &mut self.acc[line_start..line_start + self.stride];
            if x1i <= x0i + 1 {
                let xmf = 0.5 * (x0 + x1) - x0floor;
                a[x0i] += d - d * xmf;
                a[x0i + 1] += d * xmf;
            } else {
                let s = 1.0 / (x1 - x0);
                let x0f = x0 - x0floor;
                let a0 = 0.5 * s * (1.0 - x0f) * (1.0 - x0f);
                let x1f = x1 - x1ceil + 1.0;
                let am = 0.5 * s * x1f * x1f;
                a[x0i] += d * a0;
                if x1i == x0i + 2 {
                    a[x0i + 1] += d * (1.0 - a0 - am);
                } else {
                    let a1 = s * (1.5 - x0f);
                    a[x0i + 1] += d * (a1 - a0);
                    for v in a.iter_mut().take(x1i - 1).skip(x0i + 2) {
                        *v += d * s;
                    }
                    let a2 = a1 + (x1i - x0i - 3) as f32 * s;
                    a[x1i - 1] += d * (1.0 - a2 - am);
                }
                a[x1i] += d * am;
            }
            x = xnext;
        }
    }

    /// Adds a quadratic Bézier edge, flattened into lines.
    pub fn quad(&mut self, p0: Vec2, c: Vec2, p1: Vec2) {
        let dev = ((p0.x - 2.0 * c.x + p1.x).powi(2) + (p0.y - 2.0 * c.y + p1.y).powi(2)).sqrt();
        if !dev.is_finite() {
            return;
        }
        if dev < 0.333 {
            self.line(p0, p1);
            return;
        }
        let n = (1 + (3.0 * dev).sqrt().floor() as usize).min(64);
        let mut prev = p0;
        for i in 1..=n {
            let t = i as f32 / n as f32;
            let a = p0.lerp(c, t);
            let b = c.lerp(p1, t);
            let p = a.lerp(b, t);
            self.line(prev, p);
            prev = p;
        }
    }

    /// Adds a cubic Bézier edge, flattened into lines.
    pub fn cubic(&mut self, p0: Vec2, c0: Vec2, c1: Vec2, p1: Vec2) {
        let len = ((c0.x - p0.x).abs() + (c0.y - p0.y).abs())
            + ((c1.x - c0.x).abs() + (c1.y - c0.y).abs())
            + ((p1.x - c1.x).abs() + (p1.y - c1.y).abs());
        if !len.is_finite() {
            return;
        }
        let n = ((len / 3.0).ceil() as usize).clamp(1, 64);
        let mut prev = p0;
        for i in 1..=n {
            let t = i as f32 / n as f32;
            let mt = 1.0 - t;
            let p = Vec2::new(
                mt * mt * mt * p0.x
                    + 3.0 * mt * mt * t * c0.x
                    + 3.0 * mt * t * t * c1.x
                    + t * t * t * p1.x,
                mt * mt * mt * p0.y
                    + 3.0 * mt * mt * t * c0.y
                    + 3.0 * mt * t * t * c1.y
                    + t * t * t * p1.y,
            );
            self.line(prev, p);
            prev = p;
        }
    }

    /// Adds a closed polygon.
    pub fn polygon(&mut self, pts: &[Vec2]) {
        if pts.len() < 2 {
            return;
        }
        for i in 0..pts.len() {
            self.line(pts[i], pts[(i + 1) % pts.len()]);
        }
    }

    /// Calls `f(row, coverage)` for every row that may have coverage.
    /// Coverage values are in 0..=1.
    pub fn for_each_row(&self, mut f: impl FnMut(usize, &[f32])) {
        if self.min_row == usize::MAX {
            return;
        }
        let mut row_buf = vec![0.0f32; self.width];
        for row in self.min_row..self.max_row.min(self.height) {
            let a = &self.acc[row * self.stride..row * self.stride + self.stride];
            let mut sum = 0.0;
            let mut any = false;
            for (x, out) in row_buf.iter_mut().enumerate() {
                sum += a[x];
                let c = sum.abs().min(1.0);
                *out = c;
                any |= c > 0.0;
            }
            if any {
                f(row, &row_buf);
            }
        }
    }

    /// Returns coverage as bytes (0..=255), row major.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = vec![0u8; self.width * self.height];
        let w = self.width;
        self.for_each_row(|row, cov| {
            for (x, c) in cov.iter().enumerate() {
                out[row * w + x] = (c * 255.0 + 0.5) as u8;
            }
        });
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn square_has_full_coverage_inside() {
        let mut r = Rasterizer::new(10, 10);
        r.polygon(&[
            Vec2::new(2.0, 2.0),
            Vec2::new(8.0, 2.0),
            Vec2::new(8.0, 8.0),
            Vec2::new(2.0, 8.0),
        ]);
        let b = r.to_bytes();
        assert_eq!(b[5 * 10 + 5], 255);
        assert_eq!(b[5 * 10 + 1], 0);
        assert_eq!(b[10 + 5], 0);
        assert_eq!(b.iter().filter(|&&v| v == 255).count(), 36);
    }

    #[test]
    fn half_pixel_edge_is_half_covered() {
        let mut r = Rasterizer::new(4, 1);
        r.polygon(&[
            Vec2::new(0.0, 0.0),
            Vec2::new(1.5, 0.0),
            Vec2::new(1.5, 1.0),
            Vec2::new(0.0, 1.0),
        ]);
        let b = r.to_bytes();
        assert_eq!(b[0], 255);
        assert!((b[1] as i32 - 128).abs() <= 1);
        assert_eq!(b[2], 0);
    }

    #[test]
    fn opposite_winding_makes_a_hole() {
        let mut r = Rasterizer::new(10, 10);
        r.polygon(&[
            Vec2::new(0.0, 0.0),
            Vec2::new(10.0, 0.0),
            Vec2::new(10.0, 10.0),
            Vec2::new(0.0, 10.0),
        ]);
        r.polygon(&[
            Vec2::new(3.0, 3.0),
            Vec2::new(3.0, 7.0),
            Vec2::new(7.0, 7.0),
            Vec2::new(7.0, 3.0),
        ]);
        let b = r.to_bytes();
        assert_eq!(b[5 * 10 + 5], 0);
        assert_eq!(b[10 + 1], 255);
    }

    #[test]
    fn shapes_outside_are_clipped() {
        let mut r = Rasterizer::new(4, 4);
        r.polygon(&[
            Vec2::new(-10.0, -10.0),
            Vec2::new(20.0, -10.0),
            Vec2::new(20.0, 20.0),
            Vec2::new(-10.0, 20.0),
        ]);
        assert!(r.to_bytes().iter().all(|&v| v == 255));
    }
}
