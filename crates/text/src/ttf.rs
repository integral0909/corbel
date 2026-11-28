//! A TrueType font parser.
//!
//! Reads the tables needed to lay out and draw text: `head`, `hhea`, `maxp`,
//! `hmtx`, `cmap` (formats 4 and 12), `loca`, `glyf` (simple and composite
//! glyphs), `kern` (format 0), `post` and `OS/2`. Hinting is ignored.

use std::collections::HashMap;
use std::fmt;

/// Errors from parsing a font file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FontError {
    Truncated,
    MissingTable(&'static str),
    Unsupported(&'static str),
}

impl fmt::Display for FontError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FontError::Truncated => write!(f, "font data is truncated"),
            FontError::MissingTable(t) => write!(f, "font has no '{t}' table"),
            FontError::Unsupported(w) => write!(f, "unsupported font feature: {w}"),
        }
    }
}

impl std::error::Error for FontError {}

#[derive(Clone, Copy)]
struct Reader<'a> {
    data: &'a [u8],
}

impl<'a> Reader<'a> {
    fn u8(&self, off: usize) -> Result<u8, FontError> {
        self.data.get(off).copied().ok_or(FontError::Truncated)
    }
    fn u16(&self, off: usize) -> Result<u16, FontError> {
        let b = self.data.get(off..off + 2).ok_or(FontError::Truncated)?;
        Ok(u16::from_be_bytes([b[0], b[1]]))
    }
    fn i16(&self, off: usize) -> Result<i16, FontError> {
        Ok(self.u16(off)? as i16)
    }
    fn u32(&self, off: usize) -> Result<u32, FontError> {
        let b = self.data.get(off..off + 4).ok_or(FontError::Truncated)?;
        Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn slice(&self, off: usize, len: usize) -> Result<&'a [u8], FontError> {
        self.data.get(off..off + len).ok_or(FontError::Truncated)
    }
}

/// A point of an outline in font units (y up).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

/// One outline segment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Segment {
    Move(Point),
    Line(Point),
    Quad(Point, Point),
    Close,
}

/// A glyph outline plus its bounding box, in font units.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outline {
    pub segments: Vec<Segment>,
    pub x_min: f32,
    pub y_min: f32,
    pub x_max: f32,
    pub y_max: f32,
}

#[derive(Clone, Debug)]
enum Cmap {
    Format4 {
        segments: Vec<(u16, u16, i16, u16, usize)>,
    },
    Format12(Vec<(u32, u32, u32)>),
}

/// A parsed TrueType font. Holds a reference to the file data.
#[derive(Clone)]
pub struct Font<'a> {
    data: Reader<'a>,
    pub units_per_em: u16,
    pub ascender: i16,
    pub descender: i16,
    pub line_gap: i16,
    pub num_glyphs: u16,
    pub x_height: Option<i16>,
    pub cap_height: Option<i16>,
    pub underline_position: i16,
    pub underline_thickness: i16,
    num_hmetrics: u16,
    hmtx: usize,
    loca: usize,
    loca_long: bool,
    glyf: usize,
    glyf_len: usize,
    cmap: Cmap,
    kern: HashMap<(u16, u16), i16>,
}

impl fmt::Debug for Font<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Font")
            .field("units_per_em", &self.units_per_em)
            .field("num_glyphs", &self.num_glyphs)
            .finish()
    }
}

