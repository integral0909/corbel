//! Display list construction from the fragment tree, and its execution on a
//! [`Canvas`].
//!
//! Painting order follows CSS 2.1 Appendix E in simplified form: for each
//! stacking context the box's own background and border, then positioned
//! descendants with negative z-index, then block backgrounds, floats,
//! inline content, and finally positioned descendants with `z-index: auto`
//! or a positive z-index.

use crate::canvas::{fit_radii, rrect_points, Canvas, Mask, Radii, RectF};
use corbel_css::Color;
use corbel_layout::{Fragment, FragmentKind, ImageData};
use corbel_style::{
    BackgroundImage, BackgroundRepeat, BackgroundSize, BorderStyle, BoxShadow, ComputedStyle,
    Float, ObjectFit, Position, Visibility,
};
use corbel_text::{FaceChoice, FontSet, Vec2};
use std::rc::Rc;

/// Gradient geometry.
#[derive(Clone, Debug, PartialEq)]
pub enum Gradient {
    Linear { angle: f32, repeating: bool },
    Radial,
}

/// One display list item.
#[derive(Clone, Debug)]
pub enum Item {
    Rect {
        rect: RectF,
        radii: Radii,
        color: Color,
    },
    Border {
        rect: RectF,
        widths: [f32; 4],
        colors: [Color; 4],
        styles: [BorderStyle; 4],
        radii: Radii,
    },
    Text {
        glyphs: Vec<(FaceChoice, u16, f32)>,
        baseline: f32,
        size: f32,
        color: Color,
    },
    Image {
        image: Rc<ImageData>,
        dest: RectF,
        clip: Option<(RectF, Radii)>,
    },
    Gradient {
        rect: RectF,
        radii: Radii,
        gradient: Gradient,
        stops: Vec<(f32, Color)>,
    },
    Shadow {
        rect: RectF,
        radii: Radii,
        shadow: BoxShadow,
    },
    PushClip(RectF),
    PopClip,
    PushLayer(f32),
    PopLayer,
}

/// Loads images for CSS `url()` values.
pub type UrlLoader<'a> = dyn Fn(&str) -> Option<Rc<ImageData>> + 'a;

struct Builder<'a> {
    items: Vec<Item>,
    fonts: &'static FontSet,
    loader: &'a UrlLoader<'a>,
    canvas_bg_from: Option<*const ComputedStyle>,
}

/// The color used for the canvas: the root background, else the body's.
pub fn canvas_background(root: &Fragment) -> (Color, Option<*const ComputedStyle>) {
    let html = root
        .children
        .iter()
        .find(|c| matches!(c.kind, FragmentKind::Box));
    if let Some(h) = html {
        if !h.style.background_color.is_transparent() || h.style.background_image.is_some() {
            return (h.style.background_color, Some(Rc::as_ptr(&h.style)));
        }
        if let Some(body) = h
            .children
            .iter()
            .find(|c| matches!(c.kind, FragmentKind::Box) && c.node.is_some())
        {
            if !body.style.background_color.is_transparent() {
                return (body.style.background_color, Some(Rc::as_ptr(&body.style)));
            }
        }
    }
    (Color::WHITE, None)
}

/// Builds the display list for a laid-out page.
pub fn build_display_list(root: &Fragment, loader: &UrlLoader) -> Vec<Item> {
    let (_, from) = canvas_background(root);
    let mut b = Builder {
        items: Vec::new(),
        fonts: FontSet::shared(),
        loader,
        canvas_bg_from: from,
    };
    b.stacking_context(root, 0.0, 0.0, false);
    b.items
}

fn radii_of(s: &ComputedStyle, r: &RectF) -> Radii {
    let v = [
        s.border_radius[0].px + r.w * s.border_radius[0].pct / 100.0,
        s.border_radius[1].px + r.w * s.border_radius[1].pct / 100.0,
        s.border_radius[2].px + r.w * s.border_radius[2].pct / 100.0,
        s.border_radius[3].px + r.w * s.border_radius[3].pct / 100.0,
    ];
    fit_radii(r, v)
}

fn creates_context(f: &Fragment) -> bool {
    let s = &f.style;
    (s.position != Position::Static && (s.z_index.is_some() || s.position == Position::Fixed))
        || s.opacity < 1.0
}

fn is_positioned(f: &Fragment) -> bool {
    f.style.position != Position::Static && !matches!(f.kind, FragmentKind::Viewport)
}

struct Deferred<'f> {
    frag: &'f Fragment,
    ox: f32,
    oy: f32,
    clips: Vec<RectF>,
    z: i32,
    order: usize,
    /// Positioned with `z-index: auto`: painted like a stacking context, but
    /// its positioned descendants belong to the enclosing context.
    pseudo: bool,
}

