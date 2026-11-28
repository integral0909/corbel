//! Parsing of basic value types: colors, lengths (including `calc()`),
//! numbers and angles.

use crate::parser::ComponentValue;
use crate::tokenizer::Token;

/// An sRGB color with 8-bit channels (not premultiplied).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    pub const TRANSPARENT: Color = Color::rgba(0, 0, 0, 0);
    pub const BLACK: Color = Color::rgb(0, 0, 0);
    pub const WHITE: Color = Color::rgb(255, 255, 255);

    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Color { r, g, b, a: 255 }
    }

    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Color { r, g, b, a }
    }

    pub fn is_transparent(self) -> bool {
        self.a == 0
    }

    /// Returns the color with its alpha multiplied by `f`.
    pub fn with_alpha_factor(self, f: f32) -> Color {
        Color {
            a: (self.a as f32 * f.clamp(0.0, 1.0)).round() as u8,
            ..self
        }
    }

    pub fn to_css(self) -> String {
        if self.a == 255 {
            format!("rgb({}, {}, {})", self.r, self.g, self.b)
        } else {
            format!(
                "rgba({}, {}, {}, {})",
                self.r,
                self.g,
                self.b,
                crate::tokenizer::fmt_num((self.a as f32 / 255.0 * 100.0).round() / 100.0)
            )
        }
    }
}

/// A parsed color value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColorValue {
    Rgba(Color),
    CurrentColor,
}

