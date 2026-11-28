//! Applying declarations to a [`ComputedStyle`]: value parsing, shorthand
//! expansion and the CSS-wide keywords.

use crate::computed::*;
use corbel_css::values::{angle_deg, parse_color, parse_length, parse_number, words};
use corbel_css::{Color, ColorValue, ComponentValue, Length, Token};

/// Context needed to compute values.
pub struct Ctx<'a> {
    pub parent: &'a ComputedStyle,
    pub root_font_size: f32,
    pub viewport: (f32, f32),
}

/// Tracks which "currentcolor" defaults still need resolving.
#[derive(Default)]
pub struct ApplyState {
    pub border_color_set: [bool; 4],
    pub outline_color_set: bool,
    border_current: [bool; 4],
    outline_current: bool,
    shadow_current: Vec<usize>,
}

impl ApplyState {
    /// Resolves `currentcolor` once the final `color` is known.
    pub fn finish(&self, s: &mut ComputedStyle) {
        for i in 0..4 {
            if !self.border_color_set[i] || self.border_current[i] {
                s.border_color[i] = s.color;
            }
        }
        if !self.outline_color_set || self.outline_current {
            s.outline_color = s.color;
        }
        for &i in &self.shadow_current {
            if let Some(sh) = s.box_shadow.get_mut(i) {
                sh.color = s.color;
            }
        }
    }
}

/// Properties applied in the first pass because others depend on them.
pub fn is_early(name: &str) -> bool {
    matches!(name, "font-size" | "font" | "color")
}

const SIDES: [&str; 4] = ["top", "right", "bottom", "left"];

fn longhands(name: &str) -> Vec<String> {
    let four = |pat: &str| {
        SIDES
            .iter()
            .map(|s| pat.replace("{}", s))
            .collect::<Vec<_>>()
    };
    match name {
        "margin" => four("margin-{}"),
        "padding" => four("padding-{}"),
        "inset" => four("{}"),
        "border-width" => four("border-{}-width"),
        "border-style" => four("border-{}-style"),
        "border-color" => four("border-{}-color"),
        "border-top" | "border-right" | "border-bottom" | "border-left" => vec![
            format!("{name}-width"),
            format!("{name}-style"),
            format!("{name}-color"),
        ],
        "border" => {
            let mut v = four("border-{}-width");
            v.extend(four("border-{}-style"));
            v.extend(four("border-{}-color"));
            v
        }
        "border-radius" => vec![
            "border-top-left-radius".into(),
            "border-top-right-radius".into(),
            "border-bottom-right-radius".into(),
            "border-bottom-left-radius".into(),
        ],
        "background" => vec![
            "background-color".into(),
            "background-image".into(),
            "background-repeat".into(),
            "background-position".into(),
            "background-size".into(),
        ],
        "font" => vec![
            "font-style".into(),
            "font-weight".into(),
            "font-size".into(),
            "line-height".into(),
            "font-family".into(),
        ],
        "flex" => vec![
            "flex-grow".into(),
            "flex-shrink".into(),
            "flex-basis".into(),
        ],
        "flex-flow" => vec!["flex-direction".into(), "flex-wrap".into()],
        "gap" | "grid-gap" => vec!["row-gap".into(), "column-gap".into()],
        "overflow" => vec!["overflow-x".into(), "overflow-y".into()],
        "list-style" => vec!["list-style-type".into(), "list-style-position".into()],
        "outline" => vec![
            "outline-width".into(),
            "outline-style".into(),
            "outline-color".into(),
        ],
        "text-decoration" => vec![
            "text-decoration-line".into(),
            "text-decoration-color".into(),
        ],
        "place-items" => vec!["align-items".into()],
        "place-content" => vec!["align-content".into(), "justify-content".into()],
        _ => vec![name.to_string()],
    }
}

fn is_inherited(name: &str) -> bool {
    matches!(
        name,
        "color"
            | "visibility"
            | "font-family"
            | "font-size"
            | "font-weight"
            | "font-style"
            | "line-height"
            | "text-align"
            | "text-decoration-line"
            | "text-decoration-color"
            | "text-transform"
            | "text-indent"
            | "white-space"
            | "letter-spacing"
            | "word-spacing"
            | "list-style-type"
            | "list-style-position"
            | "border-collapse"
            | "border-spacing"
    )
}

fn side_index(name: &str) -> Option<usize> {
    SIDES
        .iter()
        .position(|s| name.contains(&format!("-{s}")) || name == *s)
}

fn corner_index(name: &str) -> usize {
    match name {
        "border-top-left-radius" => 0,
        "border-top-right-radius" => 1,
        "border-bottom-right-radius" => 2,
        _ => 3,
    }
}