impl Builder<'_> {
    fn stacking_context(&mut self, f: &Fragment, ox: f32, oy: f32, pseudo: bool) {
        let layer = f.style.opacity < 1.0;
        if layer {
            self.items.push(Item::PushLayer(f.style.opacity));
        }
        self.box_decorations(f, ox, oy);
        let mut positioned: Vec<Deferred> = Vec::new();
        let mut floats: Vec<(&Fragment, f32, f32, Vec<RectF>)> = Vec::new();
        let x = ox + f.rect.x;
        let y = oy + f.rect.y;
        let clip = self.overflow_clip(f, x, y);
        // Collect positioned descendants and floats.
        let mut clips = Vec::new();
        if let Some(c) = clip {
            clips.push(c);
        }
        let mut order = 0;
        for c in &f.children {
            collect(
                c,
                x,
                y,
                &mut clips,
                &mut positioned,
                &mut floats,
                &mut order,
            );
        }
        if pseudo {
            positioned.clear();
        }
        positioned.sort_by_key(|d| (d.z, d.order));
        // Negative z-index.
        for d in positioned.iter().filter(|d| d.z < 0) {
            self.deferred(d);
        }
        if let Some(c) = clip {
            self.items.push(Item::PushClip(c));
        }
        // Block backgrounds of in-flow descendants.
        for c in &f.children {
            self.block_backgrounds(c, x, y);
        }
        for (ff, fx, fy, fclips) in &floats {
            self.with_clips(fclips, |b| b.atomic(ff, *fx, *fy));
        }
        for c in &f.children {
            self.inline_content(c, x, y);
        }
        if matches!(f.kind, FragmentKind::Image(_)) {
            self.image(f, ox, oy);
        }
        if clip.is_some() {
            self.items.push(Item::PopClip);
        }
        for d in positioned.iter().filter(|d| d.z >= 0) {
            self.deferred(d);
        }
        self.outline(f, ox, oy);
        if layer {
            self.items.push(Item::PopLayer);
        }
    }

    fn deferred(&mut self, d: &Deferred) {
        let (frag, ox, oy) = (d.frag, d.ox, d.oy);
        let pseudo = d.pseudo;
        self.with_clips(&d.clips, |b| b.stacking_context(frag, ox, oy, pseudo));
    }

    fn with_clips(&mut self, clips: &[RectF], f: impl FnOnce(&mut Self)) {
        for c in clips {
            self.items.push(Item::PushClip(*c));
        }
        f(self);
        for _ in clips {
            self.items.push(Item::PopClip);
        }
    }

    /// Paints a float or inline-block as if it were a stacking context.
    fn atomic(&mut self, f: &Fragment, ox: f32, oy: f32) {
        self.stacking_context(f, ox, oy, false);
    }

    fn overflow_clip(&self, f: &Fragment, x: f32, y: f32) -> Option<RectF> {
        if matches!(f.kind, FragmentKind::Box) && f.style.overflow_x.clips() {
            let p = f.padding_rect();
            Some(RectF::new(x + p.x - f.rect.x, y + p.y - f.rect.y, p.w, p.h))
        } else {
            None
        }
    }

    fn block_backgrounds(&mut self, f: &Fragment, ox: f32, oy: f32) {
        if is_positioned(f) || creates_context(f) || is_float(f) {
            return;
        }
        match f.kind {
            FragmentKind::Box => {
                if f.style.display.is_inline_level() {
                    return;
                }
                self.box_decorations(f, ox, oy);
                let x = ox + f.rect.x;
                let y = oy + f.rect.y;
                let clip = self.overflow_clip(f, x, y);
                if let Some(c) = clip {
                    self.items.push(Item::PushClip(c));
                }
                for c in &f.children {
                    self.block_backgrounds(c, x, y);
                }
                if clip.is_some() {
                    self.items.push(Item::PopClip);
                }
            }
            FragmentKind::Image(_) if !f.style.display.is_inline_level() => {
                self.box_decorations(f, ox, oy);
            }
            _ => {}
        }
    }

    fn inline_content(&mut self, f: &Fragment, ox: f32, oy: f32) {
        if is_positioned(f) || creates_context(f) {
            return;
        }
        let x = ox + f.rect.x;
        let y = oy + f.rect.y;
        match &f.kind {
            FragmentKind::Box => {
                if is_float(f) {
                    return;
                }
                if f.style.display.is_inline_level() {
                    self.atomic(f, ox, oy);
                    return;
                }
                let clip = self.overflow_clip(f, x, y);
                if let Some(c) = clip {
                    self.items.push(Item::PushClip(c));
                }
                for c in &f.children {
                    self.inline_content(c, x, y);
                }
                if clip.is_some() {
                    self.items.push(Item::PopClip);
                }
                self.outline(f, ox, oy);
            }
            FragmentKind::Line => {
                for c in &f.children {
                    self.inline_content(c, x, y);
                }
            }
            FragmentKind::Inline => {
                self.box_decorations(f, ox, oy);
                for c in &f.children {
                    self.inline_content(c, x, y);
                }
            }
            FragmentKind::Text(_) => self.text(f, ox, oy),
            FragmentKind::Image(_) => {
                if f.style.display.is_inline_level() {
                    self.box_decorations(f, ox, oy);
                }
                self.image(f, ox, oy);
            }
            _ => {}
        }
    }

    fn box_decorations(&mut self, f: &Fragment, ox: f32, oy: f32) {
        let s = &f.style;
        if s.visibility != Visibility::Visible {
            return;
        }
        if !matches!(
            f.kind,
            FragmentKind::Box | FragmentKind::Inline | FragmentKind::Image(_)
        ) {
            return;
        }
        let r = RectF::new(ox + f.rect.x, oy + f.rect.y, f.rect.w, f.rect.h);
        if r.is_empty() && !matches!(f.kind, FragmentKind::Inline) {
            return;
        }
        let radii = radii_of(s, &r);
        for sh in s.box_shadow.iter().rev().filter(|sh| !sh.inset) {
            self.items.push(Item::Shadow {
                rect: r,
                radii,
                shadow: *sh,
            });
        }
        let is_canvas_bg = self.canvas_bg_from == Some(Rc::as_ptr(s));
        if !is_canvas_bg {
            if !s.background_color.is_transparent() {
                self.items.push(Item::Rect {
                    rect: r,
                    radii,
                    color: s.background_color,
                });
            }
            if let Some(img) = &s.background_image {
                self.background_image(f, r, radii, img);
            }
        }
        for sh in s.box_shadow.iter().rev().filter(|sh| sh.inset) {
            let p = r_inset(&r, &f.border);
            self.items.push(Item::Shadow {
                rect: p,
                radii: inner_radii(radii, &f.border),
                shadow: *sh,
            });
        }
        let b = f.border;
        if b.top + b.right + b.bottom + b.left > 0.0 {
            let mut widths = [b.top, b.right, b.bottom, b.left];
            if matches!(f.kind, FragmentKind::Inline) {
                if !f.inline_edges.0 {
                    widths[3] = 0.0;
                }
                if !f.inline_edges.1 {
                    widths[1] = 0.0;
                }
            }
            self.items.push(Item::Border {
                rect: r,
                widths,
                colors: s.border_color,
                styles: s.border_style,
                radii,
            });
        }
    }

    fn outline(&mut self, f: &Fragment, ox: f32, oy: f32) {
        let s = &f.style;
        if !s.outline_style.is_visible()
            || s.outline_width <= 0.0
            || !matches!(f.kind, FragmentKind::Box)
        {
            return;
        }
        let w = s.outline_width;
        let d = s.outline_offset + w;
        let r = RectF::new(
            ox + f.rect.x - d,
            oy + f.rect.y - d,
            f.rect.w + 2.0 * d,
            f.rect.h + 2.0 * d,
        );
        self.items.push(Item::Border {
            rect: r,
            widths: [w; 4],
            colors: [s.outline_color; 4],
            styles: [s.outline_style; 4],
            radii: [0.0; 4],
        });
    }

    fn background_image(
        &mut self,
        f: &Fragment,
        border_box: RectF,
        radii: Radii,
        img: &BackgroundImage,
    ) {
        let s = &f.style;
        let pad = r_inset(&border_box, &f.border);
        match img {
            BackgroundImage::LinearGradient {
                angle,
                stops,
                repeating,
            } => {
                let len = gradient_length(&border_box, *angle);
                self.items.push(Item::Gradient {
                    rect: border_box,
                    radii,
                    gradient: Gradient::Linear {
                        angle: *angle,
                        repeating: *repeating,
                    },
                    stops: resolve_stops(stops, len),
                });
            }
            BackgroundImage::RadialGradient { stops } => {
                let len = (border_box.w * border_box.w + border_box.h * border_box.h).sqrt() / 2.0;
                self.items.push(Item::Gradient {
                    rect: border_box,
                    radii,
                    gradient: Gradient::Radial,
                    stops: resolve_stops(stops, len),
                });
            }
            BackgroundImage::Url(u) => {
                let Some(image) = (self.loader)(u) else {
                    return;
                };
                let (iw, ih) = (image.width as f32, image.height as f32);
                if iw <= 0.0 || ih <= 0.0 {
                    return;
                }
                let (tw, th) = match s.background_size {
                    BackgroundSize::Auto => (iw, ih),
                    BackgroundSize::Cover => {
                        let sc = (pad.w / iw).max(pad.h / ih);
                        (iw * sc, ih * sc)
                    }
                    BackgroundSize::Contain => {
                        let sc = (pad.w / iw).min(pad.h / ih);
                        (iw * sc, ih * sc)
                    }
                    BackgroundSize::Explicit(w, h) => {
                        let w = w.resolve(pad.w);
                        let h = h.resolve(pad.h);
                        match (w, h) {
                            (Some(w), Some(h)) => (w, h),
                            (Some(w), None) => (w, w * ih / iw),
                            (None, Some(h)) => (h * iw / ih, h),
                            (None, None) => (iw, ih),
                        }
                    }
                };
                if tw < 0.5 || th < 0.5 {
                    return;
                }
                let px = pad.x
                    + s.background_position.0.px
                    + (pad.w - tw) * s.background_position.0.pct / 100.0;
                let py = pad.y
                    + s.background_position.1.px
                    + (pad.h - th) * s.background_position.1.pct / 100.0;
                let (rx, ry) = match s.background_repeat {
                    BackgroundRepeat::NoRepeat => (false, false),
                    BackgroundRepeat::RepeatX => (true, false),
                    BackgroundRepeat::RepeatY => (false, true),
                    _ => (true, true),
                };
                let xs: Vec<f32> = if rx {
                    let mut start = px - ((px - border_box.x) / tw).ceil() * tw;
                    let mut v = Vec::new();
                    while start < border_box.right() && v.len() < 4096 {
                        v.push(start);
                        start += tw;
                    }
                    v
                } else {
                    vec![px]
                };
                let ys: Vec<f32> = if ry {
                    let mut start = py - ((py - border_box.y) / th).ceil() * th;
                    let mut v = Vec::new();
                    while start < border_box.bottom() && v.len() < 4096 {
                        v.push(start);
                        start += th;
                    }
                    v
                } else {
                    vec![py]
                };
                if xs.len() * ys.len() > 20_000 {
                    return;
                }
                for &ty in &ys {
                    for &tx in &xs {
                        self.items.push(Item::Image {
                            image: image.clone(),
                            dest: RectF::new(tx, ty, tw, th),
                            clip: Some((border_box, radii)),
                        });
                    }
                }
            }
        }
    }

    fn image(&mut self, f: &Fragment, ox: f32, oy: f32) {
        let FragmentKind::Image(Some(image)) = &f.kind else {
            return;
        };
        if f.style.visibility != Visibility::Visible {
            return;
        }
        let r = RectF::new(ox + f.rect.x, oy + f.rect.y, f.rect.w, f.rect.h);
        let content = r_inset(&r_inset(&r, &f.border), &f.padding);
        let (iw, ih) = (image.width as f32, image.height as f32);
        if iw <= 0.0 || ih <= 0.0 || content.is_empty() {
            return;
        }
        let dest = match f.style.object_fit {
            ObjectFit::Fill => content,
            fit => {
                let sc = match fit {
                    ObjectFit::Contain => (content.w / iw).min(content.h / ih),
                    ObjectFit::Cover => (content.w / iw).max(content.h / ih),
                    ObjectFit::None => 1.0,
                    _ => (content.w / iw).min(content.h / ih).min(1.0),
                };
                let w = iw * sc;
                let h = ih * sc;
                RectF::new(
                    content.x + (content.w - w) / 2.0,
                    content.y + (content.h - h) / 2.0,
                    w,
                    h,
                )
            }
        };
        let radii = radii_of(&f.style, &r);
        let inner = inner_radii(radii, &f.border.add(&f.padding));
        self.items.push(Item::Image {
            image: image.clone(),
            dest,
            clip: Some((content, inner)),
        });
    }

    fn text(&mut self, f: &Fragment, ox: f32, oy: f32) {
        let FragmentKind::Text(run) = &f.kind else {
            return;
        };
        let s = &f.style;
        if s.visibility != Visibility::Visible || s.color.a == 0 {
            return;
        }
        let x = ox + f.rect.x;
        let baseline = (oy + f.rect.y + run.baseline).round();
        let glyphs: Vec<(FaceChoice, u16, f32)> = run
            .glyphs
            .iter()
            .map(|g| (g.face, g.glyph, x + g.x))
            .collect();
        if !glyphs.is_empty() {
            self.items.push(Item::Text {
                glyphs,
                baseline,
                size: run.size,
                color: s.color,
            });
        }
        let d = s.text_decoration;
        if d.any() {
            let m = self.fonts.metrics(run.face, run.size);
            let color = s.text_decoration_color.unwrap_or(s.color);
            let t = m.underline_thickness.max(1.0).round();
            let w = f.rect.w;
            let mut line = |y: f32| {
                self.items.push(Item::Rect {
                    rect: RectF::new(x, y.round(), w, t),
                    radii: [0.0; 4],
                    color,
                });
            };
            if d.underline {
                line(baseline + m.underline_position.max(1.0));
            }
            if d.overline {
                line(baseline - m.ascent);
            }
            if d.line_through {
                line(baseline - m.x_height / 2.0 - t / 2.0);
            }
        }
    }
}

