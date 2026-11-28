//! Selectors: parsing, specificity and matching.

use crate::parser::ComponentValue;
use crate::tokenizer::Token;

/// What a selector needs to know about an element.
pub trait Element: Copy {
    fn parent_element(&self) -> Option<Self>;
    fn prev_sibling_element(&self) -> Option<Self>;
    fn next_sibling_element(&self) -> Option<Self>;
    fn local_name(&self) -> &str;
    fn id(&self) -> Option<&str>;
    fn has_class(&self, name: &str) -> bool;
    fn attr(&self, name: &str) -> Option<&str>;
    /// True when the element has no element children and no text.
    fn is_empty(&self) -> bool;
    fn is_root(&self) -> bool {
        self.parent_element().is_none()
    }
}

/// How two compound selectors relate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Combinator {
    Descendant,
    Child,
    NextSibling,
    SubsequentSibling,
}

/// Attribute selector operators.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AttrOp {
    Exists,
    Equals,
    Includes,
    DashMatch,
    Prefix,
    Suffix,
    Substring,
}

/// One simple selector.
#[derive(Clone, Debug, PartialEq)]
pub enum Simple {
    Universal,
    Type(String),
    Id(String),
    Class(String),
    Attr {
        name: String,
        op: AttrOp,
        value: String,
        case_insensitive: bool,
    },
    Pseudo(PseudoClass),
}

/// Supported pseudo-classes.
#[derive(Clone, Debug, PartialEq)]
pub enum PseudoClass {
    FirstChild,
    LastChild,
    OnlyChild,
    FirstOfType,
    LastOfType,
    OnlyOfType,
    NthChild(i32, i32),
    NthLastChild(i32, i32),
    NthOfType(i32, i32),
    NthLastOfType(i32, i32),
    Not(Vec<Selector>),
    Is(Vec<Selector>),
    Where(Vec<Selector>),
    Root,
    Empty,
    Link,
    Checked,
    Disabled,
    Enabled,
    /// Dynamic states such as `:hover`. They never match in a static render.
    Never,
}

/// Pseudo-elements.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PseudoElement {
    Before,
    After,
    /// Parsed but not rendered (`::first-line`, `::selection`, ...).
    Unsupported,
}

/// A sequence of simple selectors with no combinator.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Compound(pub Vec<Simple>);

/// A complex selector, stored left to right.
#[derive(Clone, Debug, PartialEq)]
pub struct Selector {
    pub compounds: Vec<Compound>,
    /// `combinators[i]` sits between `compounds[i]` and `compounds[i + 1]`.
    pub combinators: Vec<Combinator>,
    pub pseudo_element: Option<PseudoElement>,
}

/// Specificity as (ids, classes, types) packed into one number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Default, Hash)]
pub struct Specificity(pub u32);

impl Specificity {
    pub fn new(a: u32, b: u32, c: u32) -> Self {
        Specificity((a.min(1023) << 20) | (b.min(1023) << 10) | c.min(1023))
    }
    pub fn parts(self) -> (u32, u32, u32) {
        (self.0 >> 20, (self.0 >> 10) & 1023, self.0 & 1023)
    }
}

impl Selector {
    /// Specificity as defined in Selectors Level 4.
    pub fn specificity(&self) -> Specificity {
        let (mut a, mut b, mut c) = (0, 0, 0);
        for comp in &self.compounds {
            let (x, y, z) = compound_specificity(comp);
            a += x;
            b += y;
            c += z;
        }
        if matches!(
            self.pseudo_element,
            Some(PseudoElement::Before | PseudoElement::After | PseudoElement::Unsupported)
        ) {
            c += 1;
        }
        Specificity::new(a, b, c)
    }

    /// Whether the selector matches the element (ignoring any pseudo-element).
    pub fn matches<E: Element>(&self, el: E) -> bool {
        if self.compounds.is_empty() {
            return false;
        }
        match_from(self, self.compounds.len() - 1, el)
    }