const NAMED: &[(&str, u32)] = &[
    ("aliceblue", 0xf0f8ff),
    ("antiquewhite", 0xfaebd7),
    ("aqua", 0x00ffff),
    ("aquamarine", 0x7fffd4),
    ("azure", 0xf0ffff),
    ("beige", 0xf5f5dc),
    ("bisque", 0xffe4c4),
    ("black", 0x000000),
    ("blanchedalmond", 0xffebcd),
    ("blue", 0x0000ff),
    ("blueviolet", 0x8a2be2),
    ("brown", 0xa52a2a),
    ("burlywood", 0xdeb887),
    ("cadetblue", 0x5f9ea0),
    ("chartreuse", 0x7fff00),
    ("chocolate", 0xd2691e),
    ("coral", 0xff7f50),
    ("cornflowerblue", 0x6495ed),
    ("cornsilk", 0xfff8dc),
    ("crimson", 0xdc143c),
    ("cyan", 0x00ffff),
    ("darkblue", 0x00008b),
    ("darkcyan", 0x008b8b),
    ("darkgoldenrod", 0xb8860b),
    ("darkgray", 0xa9a9a9),
    ("darkgreen", 0x006400),
    ("darkgrey", 0xa9a9a9),
    ("darkkhaki", 0xbdb76b),
    ("darkmagenta", 0x8b008b),
    ("darkolivegreen", 0x556b2f),
    ("darkorange", 0xff8c00),
    ("darkorchid", 0x9932cc),
    ("darkred", 0x8b0000),
    ("darksalmon", 0xe9967a),
    ("darkseagreen", 0x8fbc8f),
    ("darkslateblue", 0x483d8b),
    ("darkslategray", 0x2f4f4f),
    ("darkslategrey", 0x2f4f4f),
    ("darkturquoise", 0x00ced1),
    ("darkviolet", 0x9400d3),
    ("deeppink", 0xff1493),
    ("deepskyblue", 0x00bfff),
    ("dimgray", 0x696969),
    ("dimgrey", 0x696969),
    ("dodgerblue", 0x1e90ff),
    ("firebrick", 0xb22222),
    ("floralwhite", 0xfffaf0),
    ("forestgreen", 0x228b22),
    ("fuchsia", 0xff00ff),
    ("gainsboro", 0xdcdcdc),
    ("ghostwhite", 0xf8f8ff),
    ("gold", 0xffd700),
    ("goldenrod", 0xdaa520),
    ("gray", 0x808080),
    ("green", 0x008000),
    ("greenyellow", 0xadff2f),
    ("grey", 0x808080),
    ("honeydew", 0xf0fff0),
    ("hotpink", 0xff69b4),
    ("indianred", 0xcd5c5c),
    ("indigo", 0x4b0082),
    ("ivory", 0xfffff0),
    ("khaki", 0xf0e68c),
    ("lavender", 0xe6e6fa),
    ("lavenderblush", 0xfff0f5),
    ("lawngreen", 0x7cfc00),
    ("lemonchiffon", 0xfffacd),
    ("lightblue", 0xadd8e6),
    ("lightcoral", 0xf08080),
    ("lightcyan", 0xe0ffff),
    ("lightgoldenrodyellow", 0xfafad2),
    ("lightgray", 0xd3d3d3),
    ("lightgreen", 0x90ee90),
    ("lightgrey", 0xd3d3d3),
    ("lightpink", 0xffb6c1),
    ("lightsalmon", 0xffa07a),
    ("lightseagreen", 0x20b2aa),
    ("lightskyblue", 0x87cefa),
    ("lightslategray", 0x778899),
    ("lightslategrey", 0x778899),
    ("lightsteelblue", 0xb0c4de),
    ("lightyellow", 0xffffe0),
    ("lime", 0x00ff00),
    ("limegreen", 0x32cd32),
    ("linen", 0xfaf0e6),
    ("magenta", 0xff00ff),
    ("maroon", 0x800000),
    ("mediumaquamarine", 0x66cdaa),
    ("mediumblue", 0x0000cd),
    ("mediumorchid", 0xba55d3),
    ("mediumpurple", 0x9370db),
    ("mediumseagreen", 0x3cb371),
    ("mediumslateblue", 0x7b68ee),
    ("mediumspringgreen", 0x00fa9a),
    ("mediumturquoise", 0x48d1cc),
    ("mediumvioletred", 0xc71585),
    ("midnightblue", 0x191970),
    ("mintcream", 0xf5fffa),
    ("mistyrose", 0xffe4e1),
    ("moccasin", 0xffe4b5),
    ("navajowhite", 0xffdead),
    ("navy", 0x000080),
    ("oldlace", 0xfdf5e6),
    ("olive", 0x808000),
    ("olivedrab", 0x6b8e23),
    ("orange", 0xffa500),
    ("orangered", 0xff4500),
    ("orchid", 0xda70d6),
    ("palegoldenrod", 0xeee8aa),
    ("palegreen", 0x98fb98),
    ("paleturquoise", 0xafeeee),
    ("palevioletred", 0xdb7093),
    ("papayawhip", 0xffefd5),
    ("peachpuff", 0xffdab9),
    ("peru", 0xcd853f),
    ("pink", 0xffc0cb),
    ("plum", 0xdda0dd),
    ("powderblue", 0xb0e0e6),
    ("purple", 0x800080),
    ("rebeccapurple", 0x663399),
    ("red", 0xff0000),
    ("rosybrown", 0xbc8f8f),
    ("royalblue", 0x4169e1),
    ("saddlebrown", 0x8b4513),
    ("salmon", 0xfa8072),
    ("sandybrown", 0xf4a460),
    ("seagreen", 0x2e8b57),
    ("seashell", 0xfff5ee),
    ("sienna", 0xa0522d),
    ("silver", 0xc0c0c0),
    ("skyblue", 0x87ceeb),
    ("slateblue", 0x6a5acd),
    ("slategray", 0x708090),
    ("slategrey", 0x708090),
    ("snow", 0xfffafa),
    ("springgreen", 0x00ff7f),
    ("steelblue", 0x4682b4),
    ("tan", 0xd2b48c),
    ("teal", 0x008080),
    ("thistle", 0xd8bfd8),
    ("tomato", 0xff6347),
    ("turquoise", 0x40e0d0),
    ("violet", 0xee82ee),
    ("wheat", 0xf5deb3),
    ("white", 0xffffff),
    ("whitesmoke", 0xf5f5f5),
    ("yellow", 0xffff00),
    ("yellowgreen", 0x9acd32),
];

/// Looks up a named color.
pub fn named_color(name: &str) -> Option<Color> {
    let lower = name.to_ascii_lowercase();
    NAMED
        .iter()
        .find(|(n, _)| *n == lower)
        .map(|&(_, v)| Color::rgb((v >> 16) as u8, (v >> 8) as u8, v as u8))
}

fn hex_color(h: &str) -> Option<Color> {
    let d: Vec<u8> = h
        .chars()
        .map(|c| c.to_digit(16).map(|v| v as u8))
        .collect::<Option<Vec<u8>>>()?;
    Some(match d.len() {
        3 => Color::rgb(d[0] * 17, d[1] * 17, d[2] * 17),
        4 => Color::rgba(d[0] * 17, d[1] * 17, d[2] * 17, d[3] * 17),
        6 => Color::rgb(d[0] * 16 + d[1], d[2] * 16 + d[3], d[4] * 16 + d[5]),
        8 => Color::rgba(
            d[0] * 16 + d[1],
            d[2] * 16 + d[3],
            d[4] * 16 + d[5],
            d[6] * 16 + d[7],
        ),
        _ => return None,
    })
}