fn is_float(f: &Fragment) -> bool {
    f.style.float != Float::None && !f.style.position.is_out_of_flow()
}

fn collect<'f>(
    f: &'f Fragment,
    ox: f32,
    oy: f32,
    clips: &mut Vec<RectF>,
    positioned: &mut Vec<Deferred<'f>>,
    floats: &mut Vec<(&'f Fragment, f32, f32, Vec<RectF>)>,
    order: &mut usize,
) {
    if is_positioned(f) || creates_context(f) {
        *order += 1;
        let pseudo = !creates_context(f);
        positioned.push(Deferred {
            frag: f,
            ox,
            oy,
            clips: clips.clone(),
            z: f.style.z_index.unwrap_or(0),
            order: *order,
            pseudo,
        });
        if pseudo {
            // Its positioned descendants join this stacking context.
            let x = ox + f.rect.x;
            let y = oy + f.rect.y;
            let clip = if matches!(f.kind, FragmentKind::Box) && f.style.overflow_x.clips() {
                let p = f.padding_rect();
                Some(RectF::new(x + p.x - f.rect.x, y + p.y - f.rect.y, p.w, p.h))
            } else {
                None
            };
            if let Some(c) = clip {
                clips.push(c);
            }
            let mut ignored_floats = Vec::new();
            for c in &f.children {
                collect_positioned_only(c, x, y, clips, positioned, &mut ignored_floats, order);
            }
            if clip.is_some() {
                clips.pop();
            }
        }
        return;
    }
    if matches!(f.kind, FragmentKind::Box) && is_float(f) {
        floats.push((f, ox, oy, clips.clone()));
        return;
    }
    // Atomic inlines paint their own descendants.
    if matches!(f.kind, FragmentKind::Box) && f.style.display.is_inline_level() {
        return;
    }
    let x = ox + f.rect.x;
    let y = oy + f.rect.y;
    let clip = if matches!(f.kind, FragmentKind::Box) && f.style.overflow_x.clips() {
        let p = f.padding_rect();
        Some(RectF::new(x + p.x - f.rect.x, y + p.y - f.rect.y, p.w, p.h))
    } else {
        None
    };
    if let Some(c) = clip {
        clips.push(c);
    }
    for c in &f.children {
        collect(c, x, y, clips, positioned, floats, order);
    }
    if clip.is_some() {
        clips.pop();
    }
}

