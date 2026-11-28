//! A small subset of media queries: media types plus `min-`/`max-` width and
//! height features, `orientation`, `and`, `not`, `only` and comma lists.

use crate::parser::ComponentValue;
use crate::tokenizer::Token;

#[derive(Clone, Debug, PartialEq)]
enum Feature {
    MinWidth(f32),
    MaxWidth(f32),
    MinHeight(f32),
    MaxHeight(f32),
    Landscape,
    Portrait,
    /// A feature we do not understand; makes the query false.
    Unknown,
    /// A feature that is always true for a screen render (`color`, `hover`...).
    True,
}

#[derive(Clone, Debug, PartialEq)]
struct MediaQuery {
    negated: bool,
    media_type_ok: bool,
    features: Vec<Feature>,
}

/// A parsed media query list.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct MediaQueryList {
    queries: Vec<MediaQuery>,
}

fn length_px(v: &ComponentValue) -> Option<f32> {
    match v {
        ComponentValue::Token(Token::Dimension { value, unit }) => {
            let u = unit.to_ascii_lowercase();
            Some(match u.as_str() {
                "px" => *value,
                "em" | "rem" => *value * 16.0,
                "pt" => *value * 4.0 / 3.0,
                "cm" => *value * 96.0 / 2.54,
                "mm" => *value * 96.0 / 25.4,
                "in" => *value * 96.0,
                _ => return None,
            })
        }
        ComponentValue::Token(Token::Number { value, .. }) if *value == 0.0 => Some(0.0),
        _ => None,
    }
}

fn parse_feature(content: &[ComponentValue]) -> Feature {
    let items: Vec<&ComponentValue> = content.iter().filter(|v| !v.is_whitespace()).collect();
    let name = match items.first().and_then(|v| v.ident()) {
        Some(n) => n.to_ascii_lowercase(),
        None => return Feature::Unknown,
    };
    if items.len() == 1 {
        return match name.as_str() {
            "color" | "hover" | "pointer" => Feature::True,
            _ => Feature::Unknown,
        };
    }
    if !matches!(items.get(1), Some(ComponentValue::Token(Token::Colon))) {
        return Feature::Unknown;
    }
    let Some(value) = items.get(2) else {
        return Feature::Unknown;
    };
    match name.as_str() {
        "min-width" => length_px(value).map_or(Feature::Unknown, Feature::MinWidth),
        "max-width" => length_px(value).map_or(Feature::Unknown, Feature::MaxWidth),
        "min-height" => length_px(value).map_or(Feature::Unknown, Feature::MinHeight),
        "max-height" => length_px(value).map_or(Feature::Unknown, Feature::MaxHeight),
        "orientation" => match value.ident().map(|s| s.to_ascii_lowercase()).as_deref() {
            Some("landscape") => Feature::Landscape,
            Some("portrait") => Feature::Portrait,
            _ => Feature::Unknown,
        },
        "prefers-color-scheme" => match value.ident().map(|s| s.to_ascii_lowercase()).as_deref() {
            Some("light") => Feature::True,
            _ => Feature::Unknown,
        },
        "prefers-reduced-motion" => {
            match value.ident().map(|s| s.to_ascii_lowercase()).as_deref() {
                Some("no-preference") => Feature::True,
                _ => Feature::Unknown,
            }
        }
        _ => Feature::Unknown,
    }
}

impl MediaQueryList {
    /// Parses a media query list from an `@media` prelude.
    pub fn parse(prelude: &[ComponentValue]) -> MediaQueryList {
        let mut queries = Vec::new();
        for part in prelude.split(|v| matches!(v, ComponentValue::Token(Token::Comma))) {
            let mut q = MediaQuery {
                negated: false,
                media_type_ok: true,
                features: Vec::new(),
            };
            let mut any = false;
            for v in part.iter().filter(|v| !v.is_whitespace()) {
                any = true;
                match v {
                    ComponentValue::Token(Token::Ident(w)) => match w.to_ascii_lowercase().as_str()
                    {
                        "not" => q.negated = true,
                        "only" | "and" => {}
                        "all" | "screen" => q.media_type_ok = true,
                        _ => q.media_type_ok = false,
                    },
                    ComponentValue::Block { open: '(', content } => {
                        q.features.push(parse_feature(content))
                    }
                    _ => q.features.push(Feature::Unknown),
                }
            }
            if any {
                queries.push(q);
            }
        }
        MediaQueryList { queries }
    }

    /// Evaluates the list for a viewport of the given size.
    pub fn matches(&self, width: f32, height: f32) -> bool {
        if self.queries.is_empty() {
            return true;
        }
        self.queries.iter().any(|q| {
            let ok = q.media_type_ok
                && q.features.iter().all(|f| match f {
                    Feature::MinWidth(v) => width >= *v,
                    Feature::MaxWidth(v) => width <= *v,
                    Feature::MinHeight(v) => height >= *v,
                    Feature::MaxHeight(v) => height <= *v,
                    Feature::Landscape => width >= height,
                    Feature::Portrait => height > width,
                    Feature::True => true,
                    Feature::Unknown => false,
                });
            ok != q.negated
        })
    }
}