/// Arguments of a color function with commas, slashes and whitespace removed.
fn color_args(args: &[ComponentValue]) -> Vec<&ComponentValue> {
    args.iter()
        .filter(|v| {
            !matches!(
                v,
                ComponentValue::Token(Token::Whitespace)
                    | ComponentValue::Token(Token::Comma)
                    | ComponentValue::Token(Token::Delim('/'))
            )
        })
        .collect()
}

fn channel(v: &ComponentValue) -> Option<f32> {
    match v {
        ComponentValue::Token(Token::Number { value, .. }) => Some(value.clamp(0.0, 255.0)),
        ComponentValue::Token(Token::Percentage(p)) => Some((p * 2.55).clamp(0.0, 255.0)),
        ComponentValue::Token(Token::Ident(i)) if i.eq_ignore_ascii_case("none") => Some(0.0),
        _ => None,
    }
}

fn alpha(v: Option<&&ComponentValue>) -> Option<f32> {
    match v {
        None => Some(1.0),
        Some(ComponentValue::Token(Token::Number { value, .. })) => Some(value.clamp(0.0, 1.0)),
        Some(ComponentValue::Token(Token::Percentage(p))) => Some((p / 100.0).clamp(0.0, 1.0)),
        _ => None,
    }
}

/// Parses an angle and returns degrees.
pub fn angle_deg(v: &ComponentValue) -> Option<f32> {
    match v {
        ComponentValue::Token(Token::Number { value, .. }) => Some(*value),
        ComponentValue::Token(Token::Dimension { value, unit }) => {
            Some(match unit.to_ascii_lowercase().as_str() {
                "deg" => *value,
                "rad" => value.to_degrees(),
                "grad" => *value * 0.9,
                "turn" => *value * 360.0,
                _ => return None,
            })
        }
        _ => None,
    }
}

fn hsl_to_rgb(h: f32, s: f32, l: f32) -> (f32, f32, f32) {
    let h = h.rem_euclid(360.0) / 360.0;
    let s = s.clamp(0.0, 1.0);
    let l = l.clamp(0.0, 1.0);
    let q = if l < 0.5 {
        l * (1.0 + s)
    } else {
        l + s - l * s
    };
    let p = 2.0 * l - q;
    let f = |t: f32| {
        let t = t.rem_euclid(1.0);
        if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        }
    };
    (f(h + 1.0 / 3.0), f(h), f(h - 1.0 / 3.0))
}

/// Parses one color component value.
pub fn parse_color(v: &ComponentValue) -> Option<ColorValue> {
    match v {
        ComponentValue::Token(Token::Ident(name)) => {
            let lower = name.to_ascii_lowercase();
            match lower.as_str() {
                "transparent" => Some(ColorValue::Rgba(Color::TRANSPARENT)),
                "currentcolor" => Some(ColorValue::CurrentColor),
                _ => named_color(&lower).map(ColorValue::Rgba),
            }
        }
        ComponentValue::Token(Token::Hash { value, .. }) => hex_color(value).map(ColorValue::Rgba),
        ComponentValue::Function { name, args } => {
            let a = color_args(args);
            match name.as_str() {
                "rgb" | "rgba" => {
                    if a.len() < 3 || a.len() > 4 {
                        return None;
                    }
                    let r = channel(a[0])?;
                    let g = channel(a[1])?;
                    let b = channel(a[2])?;
                    let al = alpha(a.get(3))?;
                    Some(ColorValue::Rgba(Color::rgba(
                        r.round() as u8,
                        g.round() as u8,
                        b.round() as u8,
                        (al * 255.0).round() as u8,
                    )))
                }
                "hsl" | "hsla" => {
                    if a.len() < 3 || a.len() > 4 {
                        return None;
                    }
                    let h = angle_deg(a[0])?;
                    let pct = |v: &ComponentValue| match v {
                        ComponentValue::Token(Token::Percentage(p)) => Some(*p / 100.0),
                        ComponentValue::Token(Token::Number { value, .. }) => Some(*value / 100.0),
                        _ => None,
                    };
                    let s = pct(a[1])?;
                    let l = pct(a[2])?;
                    let al = alpha(a.get(3))?;
                    let (r, g, b) = hsl_to_rgb(h, s, l);
                    Some(ColorValue::Rgba(Color::rgba(
                        (r * 255.0).round() as u8,
                        (g * 255.0).round() as u8,
                        (b * 255.0).round() as u8,
                        (al * 255.0).round() as u8,
                    )))
                }
                _ => None,
            }
        }
        _ => None,
    }
}