fn r_inset(r: &RectF, e: &corbel_layout::Edges) -> RectF {
    RectF::new(
        r.x + e.left,
        r.y + e.top,
        (r.w - e.left - e.right).max(0.0),
        (r.h - e.top - e.bottom).max(0.0),
    )
}

fn inner_radii(r: Radii, e: &corbel_layout::Edges) -> Radii {
    [
        (r[0] - e.top.max(e.left)).max(0.0),
        (r[1] - e.top.max(e.right)).max(0.0),
        (r[2] - e.bottom.max(e.right)).max(0.0),
        (r[3] - e.bottom.max(e.left)).max(0.0),
    ]
}

fn gradient_length(r: &RectF, angle: f32) -> f32 {
    let a = angle.to_radians();
    (r.w * a.sin()).abs() + (r.h * a.cos()).abs()
}

fn resolve_stops(stops: &[corbel_style::ColorStop], len: f32) -> Vec<(f32, Color)> {
    let n = stops.len();
    let mut pos: Vec<Option<f32>> = stops
        .iter()
        .map(|s| {
            s.position
                .map(|p| if len > 0.0 { p.resolve(len) / len } else { 0.0 })
        })
        .collect();
    if pos[0].is_none() {
        pos[0] = Some(0.0);
    }
    if pos[n - 1].is_none() {
        pos[n - 1] = Some(1.0);
    }
    // Positions must not decrease.
    let mut last = pos[0].unwrap_or(0.0);
    for p in pos.iter_mut().flatten() {
        if *p < last {
            *p = last;
        }
        last = *p;
    }
    // Fill gaps evenly.
    let mut i = 0;
    while i < n {
        if pos[i].is_none() {
            let start = i - 1;
            let mut end = i;
            while pos[end].is_none() {
                end += 1;
            }
            let a = pos[start].unwrap_or(0.0);
            let b = pos[end].unwrap_or(1.0);
            for (k, p) in pos.iter_mut().enumerate().take(end).skip(start + 1) {
                *p = Some(a + (b - a) * (k - start) as f32 / (end - start) as f32);
            }
            i = end;
        }
        i += 1;
    }
    stops
        .iter()
        .zip(pos)
        .map(|(s, p)| (p.unwrap_or(0.0), s.color))
        .collect()
}