impl<'a> Font<'a> {
    /// Parses a font from the bytes of a `.ttf` file.
    pub fn parse(data: &'a [u8]) -> Result<Font<'a>, FontError> {
        let r = Reader { data };
        let version = r.u32(0)?;
        if version != 0x0001_0000 && version != 0x7472_7565 {
            return Err(FontError::Unsupported("not a TrueType outline font"));
        }
        let num_tables = r.u16(4)? as usize;
        let mut tables: HashMap<[u8; 4], (usize, usize)> = HashMap::new();
        for i in 0..num_tables {
            let rec = 12 + 16 * i;
            let tag = r.slice(rec, 4)?;
            let off = r.u32(rec + 8)? as usize;
            let len = r.u32(rec + 12)? as usize;
            if off.checked_add(len).is_none_or(|end| end > data.len()) {
                return Err(FontError::Truncated);
            }
            tables.insert([tag[0], tag[1], tag[2], tag[3]], (off, len));
        }
        let get = |t: &'static str| -> Result<(usize, usize), FontError> {
            let b = t.as_bytes();
            tables
                .get(&[b[0], b[1], b[2], b[3]])
                .copied()
                .ok_or(FontError::MissingTable(t))
        };
        let (head, _) = get("head")?;
        let units_per_em = r.u16(head + 18)?.max(16);
        let loca_long = r.i16(head + 50)? != 0;
        let (hhea, _) = get("hhea")?;
        let ascender = r.i16(hhea + 4)?;
        let descender = r.i16(hhea + 6)?;
        let line_gap = r.i16(hhea + 8)?;
        let num_hmetrics = r.u16(hhea + 34)?;
        let (maxp, _) = get("maxp")?;
        let num_glyphs = r.u16(maxp + 4)?;
        let (hmtx, _) = get("hmtx")?;
        let (loca, _) = get("loca")?;
        let (glyf, glyf_len) = get("glyf")?;
        let (cmap_off, _) = get("cmap")?;
        let cmap = parse_cmap(r, cmap_off)?;
        let kern = match get("kern") {
            Ok((k, _)) => parse_kern(r, k).unwrap_or_default(),
            Err(_) => HashMap::new(),
        };
        let (mut x_height, mut cap_height) = (None, None);
        if let Ok((os2, len)) = get("OS/2") {
            let ver = r.u16(os2)?;
            if ver >= 2 && len >= 90 {
                x_height = Some(r.i16(os2 + 86)?);
                cap_height = Some(r.i16(os2 + 88)?);
            }
        }
        let (mut underline_position, mut underline_thickness) =
            (-(units_per_em as i16) / 10, (units_per_em / 20) as i16);
        if let Ok((post, _)) = get("post") {
            underline_position = r.i16(post + 8)?;
            underline_thickness = r.i16(post + 10)?;
        }
        let mut font = Font {
            data: r,
            units_per_em,
            ascender,
            descender,
            line_gap,
            num_glyphs,
            x_height,
            cap_height,
            underline_position,
            underline_thickness,
            num_hmetrics,
            hmtx,
            loca,
            loca_long,
            glyf,
            glyf_len,
            cmap,
            kern,
        };
        if font.x_height.is_none() {
            // Measure the 'x' glyph instead.
            if let Some(g) = font.glyph_index('x') {
                if let Ok(o) = font.outline(g) {
                    font.x_height = Some(o.y_max as i16);
                }
            }
        }
        if font.cap_height.is_none() {
            if let Some(g) = font.glyph_index('H') {
                if let Ok(o) = font.outline(g) {
                    font.cap_height = Some(o.y_max as i16);
                }
            }
        }
        Ok(font)
    }

    /// Maps a character to a glyph id (`None` when the font lacks it).
    pub fn glyph_index(&self, c: char) -> Option<u16> {
        let cp = c as u32;
        let g = match &self.cmap {
            Cmap::Format4 { segments } => {
                if cp > 0xFFFF {
                    return None;
                }
                let cp = cp as u16;
                // Binary search on end codes.
                let idx = segments.partition_point(|s| s.1 < cp);
                let &(start, end, delta, range_offset, ro_pos) = segments.get(idx)?;
                if cp < start || cp > end {
                    return None;
                }
                if range_offset == 0 {
                    (cp as i32 + delta as i32) as u16
                } else {
                    let addr = ro_pos + range_offset as usize + 2 * (cp - start) as usize;
                    let g = self.data.u16(addr).ok()?;
                    if g == 0 {
                        0
                    } else {
                        (g as i32 + delta as i32) as u16
                    }
                }
            }
            Cmap::Format12(groups) => {
                let idx = groups.partition_point(|g| g.1 < cp);
                let &(start, end, gid) = groups.get(idx)?;
                if cp < start || cp > end {
                    return None;
                }
                (gid + (cp - start)) as u16
            }
        };
        if g == 0 || g >= self.num_glyphs {
            None
        } else {
            Some(g)
        }
    }