/// A length as a sum of unit terms. `calc()` produces several non-zero terms.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Length {
    pub px: f32,
    pub em: f32,
    pub rem: f32,
    pub pct: f32,
    pub vw: f32,
    pub vh: f32,
    pub vmin: f32,
    pub vmax: f32,
}

impl Length {
    pub fn px(v: f32) -> Length {
        Length {
            px: v,
            ..Default::default()
        }
    }

    pub fn percent(v: f32) -> Length {
        Length {
            pct: v,
            ..Default::default()
        }
    }

    pub fn has_percent(&self) -> bool {
        self.pct != 0.0
    }

    fn scale(self, f: f32) -> Length {
        Length {
            px: self.px * f,
            em: self.em * f,
            rem: self.rem * f,
            pct: self.pct * f,
            vw: self.vw * f,
            vh: self.vh * f,
            vmin: self.vmin * f,
            vmax: self.vmax * f,
        }
    }

    fn add(self, o: Length) -> Length {
        Length {
            px: self.px + o.px,
            em: self.em + o.em,
            rem: self.rem + o.rem,
            pct: self.pct + o.pct,
            vw: self.vw + o.vw,
            vh: self.vh + o.vh,
            vmin: self.vmin + o.vmin,
            vmax: self.vmax + o.vmax,
        }
    }

    fn is_negative(&self) -> bool {
        let terms = [
            self.px, self.em, self.rem, self.pct, self.vw, self.vh, self.vmin, self.vmax,
        ];
        terms.iter().all(|t| *t <= 0.0) && terms.iter().any(|t| *t < 0.0)
    }

    /// True if every term is zero or positive, or the sign cannot be known.
    pub fn non_negative(&self) -> bool {
        !self.is_negative()
    }
}

/// Parses a dimension with a length unit.
pub fn unit_length(value: f32, unit: &str) -> Option<Length> {
    let mut l = Length::default();
    match unit.to_ascii_lowercase().as_str() {
        "px" => l.px = value,
        "em" => l.em = value,
        "rem" => l.rem = value,
        "ex" | "ch" => l.em = value * 0.5,
        "vw" => l.vw = value,
        "vh" => l.vh = value,
        "vmin" => l.vmin = value,
        "vmax" => l.vmax = value,
        "pt" => l.px = value * 4.0 / 3.0,
        "pc" => l.px = value * 16.0,
        "in" => l.px = value * 96.0,
        "cm" => l.px = value * 96.0 / 2.54,
        "mm" => l.px = value * 96.0 / 25.4,
        "q" => l.px = value * 96.0 / 101.6,
        _ => return None,
    }
    Some(l)
}

/// Parses a length or percentage, including `calc()`. Unitless zero is allowed.
pub fn parse_length(v: &ComponentValue) -> Option<Length> {
    match v {
        ComponentValue::Token(Token::Dimension { value, unit }) => unit_length(*value, unit),
        ComponentValue::Token(Token::Percentage(p)) => Some(Length::percent(*p)),
        ComponentValue::Token(Token::Number { value, .. }) if *value == 0.0 => {
            Some(Length::px(0.0))
        }
        ComponentValue::Function { name, args } if name == "calc" => {
            let items: Vec<&ComponentValue> = args.iter().filter(|v| !v.is_whitespace()).collect();
            calc_sum(&items).and_then(|c| match c {
                CalcValue::Len(l) => Some(l),
                CalcValue::Num(0.0) => Some(Length::px(0.0)),
                _ => None,
            })
        }
        ComponentValue::Function { name, args }
            if matches!(name.as_str(), "min" | "max" | "clamp") =>
        {
            // Only supports arguments with the same single unit family; we
            // evaluate assuming 1em = 16px and treat percentages as unknown.
            let parts: Vec<Length> = args
                .split(|a| matches!(a, ComponentValue::Token(Token::Comma)))
                .map(|p| {
                    let items: Vec<&ComponentValue> =
                        p.iter().filter(|v| !v.is_whitespace()).collect();
                    match calc_sum(&items) {
                        Some(CalcValue::Len(l)) => Some(l),
                        _ => None,
                    }
                })
                .collect::<Option<Vec<_>>>()?;
            pick_min_max(name, &parts)
        }
        _ => None,
    }
}

fn approx_px(l: &Length) -> f32 {
    l.px + l.em * 16.0 + l.rem * 16.0 + l.vw * 8.0 + l.vh * 6.0 + l.pct * 8.0
}