fn sample_stops(stops: &[(f32, Color)], t: f32) -> [f32; 4] {
    let pm = crate::canvas::premultiply;
    if t <= stops[0].0 {
        return pm(stops[0].1);
    }
    for w in stops.windows(2) {
        let (a, ca) = w[0];
        let (b, cb) = w[1];
        if t <= b {
            let f = if b > a { (t - a) / (b - a) } else { 1.0 };
            let pa = pm(ca);
            let pb = pm(cb);
            return [
                pa[0] + (pb[0] - pa[0]) * f,
                pa[1] + (pb[1] - pa[1]) * f,
                pa[2] + (pb[2] - pa[2]) * f,
                pa[3] + (pb[3] - pa[3]) * f,
            ];
        }
    }
    pm(stops[stops.len() - 1].1)
}

/// Executes a display list on a canvas.
pub fn render(items: &[Item], canvas: &mut Canvas) {
    let fonts = FontSet::shared();
    for it in items {
        match it {
            Item::Rect { rect, radii, color } => canvas.fill_rrect(*rect, *radii, *color),
            Item::Border {
                rect,
                widths,
                colors,
                styles,
                radii,
            } => draw_border(canvas, *rect, *widths, *colors, *styles, *radii),
            Item::Text {
                glyphs,
                baseline,
                size,
                color,
            } => {
                for &(face, g, x) in glyphs {
                    let pen = x.floor();
                    if let Some(bmp) = fonts.glyph_bitmap(face, g, *size, x - pen) {
                        canvas.draw_glyph(&bmp, pen as i32, *baseline as i32, *color);
                    }
                }
            }
            Item::Image { image, dest, clip } => {
                let mask = clip.and_then(|(r, radii)| {
                    if radii.iter().all(|&v| v <= 0.0) {
                        None
                    } else {
                        Some(Mask::from_polygons(
                            r.inflate(1.0).intersect(&canvas.clip().inflate(1.0)),
                            &[rrect_points(&r, radii)],
                        ))
                    }
                });
                if let Some((r, _)) = clip {
                    canvas.push_clip(*r);
                }
                canvas.draw_image(
                    &image.rgba,
                    image.width as usize,
                    image.height as usize,
                    *dest,
                    mask.as_ref(),
                    1.0,
                );
                if clip.is_some() {
                    canvas.pop_clip();
                }
            }
            Item::Gradient {
                rect,
                radii,
                gradient,
                stops,
            } => {
                if stops.is_empty() {
                    continue;
                }
                let region = rect.intersect(&canvas.clip().inflate(1.0));
                if region.is_empty() {
                    continue;
                }
                let m = Mask::from_polygons(region, &[rrect_points(rect, *radii)]);
                let cx = rect.x + rect.w / 2.0;
                let cy = rect.y + rect.h / 2.0;
                match gradient {
                    Gradient::Linear { angle, repeating } => {
                        let a = angle.to_radians();
                        let (dx, dy) = (a.sin(), -a.cos());
                        let len = gradient_length(rect, *angle).max(0.001);
                        let last = stops.last().map_or(1.0, |s| s.0);
                        let first = stops[0].0;
                        canvas.fill_mask_with(&m, |x, y| {
                            let px = x as f32 + 0.5 - cx;
                            let py = y as f32 + 0.5 - cy;
                            let mut t = (px * dx + py * dy) / len + 0.5;
                            if *repeating && last > first {
                                t = first + (t - first).rem_euclid(last - first);
                            }
                            sample_stops(stops, t)
                        });
                    }
                    Gradient::Radial => {
                        let rx = (rect.w / 2.0 * std::f32::consts::SQRT_2).max(0.001);
                        let ry = (rect.h / 2.0 * std::f32::consts::SQRT_2).max(0.001);
                        canvas.fill_mask_with(&m, |x, y| {
                            let px = (x as f32 + 0.5 - cx) / rx;
                            let py = (y as f32 + 0.5 - cy) / ry;
                            sample_stops(stops, (px * px + py * py).sqrt())
                        });
                    }
                }
            }
            Item::Shadow {
                rect,
                radii,
                shadow,
            } => draw_shadow(canvas, *rect, *radii, shadow),
            Item::PushClip(r) => canvas.push_clip(*r),
            Item::PopClip => canvas.pop_clip(),
            Item::PushLayer(o) => canvas.push_layer(*o),
            Item::PopLayer => canvas.pop_layer(),
        }
    }
}