/// Copies one longhand from `src` to `dst`.
fn copy_prop(dst: &mut ComputedStyle, src: &ComputedStyle, name: &str, st: &mut ApplyState) {
    let side = side_index(name).unwrap_or(0);
    match name {
        "display" => dst.display = src.display,
        "position" => dst.position = src.position,
        "float" => dst.float = src.float,
        "clear" => dst.clear = src.clear,
        "z-index" => dst.z_index = src.z_index,
        "top" | "right" | "bottom" | "left" => dst.inset[side] = src.inset[side],
        "width" => dst.width = src.width,
        "height" => dst.height = src.height,
        "min-width" => dst.min_width = src.min_width,
        "min-height" => dst.min_height = src.min_height,
        "max-width" => dst.max_width = src.max_width,
        "max-height" => dst.max_height = src.max_height,
        "aspect-ratio" => dst.aspect_ratio = src.aspect_ratio,
        "box-sizing" => dst.box_sizing = src.box_sizing,
        n if n.starts_with("margin-") => dst.margin[side] = src.margin[side],
        n if n.starts_with("padding-") => dst.padding[side] = src.padding[side],
        n if n.starts_with("border-") && n.ends_with("-radius") => {
            let c = corner_index(n);
            dst.border_radius[c] = src.border_radius[c];
        }
        n if n.starts_with("border-") && n.ends_with("-width") => {
            dst.border_width[side] = src.border_width[side]
        }
        n if n.starts_with("border-") && n.ends_with("-style") => {
            dst.border_style[side] = src.border_style[side]
        }
        n if n.starts_with("border-") && n.ends_with("-color") => {
            dst.border_color[side] = src.border_color[side];
            st.border_color_set[side] = true;
        }
        "color" => dst.color = src.color,
        "background-color" => dst.background_color = src.background_color,
        "background-image" => dst.background_image = src.background_image.clone(),
        "background-repeat" => dst.background_repeat = src.background_repeat,
        "background-position" => dst.background_position = src.background_position,
        "background-size" => dst.background_size = src.background_size,
        "box-shadow" => dst.box_shadow = src.box_shadow.clone(),
        "opacity" => dst.opacity = src.opacity,
        "visibility" => dst.visibility = src.visibility,
        "outline-width" => dst.outline_width = src.outline_width,
        "outline-style" => dst.outline_style = src.outline_style,
        "outline-color" => {
            dst.outline_color = src.outline_color;
            st.outline_color_set = true;
        }
        "outline-offset" => dst.outline_offset = src.outline_offset,
        "font-family" => dst.font_family = src.font_family.clone(),
        "font-size" => dst.font_size = src.font_size,
        "font-weight" => dst.font_weight = src.font_weight,
        "font-style" => dst.font_style = src.font_style,
        "line-height" => dst.line_height = src.line_height,
        "text-align" => dst.text_align = src.text_align,
        "text-decoration-line" => dst.text_decoration = src.text_decoration,
        "text-decoration-color" => dst.text_decoration_color = src.text_decoration_color,
        "text-transform" => dst.text_transform = src.text_transform,
        "text-indent" => dst.text_indent = src.text_indent,
        "text-overflow" => dst.text_overflow = src.text_overflow,
        "white-space" => dst.white_space = src.white_space,
        "letter-spacing" => dst.letter_spacing = src.letter_spacing,
        "word-spacing" => dst.word_spacing = src.word_spacing,
        "vertical-align" => dst.vertical_align = src.vertical_align,
        "list-style-type" => dst.list_style_type = src.list_style_type,
        "list-style-position" => dst.list_style_position = src.list_style_position,
        "overflow-x" => dst.overflow_x = src.overflow_x,
        "overflow-y" => dst.overflow_y = src.overflow_y,
        "flex-direction" => dst.flex_direction = src.flex_direction,
        "flex-wrap" => dst.flex_wrap = src.flex_wrap,
        "justify-content" => dst.justify_content = src.justify_content,
        "align-items" => dst.align_items = src.align_items,
        "align-self" => dst.align_self = src.align_self,
        "align-content" => dst.align_content = src.align_content,
        "flex-grow" => dst.flex_grow = src.flex_grow,
        "flex-shrink" => dst.flex_shrink = src.flex_shrink,
        "flex-basis" => dst.flex_basis = src.flex_basis,
        "order" => dst.order = src.order,
        "row-gap" => dst.row_gap = src.row_gap,
        "column-gap" => dst.column_gap = src.column_gap,
        "object-fit" => dst.object_fit = src.object_fit,
        "border-collapse" => dst.border_collapse = src.border_collapse,
        "border-spacing" => dst.border_spacing = src.border_spacing,
        "content" => dst.content = src.content.clone(),
        _ => {}
    }
}

fn single_ident(value: &[ComponentValue]) -> Option<String> {
    let w = words(value);
    if w.len() == 1 {
        w[0].ident().map(|s| s.to_ascii_lowercase())
    } else {
        None
    }
}

/// Resolves a parsed length against the context.
pub fn resolve_length(l: Length, font_size: f32, ctx: &Ctx) -> Lp {
    let (vw, vh) = ctx.viewport;
    let px = l.px
        + l.em * font_size
        + l.rem * ctx.root_font_size
        + l.vw * vw / 100.0
        + l.vh * vh / 100.0
        + l.vmin * vw.min(vh) / 100.0
        + l.vmax * vw.max(vh) / 100.0;
    Lp { px, pct: l.pct }
}

fn lp(v: &ComponentValue, s: &ComputedStyle, ctx: &Ctx) -> Option<Lp> {
    parse_length(v).map(|l| resolve_length(l, s.font_size, ctx))
}

fn lp_nonneg(v: &ComponentValue, s: &ComputedStyle, ctx: &Ctx) -> Option<Lp> {
    let l = parse_length(v)?;
    if !l.non_negative() {
        return None;
    }
    Some(resolve_length(l, s.font_size, ctx))
}

fn px_len(v: &ComponentValue, s: &ComputedStyle, ctx: &Ctx) -> Option<f32> {
    let l = lp(v, s, ctx)?;
    if l.has_pct() {
        None
    } else {
        Some(l.px)
    }
}

fn size(v: &ComponentValue, s: &ComputedStyle, ctx: &Ctx, allow_neg: bool) -> Option<Size> {
    if let Some(id) = v.ident() {
        return match id.to_ascii_lowercase().as_str() {
            "auto" | "fit-content" | "max-content" | "min-content" | "content" => Some(Size::Auto),
            _ => None,
        };
    }
    let l = if allow_neg {
        lp(v, s, ctx)?
    } else {
        lp_nonneg(v, s, ctx)?
    };
    Some(Size::Lp(l))
}

fn color(v: &ComponentValue, s: &ComputedStyle) -> Option<(Color, bool)> {
    match parse_color(v)? {
        ColorValue::Rgba(c) => Some((c, false)),
        ColorValue::CurrentColor => Some((s.color, true)),
    }
}