fn pick_min_max(name: &str, parts: &[Length]) -> Option<Length> {
    match name {
        "min" => parts
            .iter()
            .copied()
            .min_by(|a, b| approx_px(a).total_cmp(&approx_px(b))),
        "max" => parts
            .iter()
            .copied()
            .max_by(|a, b| approx_px(a).total_cmp(&approx_px(b))),
        _ => {
            if parts.len() != 3 {
                return None;
            }
            let v = approx_px(&parts[1]);
            if v < approx_px(&parts[0]) {
                Some(parts[0])
            } else if v > approx_px(&parts[2]) {
                Some(parts[2])
            } else {
                Some(parts[1])
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum CalcValue {
    Num(f32),
    Len(Length),
}

fn calc_sum(items: &[&ComponentValue]) -> Option<CalcValue> {
    // Split on + and - at this level.
    let mut terms: Vec<(f32, &[&ComponentValue])> = Vec::new();
    let mut start = 0;
    let mut sign = 1.0;
    for (i, it) in items.iter().enumerate() {
        if let ComponentValue::Token(Token::Delim(c @ ('+' | '-'))) = it {
            if i == start {
                return None;
            }
            terms.push((sign, &items[start..i]));
            sign = if *c == '+' { 1.0 } else { -1.0 };
            start = i + 1;
        }
    }
    terms.push((sign, &items[start..]));
    let mut acc: Option<CalcValue> = None;
    for (s, t) in terms {
        let v = calc_product(t)?;
        let v = match v {
            CalcValue::Num(n) => CalcValue::Num(n * s),
            CalcValue::Len(l) => CalcValue::Len(l.scale(s)),
        };
        acc = Some(match (acc, v) {
            (None, v) => v,
            (Some(CalcValue::Num(a)), CalcValue::Num(b)) => CalcValue::Num(a + b),
            (Some(CalcValue::Len(a)), CalcValue::Len(b)) => CalcValue::Len(a.add(b)),
            _ => return None,
        });
    }
    acc
}

fn calc_product(items: &[&ComponentValue]) -> Option<CalcValue> {
    let mut acc: Option<CalcValue> = None;
    let mut op = '*';
    for it in items {
        if let ComponentValue::Token(Token::Delim(c @ ('*' | '/'))) = it {
            op = *c;
            continue;
        }
        let v = calc_leaf(it)?;
        acc = Some(match (acc, v, op) {
            (None, v, _) => v,
            (Some(CalcValue::Num(a)), CalcValue::Num(b), '*') => CalcValue::Num(a * b),
            (Some(CalcValue::Num(a)), CalcValue::Num(b), _) if b != 0.0 => CalcValue::Num(a / b),
            (Some(CalcValue::Num(a)), CalcValue::Len(l), '*') => CalcValue::Len(l.scale(a)),
            (Some(CalcValue::Len(l)), CalcValue::Num(b), '*') => CalcValue::Len(l.scale(b)),
            (Some(CalcValue::Len(l)), CalcValue::Num(b), _) if b != 0.0 => {
                CalcValue::Len(l.scale(1.0 / b))
            }
            _ => return None,
        });
    }
    acc
}

fn calc_leaf(v: &ComponentValue) -> Option<CalcValue> {
    match v {
        ComponentValue::Token(Token::Number { value, .. }) => Some(CalcValue::Num(*value)),
        ComponentValue::Token(Token::Dimension { value, unit }) => {
            unit_length(*value, unit).map(CalcValue::Len)
        }
        ComponentValue::Token(Token::Percentage(p)) => Some(CalcValue::Len(Length::percent(*p))),
        ComponentValue::Block { open: '(', content } => {
            let items: Vec<&ComponentValue> =
                content.iter().filter(|v| !v.is_whitespace()).collect();
            calc_sum(&items)
        }
        ComponentValue::Function { name, args } if name == "calc" => {
            let items: Vec<&ComponentValue> = args.iter().filter(|v| !v.is_whitespace()).collect();
            calc_sum(&items)
        }
        _ => None,
    }
}

/// Parses a plain number.
pub fn parse_number(v: &ComponentValue) -> Option<f32> {
    match v {
        ComponentValue::Token(Token::Number { value, .. }) => Some(*value),
        _ => None,
    }
}

/// Non-whitespace values of a declaration.
pub fn words(values: &[ComponentValue]) -> Vec<&ComponentValue> {
    values.iter().filter(|v| !v.is_whitespace()).collect()
}