    /// Advance width in font units.
    pub fn advance(&self, glyph: u16) -> u16 {
        let n = self.num_hmetrics.max(1);
        let i = glyph.min(n - 1) as usize;
        self.data.u16(self.hmtx + 4 * i).unwrap_or(0)
    }

    /// Kerning adjustment between two glyphs, in font units.
    pub fn kerning(&self, left: u16, right: u16) -> i16 {
        if self.kern.is_empty() {
            return 0;
        }
        self.kern.get(&(left, right)).copied().unwrap_or(0)
    }

    pub fn has_kerning(&self) -> bool {
        !self.kern.is_empty()
    }

    fn glyph_range(&self, glyph: u16) -> Option<(usize, usize)> {
        if glyph >= self.num_glyphs {
            return None;
        }
        let g = glyph as usize;
        let (a, b) = if self.loca_long {
            (
                self.data.u32(self.loca + 4 * g).ok()? as usize,
                self.data.u32(self.loca + 4 * g + 4).ok()? as usize,
            )
        } else {
            (
                self.data.u16(self.loca + 2 * g).ok()? as usize * 2,
                self.data.u16(self.loca + 2 * g + 2).ok()? as usize * 2,
            )
        };
        if b <= a || b > self.glyf_len {
            return None;
        }
        Some((self.glyf + a, b - a))
    }

    /// Returns the outline of a glyph. Empty glyphs (like space) give an
    /// empty outline.
    pub fn outline(&self, glyph: u16) -> Result<Outline, FontError> {
        let mut out = Outline::default();
        self.append_outline(glyph, [1.0, 0.0, 0.0, 1.0, 0.0, 0.0], &mut out, 0)?;
        if out.segments.is_empty() {
            return Ok(Outline::default());
        }
        // Compute the bounding box from the points.
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for s in &out.segments {
            let pts: &[Point] = match s {
                Segment::Move(p) | Segment::Line(p) => std::slice::from_ref(p),
                Segment::Quad(a, b) => {
                    for p in [a, b] {
                        x0 = x0.min(p.x);
                        y0 = y0.min(p.y);
                        x1 = x1.max(p.x);
                        y1 = y1.max(p.y);
                    }
                    &[]
                }
                Segment::Close => &[],
            };
            for p in pts {
                x0 = x0.min(p.x);
                y0 = y0.min(p.y);
                x1 = x1.max(p.x);
                y1 = y1.max(p.y);
            }
        }
        out.x_min = x0;
        out.y_min = y0;
        out.x_max = x1;
        out.y_max = y1;
        Ok(out)
    }

    fn append_outline(
        &self,
        glyph: u16,
        m: [f32; 6],
        out: &mut Outline,
        depth: u32,
    ) -> Result<(), FontError> {
        if depth > 8 {
            return Err(FontError::Unsupported("composite glyph nesting too deep"));
        }
        let Some((off, len)) = self.glyph_range(glyph) else {
            return Ok(());
        };
        let r = Reader {
            data: self.data.slice(off, len)?,
        };
        let num_contours = r.i16(0)?;
        if num_contours >= 0 {
            self.simple_glyph(r, num_contours as usize, m, out)
        } else {
            self.composite_glyph(r, m, out, depth)
        }
    }