fn draw_shadow(canvas: &mut Canvas, rect: RectF, radii: Radii, sh: &BoxShadow) {
    if sh.color.a == 0 {
        return;
    }
    let sigma = sh.blur / 2.0;
    let pad = (sigma * 3.0).ceil() + 1.0;
    if !sh.inset {
        let s = RectF::new(
            rect.x + sh.offset_x - sh.spread,
            rect.y + sh.offset_y - sh.spread,
            rect.w + 2.0 * sh.spread,
            rect.h + 2.0 * sh.spread,
        );
        if s.is_empty() {
            return;
        }
        let sr = radii.map(|r| {
            if r > 0.0 {
                (r + sh.spread).max(0.0)
            } else {
                0.0
            }
        });
        let region = s.inflate(pad).intersect(&canvas.clip().inflate(pad));
        if region.is_empty() {
            return;
        }
        let mut m = Mask::from_polygons(region, &[rrect_points(&s, sr)]);
        m.blur(sigma);
        let hole = Mask::from_polygons(
            rect.inflate(1.0).intersect(&region),
            &[rrect_points(&rect, radii)],
        );
        m.subtract(&hole);
        canvas.fill_mask(&m, sh.color);
    } else {
        // Inset: shadow of the area outside an offset, shrunken box.
        let inner = RectF::new(
            rect.x + sh.offset_x + sh.spread,
            rect.y + sh.offset_y + sh.spread,
            (rect.w - 2.0 * sh.spread).max(0.0),
            (rect.h - 2.0 * sh.spread).max(0.0),
        );
        let region = rect
            .inflate(pad + 2.0)
            .intersect(&canvas.clip().inflate(pad + 2.0));
        if region.is_empty() {
            return;
        }
        let mut m =
            Mask::from_polygons(region, &[rrect_points(&rect.inflate(pad + 2.0), [0.0; 4])]);
        let hole = Mask::from_polygons(
            region,
            &[rrect_points(
                &inner,
                radii.map(|r| (r - sh.spread).max(0.0)),
            )],
        );
        m.subtract(&hole);
        m.blur(sigma);
        let clip = Mask::from_polygons(region, &[rrect_points(&rect, radii)]);
        m.multiply(&clip);
        canvas.fill_mask(&m, sh.color);
    }
}