    /// Writes the selector back as text.
    pub fn to_css(&self) -> String {
        let mut s = String::new();
        for (i, c) in self.compounds.iter().enumerate() {
            if i > 0 {
                s.push_str(match self.combinators[i - 1] {
                    Combinator::Descendant => " ",
                    Combinator::Child => " > ",
                    Combinator::NextSibling => " + ",
                    Combinator::SubsequentSibling => " ~ ",
                });
            }
            if c.0.is_empty() {
                s.push('*');
            }
            for simple in &c.0 {
                s.push_str(&simple_to_css(simple));
            }
        }
        match self.pseudo_element {
            Some(PseudoElement::Before) => s.push_str("::before"),
            Some(PseudoElement::After) => s.push_str("::after"),
            Some(PseudoElement::Unsupported) => s.push_str("::other"),
            None => {}
        }
        s
    }
}

fn simple_to_css(s: &Simple) -> String {
    match s {
        Simple::Universal => "*".into(),
        Simple::Type(t) => t.clone(),
        Simple::Id(i) => format!("#{i}"),
        Simple::Class(c) => format!(".{c}"),
        Simple::Attr {
            name, op, value, ..
        } => {
            let o = match op {
                AttrOp::Exists => return format!("[{name}]"),
                AttrOp::Equals => "=",
                AttrOp::Includes => "~=",
                AttrOp::DashMatch => "|=",
                AttrOp::Prefix => "^=",
                AttrOp::Suffix => "$=",
                AttrOp::Substring => "*=",
            };
            format!("[{name}{o}\"{value}\"]")
        }
        Simple::Pseudo(p) => match p {
            PseudoClass::FirstChild => ":first-child".into(),
            PseudoClass::LastChild => ":last-child".into(),
            PseudoClass::OnlyChild => ":only-child".into(),
            PseudoClass::FirstOfType => ":first-of-type".into(),
            PseudoClass::LastOfType => ":last-of-type".into(),
            PseudoClass::OnlyOfType => ":only-of-type".into(),
            PseudoClass::NthChild(a, b) => format!(":nth-child({a}n+{b})"),
            PseudoClass::NthLastChild(a, b) => format!(":nth-last-child({a}n+{b})"),
            PseudoClass::NthOfType(a, b) => format!(":nth-of-type({a}n+{b})"),
            PseudoClass::NthLastOfType(a, b) => format!(":nth-last-of-type({a}n+{b})"),
            PseudoClass::Not(l) | PseudoClass::Is(l) | PseudoClass::Where(l) => {
                let name = match p {
                    PseudoClass::Not(_) => "not",
                    PseudoClass::Is(_) => "is",
                    _ => "where",
                };
                let inner: Vec<String> = l.iter().map(|s| s.to_css()).collect();
                format!(":{name}({})", inner.join(", "))
            }
            PseudoClass::Root => ":root".into(),
            PseudoClass::Empty => ":empty".into(),
            PseudoClass::Link => ":link".into(),
            PseudoClass::Checked => ":checked".into(),
            PseudoClass::Disabled => ":disabled".into(),
            PseudoClass::Enabled => ":enabled".into(),
            PseudoClass::Never => ":hover".into(),
        },
    }
}

fn max_specificity(list: &[Selector]) -> (u32, u32, u32) {
    list.iter()
        .map(|s| s.specificity().parts())
        .max()
        .unwrap_or((0, 0, 0))
}

fn compound_specificity(c: &Compound) -> (u32, u32, u32) {
    let (mut a, mut b, mut cc) = (0, 0, 0);
    for s in &c.0 {
        match s {
            Simple::Universal => {}
            Simple::Type(_) => cc += 1,
            Simple::Id(_) => a += 1,
            Simple::Class(_) | Simple::Attr { .. } => b += 1,
            Simple::Pseudo(PseudoClass::Where(_)) => {}
            Simple::Pseudo(PseudoClass::Not(l)) | Simple::Pseudo(PseudoClass::Is(l)) => {
                let (x, y, z) = max_specificity(l);
                a += x;
                b += y;
                cc += z;
            }
            Simple::Pseudo(_) => b += 1,
        }
    }
    (a, b, cc)
}