    fn simple_glyph(
        &self,
        r: Reader,
        num_contours: usize,
        m: [f32; 6],
        out: &mut Outline,
    ) -> Result<(), FontError> {
        let mut end_pts = Vec::with_capacity(num_contours);
        for i in 0..num_contours {
            end_pts.push(r.u16(10 + 2 * i)? as usize);
        }
        let num_points = end_pts.last().map_or(0, |&e| e + 1);
        let ins_len = r.u16(10 + 2 * num_contours)? as usize;
        let mut p = 12 + 2 * num_contours + ins_len;
        let mut flags = Vec::with_capacity(num_points);
        while flags.len() < num_points {
            let f = r.u8(p)?;
            p += 1;
            flags.push(f);
            if f & 8 != 0 {
                let rep = r.u8(p)?;
                p += 1;
                for _ in 0..rep {
                    if flags.len() < num_points {
                        flags.push(f);
                    }
                }
            }
        }
        let mut xs = Vec::with_capacity(num_points);
        let mut v: i32 = 0;
        for &f in &flags {
            if f & 2 != 0 {
                let d = r.u8(p)? as i32;
                p += 1;
                v += if f & 16 != 0 { d } else { -d };
            } else if f & 16 == 0 {
                v += r.i16(p)? as i32;
                p += 2;
            }
            xs.push(v);
        }
        let mut ys = Vec::with_capacity(num_points);
        v = 0;
        for &f in &flags {
            if f & 4 != 0 {
                let d = r.u8(p)? as i32;
                p += 1;
                v += if f & 32 != 0 { d } else { -d };
            } else if f & 32 == 0 {
                v += r.i16(p)? as i32;
                p += 2;
            }
            ys.push(v);
        }
        let tf = |i: usize| {
            let (x, y) = (xs[i] as f32, ys[i] as f32);
            Point {
                x: m[0] * x + m[2] * y + m[4],
                y: m[1] * x + m[3] * y + m[5],
            }
        };
        let mut start = 0;
        for &end in &end_pts {
            if end < start || end >= num_points {
                return Err(FontError::Truncated);
            }
            let n = end - start + 1;
            let on = |i: usize| flags[start + (i % n)] & 1 != 0;
            let pt = |i: usize| tf(start + (i % n));
            // Find a starting on-curve point (or synthesise a midpoint).
            let first_on = (0..n).find(|&i| on(i));
            let (start_pt, first_idx) = match first_on {
                Some(i) => (pt(i), i),
                None => {
                    let a = pt(0);
                    let b = pt(1);
                    (
                        Point {
                            x: (a.x + b.x) / 2.0,
                            y: (a.y + b.y) / 2.0,
                        },
                        0,
                    )
                }
            };
            out.segments.push(Segment::Move(start_pt));
            let mut ctrl: Option<Point> = None;
            for k in 1..=n {
                let i = first_idx + k;
                let p = pt(i);
                if on(i) {
                    match ctrl.take() {
                        Some(c) => out.segments.push(Segment::Quad(c, p)),
                        None => out.segments.push(Segment::Line(p)),
                    }
                } else {
                    if let Some(c) = ctrl {
                        let mid = Point {
                            x: (c.x + p.x) / 2.0,
                            y: (c.y + p.y) / 2.0,
                        };
                        out.segments.push(Segment::Quad(c, mid));
                    }
                    ctrl = Some(p);
                }
            }
            if let Some(c) = ctrl {
                out.segments.push(Segment::Quad(c, start_pt));
            }
            out.segments.push(Segment::Close);
            start = end + 1;
        }
        Ok(())
    }