fn shade(c: Color, f: f32) -> Color {
    let s = |v: u8| ((v as f32 * f).clamp(0.0, 255.0)) as u8;
    Color::rgba(s(c.r), s(c.g), s(c.b), c.a)
}

fn draw_border(
    canvas: &mut Canvas,
    r: RectF,
    w: [f32; 4],
    colors: [Color; 4],
    styles: [BorderStyle; 4],
    radii: Radii,
) {
    let mut colors = colors;
    let mut w = w;
    for i in 0..4 {
        if !styles[i].is_visible() {
            w[i] = 0.0;
        }
        // 3D styles: darken the bottom/right (outset, ridge) or top/left (inset, groove).
        let dark = match styles[i] {
            BorderStyle::Inset | BorderStyle::Groove => i == 0 || i == 3,
            BorderStyle::Outset | BorderStyle::Ridge => i == 1 || i == 2,
            _ => false,
        };
        if dark {
            colors[i] = shade(colors[i], 0.6);
        }
    }
    let inner = RectF::new(
        r.x + w[3],
        r.y + w[0],
        (r.w - w[1] - w[3]).max(0.0),
        (r.h - w[0] - w[2]).max(0.0),
    );
    let radii = fit_radii(&r, radii);
    let inner_r = [
        (radii[0] - w[0].max(w[3])).max(0.0),
        (radii[1] - w[0].max(w[1])).max(0.0),
        (radii[2] - w[2].max(w[1])).max(0.0),
        (radii[3] - w[2].max(w[3])).max(0.0),
    ];
    let uniform = colors.iter().all(|c| *c == colors[0]);
    let all_solid = styles.iter().zip(w.iter()).all(|(s, &wi)| {
        wi == 0.0
            || !matches!(
                s,
                BorderStyle::Dashed | BorderStyle::Dotted | BorderStyle::Double
            )
    });
    if all_solid {
        let outer = rrect_points(&r, radii);
        let mut hole = rrect_points(&inner, inner_r);
        hole.reverse();
        if uniform {
            canvas.fill_polygons(&[outer, hole], colors[0]);
            return;
        }
        // Different colors: intersect the ring with one wedge per side.
        let region = r.inflate(1.0).intersect(&canvas.clip().inflate(1.0));
        if region.is_empty() {
            return;
        }
        let ring = Mask::from_polygons(region, &[outer, hole]);
        let wedges = side_wedges(&r, &inner);
        for i in 0..4 {
            if w[i] <= 0.0 || colors[i].a == 0 {
                continue;
            }
            let mut m = Mask::from_polygons(region, &[wedges[i].clone()]);
            m.multiply(&ring);
            canvas.fill_mask(&m, colors[i]);
        }
        return;
    }
    // Per-side drawing for dashed, dotted and double borders (corners square).
    for i in 0..4 {
        if w[i] <= 0.0 {
            continue;
        }
        let c = colors[i];
        let side = match i {
            0 => RectF::new(r.x, r.y, r.w, w[0]),
            1 => RectF::new(r.right() - w[1], r.y, w[1], r.h),
            2 => RectF::new(r.x, r.bottom() - w[2], r.w, w[2]),
            _ => RectF::new(r.x, r.y, w[3], r.h),
        };
        match styles[i] {
            BorderStyle::Dashed | BorderStyle::Dotted => {
                let horizontal = i % 2 == 0;
                let thick = w[i];
                let len = if horizontal { side.w } else { side.h };
                let dash = if styles[i] == BorderStyle::Dotted {
                    thick
                } else {
                    (thick * 3.0).max(3.0)
                };
                let count = ((len / (2.0 * dash)).floor() as i32).max(1);
                let step = len / count as f32;
                for k in 0..count {
                    let off = k as f32 * step + (step - dash) / 2.0;
                    let seg = if horizontal {
                        RectF::new(side.x + off, side.y, dash, thick)
                    } else {
                        RectF::new(side.x, side.y + off, thick, dash)
                    };
                    if styles[i] == BorderStyle::Dotted {
                        canvas.fill_rrect(seg, [thick / 2.0; 4], c);
                    } else {
                        canvas.fill_rect(seg, c);
                    }
                }
            }
            BorderStyle::Double => {
                let t = (w[i] / 3.0).max(1.0);
                let (a, b) = match i {
                    0 => (
                        RectF::new(side.x, side.y, side.w, t),
                        RectF::new(side.x, side.bottom() - t, side.w, t),
                    ),
                    1 => (
                        RectF::new(side.right() - t, side.y, t, side.h),
                        RectF::new(side.x, side.y, t, side.h),
                    ),
                    2 => (
                        RectF::new(side.x, side.bottom() - t, side.w, t),
                        RectF::new(side.x, side.y, side.w, t),
                    ),
                    _ => (
                        RectF::new(side.x, side.y, t, side.h),
                        RectF::new(side.right() - t, side.y, t, side.h),
                    ),
                };
                canvas.fill_rect(a, c);
                canvas.fill_rect(b, c);
            }
            _ => canvas.fill_rect(side, c),
        }
    }
}