fn match_from<E: Element>(sel: &Selector, idx: usize, el: E) -> bool {
    if !match_compound(&sel.compounds[idx], el) {
        return false;
    }
    if idx == 0 {
        return true;
    }
    match sel.combinators[idx - 1] {
        Combinator::Child => el
            .parent_element()
            .is_some_and(|p| match_from(sel, idx - 1, p)),
        Combinator::Descendant => {
            let mut cur = el.parent_element();
            while let Some(p) = cur {
                if match_from(sel, idx - 1, p) {
                    return true;
                }
                cur = p.parent_element();
            }
            false
        }
        Combinator::NextSibling => el
            .prev_sibling_element()
            .is_some_and(|p| match_from(sel, idx - 1, p)),
        Combinator::SubsequentSibling => {
            let mut cur = el.prev_sibling_element();
            while let Some(p) = cur {
                if match_from(sel, idx - 1, p) {
                    return true;
                }
                cur = p.prev_sibling_element();
            }
            false
        }
    }
}

fn match_compound<E: Element>(c: &Compound, el: E) -> bool {
    c.0.iter().all(|s| match_simple(s, el))
}

fn nth_matches(a: i32, b: i32, idx: i32) -> bool {
    if a == 0 {
        return idx == b;
    }
    let diff = idx - b;
    diff % a == 0 && diff / a >= 0
}

fn index_of<E: Element>(el: E, same_type: bool, from_end: bool) -> i32 {
    let mut n = 1;
    let mut cur = if from_end {
        el.next_sibling_element()
    } else {
        el.prev_sibling_element()
    };
    while let Some(s) = cur {
        if !same_type || s.local_name() == el.local_name() {
            n += 1;
        }
        cur = if from_end {
            s.next_sibling_element()
        } else {
            s.prev_sibling_element()
        };
    }
    n
}

fn match_simple<E: Element>(s: &Simple, el: E) -> bool {
    match s {
        Simple::Universal => true,
        Simple::Type(t) => el.local_name().eq_ignore_ascii_case(t),
        Simple::Id(i) => el.id() == Some(i.as_str()),
        Simple::Class(c) => el.has_class(c),
        Simple::Attr {
            name,
            op,
            value,
            case_insensitive,
        } => {
            let Some(v) = el.attr(name) else {
                return false;
            };
            let (v, want) = if *case_insensitive {
                (v.to_ascii_lowercase(), value.to_ascii_lowercase())
            } else {
                (v.to_string(), value.clone())
            };
            match op {
                AttrOp::Exists => true,
                AttrOp::Equals => v == want,
                AttrOp::Includes => v.split_ascii_whitespace().any(|w| w == want),
                AttrOp::DashMatch => v == want || v.starts_with(&format!("{want}-")),
                AttrOp::Prefix => !want.is_empty() && v.starts_with(&want),
                AttrOp::Suffix => !want.is_empty() && v.ends_with(&want),
                AttrOp::Substring => !want.is_empty() && v.contains(&want),
            }
        }
        Simple::Pseudo(p) => match p {
            PseudoClass::FirstChild => el.prev_sibling_element().is_none(),
            PseudoClass::LastChild => el.next_sibling_element().is_none(),
            PseudoClass::OnlyChild => {
                el.prev_sibling_element().is_none() && el.next_sibling_element().is_none()
            }
            PseudoClass::FirstOfType => index_of(el, true, false) == 1,
            PseudoClass::LastOfType => index_of(el, true, true) == 1,
            PseudoClass::OnlyOfType => {
                index_of(el, true, false) == 1 && index_of(el, true, true) == 1
            }
            PseudoClass::NthChild(a, b) => nth_matches(*a, *b, index_of(el, false, false)),
            PseudoClass::NthLastChild(a, b) => nth_matches(*a, *b, index_of(el, false, true)),
            PseudoClass::NthOfType(a, b) => nth_matches(*a, *b, index_of(el, true, false)),
            PseudoClass::NthLastOfType(a, b) => nth_matches(*a, *b, index_of(el, true, true)),
            PseudoClass::Not(list) => !list.iter().any(|s| s.matches(el)),
            PseudoClass::Is(list) | PseudoClass::Where(list) => list.iter().any(|s| s.matches(el)),
            PseudoClass::Root => el.is_root(),
            PseudoClass::Empty => el.is_empty(),
            PseudoClass::Link => {
                matches!(el.local_name(), "a" | "area") && el.attr("href").is_some()
            }
            PseudoClass::Checked => el.attr("checked").is_some() || el.attr("selected").is_some(),
            PseudoClass::Disabled => el.attr("disabled").is_some(),
            PseudoClass::Enabled => {
                matches!(el.local_name(), "input" | "button" | "select" | "textarea")
                    && el.attr("disabled").is_none()
            }
            PseudoClass::Never => false,
        },
    }
}