fn border_width(v: &ComponentValue, s: &ComputedStyle, ctx: &Ctx) -> Option<f32> {
    if let Some(id) = v.ident() {
        return match id.to_ascii_lowercase().as_str() {
            "thin" => Some(1.0),
            "medium" => Some(3.0),
            "thick" => Some(5.0),
            _ => None,
        };
    }
    let w = px_len(v, s, ctx)?;
    if w < 0.0 {
        None
    } else {
        Some(w)
    }
}

/// Expands 1 to 4 values into top/right/bottom/left.
fn four<T: Copy>(vals: &[T]) -> Option<[T; 4]> {
    match vals.len() {
        1 => Some([vals[0]; 4]),
        2 => Some([vals[0], vals[1], vals[0], vals[1]]),
        3 => Some([vals[0], vals[1], vals[2], vals[1]]),
        4 => Some([vals[0], vals[1], vals[2], vals[3]]),
        _ => None,
    }
}

fn font_size_value(v: &ComponentValue, ctx: &Ctx) -> Option<f32> {
    let parent = ctx.parent.font_size;
    if let Some(id) = v.ident() {
        return Some(match id.to_ascii_lowercase().as_str() {
            "xx-small" => 9.0,
            "x-small" => 10.0,
            "small" => 13.0,
            "medium" => 16.0,
            "large" => 18.0,
            "x-large" => 24.0,
            "xx-large" => 32.0,
            "xxx-large" => 48.0,
            "smaller" => parent / 1.2,
            "larger" => parent * 1.2,
            _ => return None,
        });
    }
    let l = parse_length(v)?;
    if !l.non_negative() {
        return None;
    }
    // em and % are relative to the parent's font size.
    let r = resolve_length(l, parent, ctx);
    Some(r.px + parent * r.pct / 100.0)
}

fn font_weight_value(v: &ComponentValue, ctx: &Ctx) -> Option<u16> {
    let parent = ctx.parent.font_weight;
    if let Some(id) = v.ident() {
        return Some(match id.to_ascii_lowercase().as_str() {
            "normal" => 400,
            "bold" => 700,
            "bolder" => {
                if parent < 400 {
                    400
                } else if parent < 600 {
                    700
                } else {
                    900
                }
            }
            "lighter" => {
                if parent < 600 {
                    100
                } else if parent < 800 {
                    400
                } else {
                    700
                }
            }
            _ => return None,
        });
    }
    let n = parse_number(v)?;
    if (1.0..=1000.0).contains(&n) {
        Some(n as u16)
    } else {
        None
    }
}

fn line_height_value(v: &ComponentValue, s: &ComputedStyle, ctx: &Ctx) -> Option<LineHeight> {
    if v.ident().is_some_and(|i| i.eq_ignore_ascii_case("normal")) {
        return Some(LineHeight::Normal);
    }
    if let Some(n) = parse_number(v) {
        return if n >= 0.0 {
            Some(LineHeight::Number(n))
        } else {
            None
        };
    }
    let l = lp_nonneg(v, s, ctx)?;
    Some(LineHeight::Px(l.resolve(s.font_size)))
}