/// Trapezoids for each side, split along the corner diagonals.
fn side_wedges(o: &RectF, i: &RectF) -> [Vec<Vec2>; 4] {
    let p = |x: f32, y: f32| Vec2::new(x, y);
    [
        vec![
            p(o.x, o.y),
            p(o.right(), o.y),
            p(i.right(), i.y),
            p(i.x, i.y),
        ],
        vec![
            p(o.right(), o.y),
            p(o.right(), o.bottom()),
            p(i.right(), i.bottom()),
            p(i.right(), i.y),
        ],
        vec![
            p(o.right(), o.bottom()),
            p(o.x, o.bottom()),
            p(i.x, i.bottom()),
            p(i.right(), i.bottom()),
        ],
        vec![
            p(o.x, o.bottom()),
            p(o.x, o.y),
            p(i.x, i.y),
            p(i.x, i.bottom()),
        ],
    ]
}

/// Like [`collect`] but without recording floats (they are painted by the
/// pseudo stacking context that owns them).
fn collect_positioned_only<'f>(
    f: &'f Fragment,
    ox: f32,
    oy: f32,
    clips: &mut Vec<RectF>,
    positioned: &mut Vec<Deferred<'f>>,
    scratch: &mut Vec<(&'f Fragment, f32, f32, Vec<RectF>)>,
    order: &mut usize,
) {
    if !(is_positioned(f) || creates_context(f))
        && matches!(f.kind, FragmentKind::Box)
        && is_float(f)
    {
        // Positioned boxes inside floats are painted by the float.
        return;
    }
    collect(f, ox, oy, clips, positioned, scratch, order);
    scratch.clear();
}