// ---------------------------------------------------------------- parsing

/// Parses a comma separated selector list. Returns `None` if any selector is
/// invalid, which makes the whole rule invalid.
pub fn parse_selector_list(values: &[ComponentValue]) -> Option<Vec<Selector>> {
    let mut out = Vec::new();
    for group in values.split(|v| matches!(v, ComponentValue::Token(Token::Comma))) {
        out.push(parse_complex(group)?);
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

/// Parses selector text, such as `div > p.note`.
pub fn parse_selectors(text: &str) -> Option<Vec<Selector>> {
    let values = crate::parser::parse_value(text);
    parse_selector_list(&values)
}

fn parse_complex(values: &[ComponentValue]) -> Option<Selector> {
    let mut compounds: Vec<Compound> = Vec::new();
    let mut combinators: Vec<Combinator> = Vec::new();
    let mut current = Compound::default();
    let mut have_current = false;
    let mut pending: Option<Combinator> = None;
    let mut saw_ws = false;
    let mut pseudo_element = None;
    let mut i = 0;

    let flush = |current: &mut Compound,
                 have_current: &mut bool,
                 compounds: &mut Vec<Compound>,
                 combinators: &mut Vec<Combinator>,
                 pending: &mut Option<Combinator>,
                 saw_ws: &mut bool| {
        if *have_current {
            if !compounds.is_empty() {
                combinators.push(pending.take().unwrap_or(Combinator::Descendant));
            }
            compounds.push(std::mem::take(current));
            *have_current = false;
        }
        *saw_ws = false;
    };

    while i < values.len() {
        let v = &values[i];
        // Anything after a pseudo-element is unsupported.
        if pseudo_element.is_some() && !v.is_whitespace() {
            return None;
        }
        match v {
            ComponentValue::Token(Token::Whitespace) => {
                if have_current {
                    flush(
                        &mut current,
                        &mut have_current,
                        &mut compounds,
                        &mut combinators,
                        &mut pending,
                        &mut saw_ws,
                    );
                    saw_ws = true;
                }
            }
            ComponentValue::Token(Token::Delim(c @ ('>' | '+' | '~'))) => {
                flush(
                    &mut current,
                    &mut have_current,
                    &mut compounds,
                    &mut combinators,
                    &mut pending,
                    &mut saw_ws,
                );
                if compounds.is_empty() || pending.is_some() {
                    return None;
                }
                pending = Some(match c {
                    '>' => Combinator::Child,
                    '+' => Combinator::NextSibling,
                    _ => Combinator::SubsequentSibling,
                });
            }
            _ => {
                if !have_current && saw_ws && pending.is_none() && !compounds.is_empty() {
                    pending = Some(Combinator::Descendant);
                }
                let simple = match v {
                    ComponentValue::Token(Token::Ident(name)) => {
                        if have_current {
                            return None;
                        }
                        Simple::Type(name.to_ascii_lowercase())
                    }
                    ComponentValue::Token(Token::Delim('*')) => {
                        if have_current {
                            return None;
                        }
                        Simple::Universal
                    }
                    ComponentValue::Token(Token::Hash { value, is_id }) => {
                        if !is_id {
                            return None;
                        }
                        Simple::Id(value.clone())
                    }
                    ComponentValue::Token(Token::Delim('.')) => {
                        i += 1;
                        match values.get(i) {
                            Some(ComponentValue::Token(Token::Ident(c))) => {
                                Simple::Class(c.clone())
                            }
                            _ => return None,
                        }
                    }
                    ComponentValue::Block { open: '[', content } => parse_attr(content)?,
                    ComponentValue::Token(Token::Colon) => {
                        i += 1;
                        let double =
                            matches!(values.get(i), Some(ComponentValue::Token(Token::Colon)));
                        if double {
                            i += 1;
                        }
                        match values.get(i) {
                            Some(ComponentValue::Token(Token::Ident(name))) => {
                                let name = name.to_ascii_lowercase();
                                let pe = match name.as_str() {
                                    "before" => Some(PseudoElement::Before),
                                    "after" => Some(PseudoElement::After),
                                    "first-line" | "first-letter" => {
                                        Some(PseudoElement::Unsupported)
                                    }
                                    "marker" | "selection" | "placeholder" | "backdrop"
                                        if double =>
                                    {
                                        Some(PseudoElement::Unsupported)
                                    }
                                    _ => None,
                                };
                                if let Some(pe) = pe {
                                    pseudo_element = Some(pe);
                                    have_current = true;
                                    i += 1;
                                    continue;
                                }
                                if double {
                                    return None;
                                }
                                Simple::Pseudo(parse_pseudo_ident(&name)?)
                            }
                            Some(ComponentValue::Function { name, args }) if !double => {
                                Simple::Pseudo(parse_pseudo_fn(name, args)?)
                            }
                            _ => return None,
                        }
                    }
                    _ => return None,
                };
                current.0.push(simple);
                have_current = true;
            }
        }
        i += 1;
    }
    flush(
        &mut current,
        &mut have_current,
        &mut compounds,
        &mut combinators,
        &mut pending,
        &mut saw_ws,
    );
    if pending.is_some() || compounds.is_empty() {
        return None;
    }
    Some(Selector {
        compounds,
        combinators,
        pseudo_element,
    })
}

fn parse_pseudo_ident(name: &str) -> Option<PseudoClass> {
    Some(match name {
        "first-child" => PseudoClass::FirstChild,
        "last-child" => PseudoClass::LastChild,
        "only-child" => PseudoClass::OnlyChild,
        "first-of-type" => PseudoClass::FirstOfType,
        "last-of-type" => PseudoClass::LastOfType,
        "only-of-type" => PseudoClass::OnlyOfType,
        "root" => PseudoClass::Root,
        "empty" => PseudoClass::Empty,
        "link" | "any-link" => PseudoClass::Link,
        "checked" => PseudoClass::Checked,
        "disabled" => PseudoClass::Disabled,
        "enabled" => PseudoClass::Enabled,
        "hover" | "active" | "focus" | "visited" | "focus-within" | "focus-visible" | "target"
        | "placeholder-shown" | "invalid" | "valid" => PseudoClass::Never,
        _ => return None,
    })
}

fn parse_pseudo_fn(name: &str, args: &[ComponentValue]) -> Option<PseudoClass> {
    match name {
        "not" => Some(PseudoClass::Not(parse_selector_list(args)?)),
        "is" | "matches" => Some(PseudoClass::Is(parse_selector_list(args)?)),
        "where" => Some(PseudoClass::Where(parse_selector_list(args)?)),
        "nth-child" | "nth-last-child" | "nth-of-type" | "nth-last-of-type" => {
            let (a, b) = parse_anb(args)?;
            Some(match name {
                "nth-child" => PseudoClass::NthChild(a, b),
                "nth-last-child" => PseudoClass::NthLastChild(a, b),
                "nth-of-type" => PseudoClass::NthOfType(a, b),
                _ => PseudoClass::NthLastOfType(a, b),
            })
        }
        _ => None,
    }
}

/// Parses the `an+b` microsyntax.
pub fn parse_anb(args: &[ComponentValue]) -> Option<(i32, i32)> {
    let mut s = String::new();
    for v in args {
        match v {
            ComponentValue::Token(Token::Whitespace) => {}
            ComponentValue::Token(Token::Number { value, .. }) => {
                if s.ends_with('n') && *value >= 0.0 {
                    s.push('+');
                }
                s.push_str(&format!("{}", *value as i32));
            }
            ComponentValue::Token(Token::Dimension { value, unit }) => {
                s.push_str(&format!("{}{}", *value as i32, unit.to_ascii_lowercase()));
            }
            ComponentValue::Token(Token::Ident(i)) => s.push_str(&i.to_ascii_lowercase()),
            ComponentValue::Token(Token::Delim(c @ ('+' | '-'))) => s.push(*c),
            _ => return None,
        }
    }
    match s.as_str() {
        "odd" => return Some((2, 1)),
        "even" => return Some((2, 0)),
        _ => {}
    }
    if let Some(npos) = s.find('n') {
        let a_part = &s[..npos];
        let b_part = &s[npos + 1..];
        let a = match a_part {
            "" | "+" => 1,
            "-" => -1,
            x => x.parse().ok()?,
        };
        let b = if b_part.is_empty() {
            0
        } else {
            let b_part = b_part.strip_prefix('+').unwrap_or(b_part);
            if b_part.starts_with('+') {
                return None;
            }
            b_part.parse().ok()?
        };
        Some((a, b))
    } else {
        Some((0, s.parse().ok()?))
    }
}

fn parse_attr(content: &[ComponentValue]) -> Option<Simple> {
    let items: Vec<&ComponentValue> = content.iter().filter(|v| !v.is_whitespace()).collect();
    let name = match items.first() {
        Some(ComponentValue::Token(Token::Ident(n))) => n.to_ascii_lowercase(),
        _ => return None,
    };
    if items.len() == 1 {
        return Some(Simple::Attr {
            name,
            op: AttrOp::Exists,
            value: String::new(),
            case_insensitive: false,
        });
    }
    let (op, rest) = match (items.get(1), items.get(2)) {
        (Some(ComponentValue::Token(Token::Delim('='))), _) => (AttrOp::Equals, 2),
        (
            Some(ComponentValue::Token(Token::Delim(c))),
            Some(ComponentValue::Token(Token::Delim('='))),
        ) => {
            let op = match c {
                '~' => AttrOp::Includes,
                '|' => AttrOp::DashMatch,
                '^' => AttrOp::Prefix,
                '$' => AttrOp::Suffix,
                '*' => AttrOp::Substring,
                _ => return None,
            };
            (op, 3)
        }
        _ => return None,
    };
    let value = match items.get(rest) {
        Some(ComponentValue::Token(Token::Ident(v))) => v.clone(),
        Some(ComponentValue::Token(Token::String(v))) => v.clone(),
        Some(ComponentValue::Token(Token::Number { value, .. })) => format!("{value}"),
        _ => return None,
    };
    let mut case_insensitive = false;
    match items.get(rest + 1) {
        None => {}
        Some(ComponentValue::Token(Token::Ident(f))) if f.eq_ignore_ascii_case("i") => {
            case_insensitive = true
        }
        Some(ComponentValue::Token(Token::Ident(f))) if f.eq_ignore_ascii_case("s") => {}
        _ => return None,
    }
    if items.len() > rest + 2 {
        return None;
    }
    Some(Simple::Attr {
        name,
        op,
        value,
        case_insensitive,
    })
}