fn font_family_value(value: &[ComponentValue]) -> Option<Vec<String>> {
    let mut out = Vec::new();
    for part in value.split(|v| matches!(v, ComponentValue::Token(Token::Comma))) {
        let mut name = String::new();
        for v in part {
            match v {
                ComponentValue::Token(Token::String(s)) => name.push_str(s),
                ComponentValue::Token(Token::Ident(s)) => {
                    if !name.is_empty() {
                        name.push(' ');
                    }
                    name.push_str(s);
                }
                ComponentValue::Token(Token::Whitespace) => {}
                _ => return None,
            }
        }
        if name.is_empty() {
            return None;
        }
        out.push(name);
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

fn parse_stops(args: &[&[ComponentValue]], s: &ComputedStyle, ctx: &Ctx) -> Option<Vec<ColorStop>> {
    let mut stops = Vec::new();
    for part in args {
        let w = words(part);
        if w.is_empty() {
            return None;
        }
        let (c, _) = color(w[0], s)?;
        let pos = match w.get(1) {
            Some(p) => Some(lp(p, s, ctx)?),
            None => None,
        };
        stops.push(ColorStop {
            color: c,
            position: pos,
        });
        if let Some(p2) = w.get(2) {
            stops.push(ColorStop {
                color: c,
                position: Some(lp(p2, s, ctx)?),
            });
        }
    }
    if stops.len() < 2 {
        return None;
    }
    Some(stops)
}

fn background_image(v: &ComponentValue, s: &ComputedStyle, ctx: &Ctx) -> Option<BackgroundImage> {
    match v {
        ComponentValue::Token(Token::Url(u)) => Some(BackgroundImage::Url(u.clone())),
        ComponentValue::Function { name, args } => {
            let parts: Vec<&[ComponentValue]> = args
                .split(|a| matches!(a, ComponentValue::Token(Token::Comma)))
                .collect();
            match name.as_str() {
                "url" => {
                    let w = words(args);
                    match w.first() {
                        Some(ComponentValue::Token(Token::String(u))) => {
                            Some(BackgroundImage::Url(u.clone()))
                        }
                        _ => None,
                    }
                }
                "linear-gradient" | "repeating-linear-gradient" => {
                    let first = words(parts.first()?);
                    let mut angle = 180.0;
                    let mut skip = 0;
                    if let Some(a) = first.first().and_then(|v| angle_deg(v)) {
                        if !matches!(first[0], ComponentValue::Token(Token::Number { .. })) {
                            angle = a;
                            skip = 1;
                        }
                    } else if first.first().and_then(|v| v.ident()) == Some("to") {
                        let dirs: Vec<String> = first[1..]
                            .iter()
                            .filter_map(|v| v.ident().map(|s| s.to_ascii_lowercase()))
                            .collect();
                        let has = |d: &str| dirs.iter().any(|x| x == d);
                        let x = if has("left") {
                            -1.0
                        } else if has("right") {
                            1.0
                        } else {
                            0.0
                        };
                        let y = if has("top") {
                            -1.0
                        } else if has("bottom") {
                            1.0
                        } else {
                            0.0
                        };
                        if x == 0.0 && y == 0.0 {
                            return None;
                        }
                        angle = f32::atan2(x, -y).to_degrees();
                        skip = 1;
                    }
                    let stops = parse_stops(&parts[skip..], s, ctx)?;
                    Some(BackgroundImage::LinearGradient {
                        angle,
                        stops,
                        repeating: name.starts_with("repeating"),
                    })
                }
                "radial-gradient" => {
                    // Shape and position arguments are ignored; a circle
                    // centred in the box is drawn.
                    let start = if parts
                        .first()
                        .and_then(|p| words(p).first().and_then(|v| parse_color(v)))
                        .is_some()
                    {
                        0
                    } else {
                        1
                    };
                    let stops = parse_stops(parts.get(start..)?, s, ctx)?;
                    Some(BackgroundImage::RadialGradient { stops })
                }
                _ => None,
            }
        }
        _ => None,
    }
}

fn position_component(v: &ComponentValue, s: &ComputedStyle, ctx: &Ctx) -> Option<(Lp, char)> {
    if let Some(id) = v.ident() {
        return match id.to_ascii_lowercase().as_str() {
            "left" => Some((Lp::pct(0.0), 'x')),
            "right" => Some((Lp::pct(100.0), 'x')),
            "top" => Some((Lp::pct(0.0), 'y')),
            "bottom" => Some((Lp::pct(100.0), 'y')),
            "center" => Some((Lp::pct(50.0), 'c')),
            _ => None,
        };
    }
    lp(v, s, ctx).map(|l| (l, 'n'))
}

fn background_position(w: &[&ComponentValue], s: &ComputedStyle, ctx: &Ctx) -> Option<(Lp, Lp)> {
    let comps: Vec<(Lp, char)> = w
        .iter()
        .map(|v| position_component(v, s, ctx))
        .collect::<Option<_>>()?;
    match comps.as_slice() {
        [(a, k)] => match k {
            'y' => Some((Lp::pct(50.0), *a)),
            _ => Some((*a, Lp::pct(50.0))),
        },
        [(a, ka), (b, kb)] => {
            if *ka == 'y' || *kb == 'x' {
                Some((*b, *a))
            } else {
                Some((*a, *b))
            }
        }
        _ => None,
    }
}

fn box_shadow(
    value: &[ComponentValue],
    s: &ComputedStyle,
    ctx: &Ctx,
    st: &mut ApplyState,
) -> Option<Vec<BoxShadow>> {
    if single_ident(value).as_deref() == Some("none") {
        return Some(Vec::new());
    }
    let mut out = Vec::new();
    let mut current_idx = Vec::new();
    for part in value.split(|v| matches!(v, ComponentValue::Token(Token::Comma))) {
        let mut lens = Vec::new();
        let mut col = None;
        let mut inset = false;
        for v in words(part) {
            if v.ident().is_some_and(|i| i.eq_ignore_ascii_case("inset")) {
                inset = true;
            } else if let Some(l) = px_len(v, s, ctx) {
                lens.push(l);
            } else if let Some(c) = color(v, s) {
                col = Some(c);
            } else {
                return None;
            }
        }
        if lens.len() < 2 || lens.len() > 4 {
            return None;
        }
        let (c, is_current) = col.unwrap_or((s.color, true));
        if is_current {
            current_idx.push(out.len());
        }
        out.push(BoxShadow {
            offset_x: lens[0],
            offset_y: lens[1],
            blur: lens.get(2).copied().unwrap_or(0.0).max(0.0),
            spread: lens.get(3).copied().unwrap_or(0.0),
            color: c,
            inset,
        });
    }
    st.shadow_current = current_idx;
    Some(out)
}

fn content_value(value: &[ComponentValue]) -> Option<Option<Vec<ContentItem>>> {
    if let Some(id) = single_ident(value) {
        return match id.as_str() {
            "normal" | "none" => Some(None),
            "open-quote" => Some(Some(vec![ContentItem::OpenQuote])),
            "close-quote" => Some(Some(vec![ContentItem::CloseQuote])),
            _ => None,
        };
    }
    let mut items = Vec::new();
    for v in words(value) {
        match v {
            ComponentValue::Token(Token::String(s)) => items.push(ContentItem::Text(s.clone())),
            ComponentValue::Function { name, args } if name == "attr" => {
                let w = words(args);
                let a = w.first()?.ident()?;
                items.push(ContentItem::Attr(a.to_ascii_lowercase()));
            }
            ComponentValue::Token(Token::Ident(i)) if i.eq_ignore_ascii_case("open-quote") => {
                items.push(ContentItem::OpenQuote)
            }
            ComponentValue::Token(Token::Ident(i)) if i.eq_ignore_ascii_case("close-quote") => {
                items.push(ContentItem::CloseQuote)
            }
            _ => return None,
        }
    }
    Some(Some(items))
}

/// Applies one declaration. Invalid values leave the style unchanged.
pub fn apply(
    s: &mut ComputedStyle,
    name: &str,
    value: &[ComponentValue],
    ctx: &Ctx,
    st: &mut ApplyState,
) {
    if name.starts_with("--") {
        return;
    }
    if let Some(kw) = single_ident(value) {
        if matches!(
            kw.as_str(),
            "inherit" | "initial" | "unset" | "revert" | "revert-layer"
        ) {
            let initial = ComputedStyle::initial();
            for lh in longhands(name) {
                let from_parent = kw == "inherit" || (kw != "initial" && is_inherited(&lh));
                let src = if from_parent { ctx.parent } else { &initial };
                copy_prop(s, src, &lh, st);
                if !from_parent && lh.ends_with("-color") && lh.starts_with("border") {
                    // Initial border color is currentcolor.
                    if let Some(i) = side_index(&lh) {
                        st.border_color_set[i] = false;
                    }
                }
            }
            return;
        }
    }
    let _ = apply_value(s, name, value, ctx, st);
}

fn kw<T>(value: &[ComponentValue], f: fn(&str) -> Option<T>) -> Option<T> {
    single_ident(value).and_then(|k| f(&k))
}

fn apply_value(
    s: &mut ComputedStyle,
    name: &str,
    value: &[ComponentValue],
    ctx: &Ctx,
    st: &mut ApplyState,
) -> Option<()> {
    let w = words(value);
    let first = *w.first()?;
    match name {
        "display" => {
            let k = single_ident(value)?;
            s.display = match k.as_str() {
                "inline flex" => Display::InlineFlex,
                "grid" => Display::Block,
                "inline-grid" => Display::InlineBlock,
                _ => Display::from_css(&k)?,
            };
            // Two-keyword syntax ("inline flex") is handled loosely.
        }
        "position" => s.position = kw(value, Position::from_css)?,
        "float" => s.float = kw(value, Float::from_css)?,
        "clear" => s.clear = kw(value, Clear::from_css)?,
        "z-index" => {
            s.z_index = if first
                .ident()
                .is_some_and(|i| i.eq_ignore_ascii_case("auto"))
            {
                None
            } else {
                Some(parse_number(first)? as i32)
            }
        }
        "top" | "right" | "bottom" | "left" => {
            s.inset[side_index(name)?] = size(first, s, ctx, true)?;
        }
        "inset" => {
            let v: Vec<Size> = w
                .iter()
                .map(|v| size(v, s, ctx, true))
                .collect::<Option<_>>()?;
            s.inset = four(&v)?;
        }
        "width" => s.width = size(first, s, ctx, false)?,
        "height" => s.height = size(first, s, ctx, false)?,
        "min-width" => s.min_width = size(first, s, ctx, false)?,
        "min-height" => s.min_height = size(first, s, ctx, false)?,
        "max-width" | "max-height" => {
            let v = if first
                .ident()
                .is_some_and(|i| i.eq_ignore_ascii_case("none"))
            {
                None
            } else {
                match size(first, s, ctx, false)? {
                    Size::Auto => None,
                    Size::Lp(l) => Some(l),
                }
            };
            if name == "max-width" {
                s.max_width = v;
            } else {
                s.max_height = v;
            }
        }
        "aspect-ratio" => {
            if first
                .ident()
                .is_some_and(|i| i.eq_ignore_ascii_case("auto"))
            {
                s.aspect_ratio = None;
            } else {
                let a = parse_number(first)?;
                let b = match (w.get(1), w.get(2)) {
                    (Some(ComponentValue::Token(Token::Delim('/'))), Some(d)) => parse_number(d)?,
                    _ => 1.0,
                };
                if a > 0.0 && b > 0.0 {
                    s.aspect_ratio = Some(a / b);
                }
            }
        }
        "box-sizing" => s.box_sizing = kw(value, BoxSizing::from_css)?,
        "margin" => {
            let v: Vec<Size> = w
                .iter()
                .map(|v| size(v, s, ctx, true))
                .collect::<Option<_>>()?;
            s.margin = four(&v)?;
        }
        "margin-top" | "margin-right" | "margin-bottom" | "margin-left" => {
            s.margin[side_index(name)?] = size(first, s, ctx, true)?;
        }
        "margin-inline" | "margin-block" | "padding-inline" | "padding-block" => {
            let horiz = name.ends_with("inline");
            let (a, b) = if horiz { (3, 1) } else { (0, 2) };
            if name.starts_with("margin") {
                let v1 = size(first, s, ctx, true)?;
                let v2 = match w.get(1) {
                    Some(v) => size(v, s, ctx, true)?,
                    None => v1,
                };
                s.margin[a] = v1;
                s.margin[b] = v2;
            } else {
                let v1 = lp_nonneg(first, s, ctx)?;
                let v2 = match w.get(1) {
                    Some(v) => lp_nonneg(v, s, ctx)?,
                    None => v1,
                };
                s.padding[a] = v1;
                s.padding[b] = v2;
            }
        }
        "padding" => {
            let v: Vec<Lp> = w
                .iter()
                .map(|v| lp_nonneg(v, s, ctx))
                .collect::<Option<_>>()?;
            s.padding = four(&v)?;
        }
        "padding-top" | "padding-right" | "padding-bottom" | "padding-left" => {
            s.padding[side_index(name)?] = lp_nonneg(first, s, ctx)?;
        }
        "border-width" => {
            let v: Vec<f32> = w
                .iter()
                .map(|v| border_width(v, s, ctx))
                .collect::<Option<_>>()?;
            s.border_width = four(&v)?;
        }
        "border-style" => {
            let v: Vec<BorderStyle> = w
                .iter()
                .map(|v| v.ident().and_then(BorderStyle::from_css))
                .collect::<Option<_>>()?;
            s.border_style = four(&v)?;
        }
        "border-color" => {
            let v: Vec<(Color, bool)> = w.iter().map(|v| color(v, s)).collect::<Option<_>>()?;
            let v = four(&v)?;
            for (i, (c, cur)) in v.into_iter().enumerate() {
                s.border_color[i] = c;
                st.border_color_set[i] = true;
                st.border_current[i] = cur;
            }
        }
        "border-top-width" | "border-right-width" | "border-bottom-width" | "border-left-width" => {
            s.border_width[side_index(name)?] = border_width(first, s, ctx)?;
        }
        "border-top-style" | "border-right-style" | "border-bottom-style" | "border-left-style" => {
            s.border_style[side_index(name)?] = first.ident().and_then(BorderStyle::from_css)?;
        }
        "border-top-color" | "border-right-color" | "border-bottom-color" | "border-left-color" => {
            let i = side_index(name)?;
            let (c, cur) = color(first, s)?;
            s.border_color[i] = c;
            st.border_color_set[i] = true;
            st.border_current[i] = cur;
        }
        "border" | "border-top" | "border-right" | "border-bottom" | "border-left" => {
            let mut width = None;
            let mut style = None;
            let mut col = None;
            for v in &w {
                if let Some(b) = v.ident().and_then(BorderStyle::from_css) {
                    style = Some(b);
                } else if let Some(bw) = border_width(v, s, ctx) {
                    width = Some(bw);
                } else if let Some(c) = color(v, s) {
                    col = Some(c);
                } else {
                    return None;
                }
            }
            let sides: Vec<usize> = if name == "border" {
                vec![0, 1, 2, 3]
            } else {
                vec![side_index(name)?]
            };
            for i in sides {
                s.border_width[i] = width.unwrap_or(3.0);
                s.border_style[i] = style.unwrap_or(BorderStyle::None);
                match col {
                    Some((c, cur)) => {
                        s.border_color[i] = c;
                        st.border_color_set[i] = true;
                        st.border_current[i] = cur;
                    }
                    None => st.border_color_set[i] = false,
                }
            }
        }
        "border-radius" => {
            // Elliptical radii ("a / b") use only the horizontal values.
            let horiz: Vec<&ComponentValue> = w
                .iter()
                .take_while(|v| !matches!(v, ComponentValue::Token(Token::Delim('/'))))
                .copied()
                .collect();
            let v: Vec<Lp> = horiz
                .iter()
                .map(|v| lp_nonneg(v, s, ctx))
                .collect::<Option<_>>()?;
            s.border_radius = four(&v)?;
        }
        "border-top-left-radius"
        | "border-top-right-radius"
        | "border-bottom-right-radius"
        | "border-bottom-left-radius" => {
            s.border_radius[corner_index(name)] = lp_nonneg(first, s, ctx)?;
        }
        "color" => {
            s.color = match parse_color(first)? {
                ColorValue::Rgba(c) => c,
                ColorValue::CurrentColor => ctx.parent.color,
            };
        }
        "background-color" => s.background_color = color(first, s)?.0,
        "background-image" => {
            s.background_image = if first
                .ident()
                .is_some_and(|i| i.eq_ignore_ascii_case("none"))
            {
                None
            } else {
                Some(background_image(first, s, ctx)?)
            };
        }
        "background-repeat" => s.background_repeat = kw(value, BackgroundRepeat::from_css)?,
        "background-position" => s.background_position = background_position(&w, s, ctx)?,
        "background-size" => s.background_size = background_size(&w, s, ctx)?,
        "background" => {
            // Only the last layer is used.
            let layer = value
                .rsplit(|v| matches!(v, ComponentValue::Token(Token::Comma)))
                .next()?;
            let lw = words(layer);
            let mut bg_color = Color::TRANSPARENT;
            let mut image = None;
            let mut repeat = BackgroundRepeat::Repeat;
            let mut pos: Vec<&ComponentValue> = Vec::new();
            let mut sz: Vec<&ComponentValue> = Vec::new();
            let mut after_slash = false;
            for v in lw {
                if matches!(v, ComponentValue::Token(Token::Delim('/'))) {
                    after_slash = true;
                    continue;
                }
                if after_slash {
                    let is_size = v.ident().is_some_and(|i| {
                        matches!(
                            i.to_ascii_lowercase().as_str(),
                            "cover" | "contain" | "auto"
                        )
                    }) || parse_length(v).is_some();
                    let kw = v.ident().map(|i| i.to_ascii_lowercase());
                    let cover_like = matches!(kw.as_deref(), Some("cover") | Some("contain"));
                    if is_size && sz.len() < 2 && !(sz.len() == 1 && cover_like) {
                        sz.push(v);
                        if cover_like {
                            after_slash = false;
                        }
                        continue;
                    }
                    after_slash = false;
                }
                if let Some(id) = v.ident() {
                    let id = id.to_ascii_lowercase();
                    if id == "none" {
                        continue;
                    }
                    if let Some(r) = BackgroundRepeat::from_css(&id) {
                        repeat = r;
                        continue;
                    }
                    if matches!(id.as_str(), "left" | "right" | "top" | "bottom" | "center") {
                        pos.push(v);
                        continue;
                    }
                    if matches!(
                        id.as_str(),
                        "scroll" | "fixed" | "local" | "border-box" | "padding-box" | "content-box"
                    ) {
                        continue;
                    }
                }
                if let Some(img) = background_image(v, s, ctx) {
                    image = Some(img);
                } else if let Some((c, _)) = color(v, s) {
                    bg_color = c;
                } else if parse_length(v).is_some() {
                    pos.push(v);
                } else {
                    return None;
                }
            }
            let position = if pos.is_empty() {
                (Lp::ZERO, Lp::ZERO)
            } else {
                background_position(&pos, s, ctx)?
            };
            let size = if sz.is_empty() {
                BackgroundSize::Auto
            } else {
                background_size(&sz, s, ctx)?
            };
            s.background_color = bg_color;
            s.background_image = image;
            s.background_repeat = repeat;
            s.background_position = position;
            s.background_size = size;
        }
        "box-shadow" => s.box_shadow = box_shadow(value, s, ctx, st)?,
        "opacity" => {
            let o = match first {
                ComponentValue::Token(Token::Percentage(p)) => p / 100.0,
                v => parse_number(v)?,
            };
            s.opacity = o.clamp(0.0, 1.0);
        }
        "visibility" => s.visibility = kw(value, Visibility::from_css)?,
        "outline" => {
            let mut width = 3.0;
            let mut style = BorderStyle::None;
            let mut col = None;
            for v in &w {
                if v.ident().is_some_and(|i| i.eq_ignore_ascii_case("auto")) {
                    style = BorderStyle::Solid;
                } else if let Some(b) = v.ident().and_then(BorderStyle::from_css) {
                    style = b;
                } else if let Some(bw) = border_width(v, s, ctx) {
                    width = bw;
                } else if let Some(c) = color(v, s) {
                    col = Some(c);
                } else {
                    return None;
                }
            }
            s.outline_width = width;
            s.outline_style = style;
            match col {
                Some((c, cur)) => {
                    s.outline_color = c;
                    st.outline_color_set = true;
                    st.outline_current = cur;
                }
                None => st.outline_color_set = false,
            }
        }
        "outline-width" => s.outline_width = border_width(first, s, ctx)?,
        "outline-style" => {
            s.outline_style = if first
                .ident()
                .is_some_and(|i| i.eq_ignore_ascii_case("auto"))
            {
                BorderStyle::Solid
            } else {
                first.ident().and_then(BorderStyle::from_css)?
            }
        }
        "outline-color" => {
            let (c, cur) = color(first, s)?;
            s.outline_color = c;
            st.outline_color_set = true;
            st.outline_current = cur;
        }
        "outline-offset" => s.outline_offset = px_len(first, s, ctx)?,
        "font-family" => s.font_family = font_family_value(value)?,
        "font-size" => s.font_size = font_size_value(first, ctx)?,
        "font-weight" => s.font_weight = font_weight_value(first, ctx)?,
        "font-style" => s.font_style = first.ident().and_then(FontStyle::from_css)?,
        "font-variant" | "font-stretch" | "font-feature-settings" | "font-kerning" => {}
        "font" => {
            // [style || weight || variant]? size [/ line-height]? family
            let mut style = FontStyle::Normal;
            let mut weight = 400;
            let mut i = 0;
            while i < w.len() {
                let v = w[i];
                if let Some(id) = v.ident() {
                    let id = id.to_ascii_lowercase();
                    if let Some(fs) = FontStyle::from_css(&id) {
                        style = fs;
                        i += 1;
                        continue;
                    }
                    if matches!(id.as_str(), "small-caps" | "condensed" | "expanded") {
                        i += 1;
                        continue;
                    }
                    if matches!(id.as_str(), "bold" | "bolder" | "lighter") {
                        weight = font_weight_value(v, ctx)?;
                        i += 1;
                        continue;
                    }
                }
                if let ComponentValue::Token(Token::Number { value: n, .. }) = v {
                    if (1.0..=1000.0).contains(n) {
                        weight = *n as u16;
                        i += 1;
                        continue;
                    }
                }
                break;
            }
            let size_v = w.get(i)?;
            let fs = font_size_value(size_v, ctx)?;
            i += 1;
            let mut lh = LineHeight::Normal;
            if matches!(w.get(i), Some(ComponentValue::Token(Token::Delim('/')))) {
                let tmp = ComputedStyle {
                    font_size: fs,
                    ..ComputedStyle::initial()
                };
                lh = line_height_value(w.get(i + 1)?, &tmp, ctx)?;
                i += 2;
            }
            // Family is everything after; find its start in the raw value.
            let target = *w.get(i)?;
            let start = value.iter().position(|v| std::ptr::eq(v, target))?;
            let family = font_family_value(&value[start..])?;
            s.font_style = style;
            s.font_weight = weight;
            s.font_size = fs;
            s.line_height = lh;
            s.font_family = family;
        }
        "line-height" => s.line_height = line_height_value(first, s, ctx)?,
        "text-align" => {
            let k = single_ident(value)?;
            s.text_align = match k.as_str() {
                "-webkit-center" => TextAlign::Center,
                _ => TextAlign::from_css(&k)?,
            }
        }
        "text-decoration" | "text-decoration-line" => {
            let mut d = TextDecoration::default();
            let mut col = None;
            for v in &w {
                match v.ident().map(|i| i.to_ascii_lowercase()).as_deref() {
                    Some("none") => {}
                    Some("underline") => d.underline = true,
                    Some("overline") => d.overline = true,
                    Some("line-through") => d.line_through = true,
                    Some("solid" | "double" | "dotted" | "dashed" | "wavy") => {}
                    _ => {
                        if name == "text-decoration" {
                            if let Some((c, cur)) = color(v, s) {
                                col = if cur { None } else { Some(c) };
                                continue;
                            }
                            if px_len(v, s, ctx).is_some() {
                                continue;
                            }
                        }
                        return None;
                    }
                }
            }
            s.text_decoration = d;
            if name == "text-decoration" {
                s.text_decoration_color = col;
            }
        }
        "text-decoration-color" => {
            let (c, cur) = color(first, s)?;
            s.text_decoration_color = if cur { None } else { Some(c) };
        }
        "text-transform" => s.text_transform = kw(value, TextTransform::from_css)?,
        "text-indent" => s.text_indent = lp(first, s, ctx)?,
        "text-overflow" => s.text_overflow = kw(value, TextOverflow::from_css)?,
        "white-space" => s.white_space = kw(value, WhiteSpace::from_css)?,
        "letter-spacing" | "word-spacing" => {
            let v = if first
                .ident()
                .is_some_and(|i| i.eq_ignore_ascii_case("normal"))
            {
                0.0
            } else {
                px_len(first, s, ctx)?
            };
            if name == "letter-spacing" {
                s.letter_spacing = v;
            } else {
                s.word_spacing = v;
            }
        }
        "vertical-align" => {
            s.vertical_align = match first.ident().map(|i| i.to_ascii_lowercase()).as_deref() {
                Some("baseline") => VerticalAlign::Baseline,
                Some("sub") => VerticalAlign::Sub,
                Some("super") => VerticalAlign::Super,
                Some("text-top") => VerticalAlign::TextTop,
                Some("text-bottom") => VerticalAlign::TextBottom,
                Some("middle") => VerticalAlign::Middle,
                Some("top") => VerticalAlign::Top,
                Some("bottom") => VerticalAlign::Bottom,
                Some(_) => return None,
                None => {
                    let l = lp(first, s, ctx)?;
                    VerticalAlign::Length(l.resolve(s.line_height_px()))
                }
            }
        }
        "list-style-type" => s.list_style_type = kw(value, ListStyleType::from_css)?,
        "list-style-position" => s.list_style_position = kw(value, ListStylePosition::from_css)?,
        "list-style" => {
            let mut ty = ListStyleType::Disc;
            let mut pos = ListStylePosition::Outside;
            for v in &w {
                let id = v.ident()?;
                if let Some(p) = ListStylePosition::from_css(id) {
                    pos = p;
                } else if let Some(t) = ListStyleType::from_css(id) {
                    ty = t;
                } else {
                    return None;
                }
            }
            s.list_style_type = ty;
            s.list_style_position = pos;
        }
        "overflow" => {
            let a = first.ident().and_then(Overflow::from_css)?;
            let b = match w.get(1) {
                Some(v) => v.ident().and_then(Overflow::from_css)?,
                None => a,
            };
            s.overflow_x = a;
            s.overflow_y = b;
        }
        "overflow-x" => s.overflow_x = kw(value, Overflow::from_css)?,
        "overflow-y" => s.overflow_y = kw(value, Overflow::from_css)?,
        "flex-direction" => s.flex_direction = kw(value, FlexDirection::from_css)?,
        "flex-wrap" => s.flex_wrap = kw(value, FlexWrap::from_css)?,
        "flex-flow" => {
            for v in &w {
                let id = v.ident()?;
                if let Some(d) = FlexDirection::from_css(id) {
                    s.flex_direction = d;
                } else if let Some(f) = FlexWrap::from_css(id) {
                    s.flex_wrap = f;
                } else {
                    return None;
                }
            }
        }
        "justify-content" => s.justify_content = kw(value, JustifyContent::from_css)?,
        "align-items" => s.align_items = kw(value, AlignItems::from_css)?,
        "align-self" => s.align_self = kw(value, AlignSelf::from_css)?,
        "align-content" => s.align_content = kw(value, AlignContent::from_css)?,
        "place-items" => s.align_items = first.ident().and_then(AlignItems::from_css)?,
        "place-content" => {
            s.align_content = first.ident().and_then(AlignContent::from_css)?;
            let j = w.get(1).copied().unwrap_or(first);
            s.justify_content = j.ident().and_then(JustifyContent::from_css)?;
        }
        "flex-grow" => s.flex_grow = parse_number(first)?.max(0.0),
        "flex-shrink" => s.flex_shrink = parse_number(first)?.max(0.0),
        "flex-basis" => s.flex_basis = size(first, s, ctx, false)?,
        "flex" => {
            if let Some(k) = single_ident(value) {
                let (g, sh, b) = match k.as_str() {
                    "none" => (0.0, 0.0, Size::Auto),
                    "auto" => (1.0, 1.0, Size::Auto),
                    "initial" => (0.0, 1.0, Size::Auto),
                    _ => (1.0, 1.0, size(first, s, ctx, false)?),
                };
                s.flex_grow = g;
                s.flex_shrink = sh;
                s.flex_basis = b;
            } else {
                let mut nums = Vec::new();
                let mut basis = None;
                for v in &w {
                    if let Some(n) = parse_number(v) {
                        if nums.len() < 2 && basis.is_none() || nums.len() == 1 {
                            nums.push(n);
                            continue;
                        }
                    }
                    basis = Some(size(v, s, ctx, false)?);
                }
                if nums.is_empty() || nums.len() > 2 {
                    return None;
                }
                s.flex_grow = nums[0].max(0.0);
                s.flex_shrink = nums.get(1).copied().unwrap_or(1.0).max(0.0);
                s.flex_basis = basis.unwrap_or(Size::Lp(Lp::ZERO));
            }
        }
        "order" => s.order = parse_number(first)? as i32,
        "row-gap" | "column-gap" | "grid-row-gap" | "grid-column-gap" => {
            let v = if first
                .ident()
                .is_some_and(|i| i.eq_ignore_ascii_case("normal"))
            {
                Lp::ZERO
            } else {
                lp_nonneg(first, s, ctx)?
            };
            if name.contains("row") {
                s.row_gap = v;
            } else {
                s.column_gap = v;
            }
        }
        "gap" | "grid-gap" => {
            let r = lp_nonneg(first, s, ctx)?;
            let c = match w.get(1) {
                Some(v) => lp_nonneg(v, s, ctx)?,
                None => r,
            };
            s.row_gap = r;
            s.column_gap = c;
        }
        "object-fit" => s.object_fit = kw(value, ObjectFit::from_css)?,
        "border-collapse" => s.border_collapse = kw(value, BorderCollapse::from_css)?,
        "border-spacing" => s.border_spacing = px_len(first, s, ctx)?.max(0.0),
        "content" => s.content = content_value(value)?,
        _ => {}
    }
    Some(())
}

fn background_size(w: &[&ComponentValue], s: &ComputedStyle, ctx: &Ctx) -> Option<BackgroundSize> {
    if w.len() == 1 {
        if let Some(id) = w[0].ident() {
            match id.to_ascii_lowercase().as_str() {
                "cover" => return Some(BackgroundSize::Cover),
                "contain" => return Some(BackgroundSize::Contain),
                "auto" => return Some(BackgroundSize::Auto),
                _ => return None,
            }
        }
    }
    let a = size(w.first()?, s, ctx, false)?;
    let b = match w.get(1) {
        Some(v) => size(v, s, ctx, false)?,
        None => Size::Auto,
    };
    Some(BackgroundSize::Explicit(a, b))
}