    fn composite_glyph(
        &self,
        r: Reader,
        m: [f32; 6],
        out: &mut Outline,
        depth: u32,
    ) -> Result<(), FontError> {
        let mut p = 10;
        loop {
            let flags = r.u16(p)?;
            let glyph = r.u16(p + 2)?;
            p += 4;
            let (dx, dy) = if flags & 1 != 0 {
                let v = (r.i16(p)? as f32, r.i16(p + 2)? as f32);
                p += 4;
                v
            } else {
                let v = (r.u8(p)? as i8 as f32, r.u8(p + 1)? as i8 as f32);
                p += 2;
                v
            };
            let f2dot14 = |v: i16| v as f32 / 16384.0;
            let (mut a, mut b, mut c, mut d) = (1.0, 0.0, 0.0, 1.0);
            if flags & 8 != 0 {
                a = f2dot14(r.i16(p)?);
                d = a;
                p += 2;
            } else if flags & 0x40 != 0 {
                a = f2dot14(r.i16(p)?);
                d = f2dot14(r.i16(p + 2)?);
                p += 4;
            } else if flags & 0x80 != 0 {
                a = f2dot14(r.i16(p)?);
                b = f2dot14(r.i16(p + 2)?);
                c = f2dot14(r.i16(p + 4)?);
                d = f2dot14(r.i16(p + 6)?);
                p += 8;
            }
            if flags & 2 == 0 {
                return Err(FontError::Unsupported("point-matched composite glyphs"));
            }
            // Compose: child transform first, then the parent's.
            let child = [a, b, c, d, dx, dy];
            let comb = [
                m[0] * child[0] + m[2] * child[1],
                m[1] * child[0] + m[3] * child[1],
                m[0] * child[2] + m[2] * child[3],
                m[1] * child[2] + m[3] * child[3],
                m[0] * child[4] + m[2] * child[5] + m[4],
                m[1] * child[4] + m[3] * child[5] + m[5],
            ];
            self.append_outline(glyph, comb, out, depth + 1)?;
            if flags & 0x20 == 0 {
                break;
            }
        }
        Ok(())
    }
}

fn parse_cmap(r: Reader, off: usize) -> Result<Cmap, FontError> {
    let n = r.u16(off + 2)? as usize;
    let mut best4 = None;
    let mut best12 = None;
    for i in 0..n {
        let rec = off + 4 + 8 * i;
        let platform = r.u16(rec)?;
        let encoding = r.u16(rec + 2)?;
        let sub = off + r.u32(rec + 4)? as usize;
        let format = r.u16(sub)?;
        let unicode = platform == 0 || (platform == 3 && (encoding == 1 || encoding == 10));
        if !unicode {
            continue;
        }
        match format {
            4 if best4.is_none() => best4 = Some(sub),
            12 if best12.is_none() => best12 = Some(sub),
            _ => {}
        }
    }
    if let Some(sub) = best12 {
        let n = r.u32(sub + 12)? as usize;
        let mut groups = Vec::with_capacity(n);
        for i in 0..n {
            let g = sub + 16 + 12 * i;
            groups.push((r.u32(g)?, r.u32(g + 4)?, r.u32(g + 8)?));
        }
        groups.sort_by_key(|g| g.1);
        return Ok(Cmap::Format12(groups));
    }
    let sub = best4.ok_or(FontError::Unsupported("no unicode cmap"))?;
    let seg_x2 = r.u16(sub + 6)? as usize;
    let segs = seg_x2 / 2;
    let ends = sub + 14;
    let starts = ends + seg_x2 + 2;
    let deltas = starts + seg_x2;
    let range_offsets = deltas + seg_x2;
    let mut segments = Vec::with_capacity(segs);
    for i in 0..segs {
        segments.push((
            r.u16(starts + 2 * i)?,
            r.u16(ends + 2 * i)?,
            r.i16(deltas + 2 * i)?,
            r.u16(range_offsets + 2 * i)?,
            range_offsets + 2 * i,
        ));
    }
    Ok(Cmap::Format4 { segments })
}

fn parse_kern(r: Reader, off: usize) -> Result<HashMap<(u16, u16), i16>, FontError> {
    let mut map = HashMap::new();
    let version = r.u16(off)?;
    if version != 0 {
        return Ok(map);
    }
    let n = r.u16(off + 2)? as usize;
    let mut p = off + 4;
    for _ in 0..n {
        let len = r.u16(p + 2)? as usize;
        let coverage = r.u16(p + 4)?;
        let format = coverage >> 8;
        let horizontal = coverage & 1 != 0;
        if format == 0 && horizontal {
            let pairs = r.u16(p + 6)? as usize;
            for i in 0..pairs {
                let e = p + 14 + 6 * i;
                map.insert((r.u16(e)?, r.u16(e + 2)?), r.i16(e + 4)?);
            }
        }
        if len == 0 {
            break;
        }
        p += len;
    }
    Ok(map)
}
