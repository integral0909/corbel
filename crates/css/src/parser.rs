//! CSS parser: component values, rules and declarations (CSS Syntax Level 3,
//! section 5), plus the stylesheet model used by the cascade.

use crate::media::MediaQueryList;
use crate::selector::{parse_selector_list, Selector};
use crate::tokenizer::{tokenize, Token};

/// A component value: a preserved token, a function or a simple block.
#[derive(Clone, Debug, PartialEq)]
pub enum ComponentValue {
    Token(Token),
    Function {
        name: String,
        args: Vec<ComponentValue>,
    },
    Block {
        open: char,
        content: Vec<ComponentValue>,
    },
}

impl ComponentValue {
    pub fn is_whitespace(&self) -> bool {
        matches!(self, ComponentValue::Token(Token::Whitespace))
    }

    pub fn ident(&self) -> Option<&str> {
        match self {
            ComponentValue::Token(Token::Ident(s)) => Some(s),
            _ => None,
        }
    }

    pub fn to_css(&self) -> String {
        match self {
            ComponentValue::Token(t) => t.to_css(),
            ComponentValue::Function { name, args } => {
                format!("{name}({})", to_css(args))
            }
            ComponentValue::Block { open, content } => {
                let close = match open {
                    '{' => '}',
                    '[' => ']',
                    _ => ')',
                };
                format!("{open}{}{close}", to_css(content))
            }
        }
    }
}

/// Serialises a list of component values.
pub fn to_css(values: &[ComponentValue]) -> String {
    let mut s = String::new();
    for v in values {
        s.push_str(&v.to_css());
    }
    s.trim().to_string()
}

/// A property declaration.
#[derive(Clone, Debug, PartialEq)]
pub struct Declaration {
    pub name: String,
    pub value: Vec<ComponentValue>,
    pub important: bool,
}

/// A style rule.
#[derive(Clone, Debug)]
pub struct StyleRule {
    pub selectors: Vec<Selector>,
    pub declarations: Vec<Declaration>,
}

/// A rule in a stylesheet.
#[derive(Clone, Debug)]
pub enum Rule {
    Style(StyleRule),
    Media {
        query: MediaQueryList,
        rules: Vec<Rule>,
    },
    /// Any other at-rule; kept only by name.
    At(String),
}

/// A parsed stylesheet.
#[derive(Clone, Debug, Default)]
pub struct Stylesheet {
    pub rules: Vec<Rule>,
}

impl Stylesheet {
    /// Parses a stylesheet. Invalid rules are dropped, as the spec requires.
    pub fn parse(source: &str) -> Stylesheet {
        let tokens = tokenize(source);
        let mut p = Parser::new(&tokens);
        let raw = p.consume_rule_list(true);
        Stylesheet {
            rules: raw.into_iter().filter_map(interpret_rule).collect(),
        }
    }

    /// Calls `f` on every style rule whose media conditions hold.
    pub fn for_each_style_rule<'a>(
        &'a self,
        width: f32,
        height: f32,
        f: &mut dyn FnMut(&'a StyleRule),
    ) {
        fn walk<'a>(rules: &'a [Rule], w: f32, h: f32, f: &mut dyn FnMut(&'a StyleRule)) {
            for r in rules {
                match r {
                    Rule::Style(s) => f(s),
                    Rule::Media { query, rules } => {
                        if query.matches(w, h) {
                            walk(rules, w, h, f);
                        }
                    }
                    Rule::At(_) => {}
                }
            }
        }
        walk(&self.rules, width, height, f);
    }
}

/// Parses the contents of a `style` attribute.
pub fn parse_declaration_list(source: &str) -> Vec<Declaration> {
    let tokens = tokenize(source);
    let values = Parser::new(&tokens).consume_all();
    declarations_from(&values)
}

/// Parses a stand-alone value such as `1px solid red`.
pub fn parse_value(source: &str) -> Vec<ComponentValue> {
    let tokens = tokenize(source);
    Parser::new(&tokens).consume_all()
}

enum RawRule {
    Qualified {
        prelude: Vec<ComponentValue>,
        block: Vec<ComponentValue>,
    },
    At {
        name: String,
        prelude: Vec<ComponentValue>,
        block: Option<Vec<ComponentValue>>,
    },
}

struct Parser<'a> {
    toks: &'a [Token],
    pos: usize,
}

impl<'a> Parser<'a> {
    fn new(toks: &'a [Token]) -> Self {
        Parser { toks, pos: 0 }
    }

    fn peek(&self) -> &Token {
        self.toks.get(self.pos).unwrap_or(&Token::Eof)
    }

    fn next(&mut self) -> Token {
        let t = self.peek().clone();
        if self.pos < self.toks.len() {
            self.pos += 1;
        }
        t
    }

    fn consume_all(&mut self) -> Vec<ComponentValue> {
        let mut v = Vec::new();
        while *self.peek() != Token::Eof {
            v.push(self.consume_component());
        }
        v
    }

    fn consume_rule_list(&mut self, top_level: bool) -> Vec<RawRule> {
        let mut rules = Vec::new();
        loop {
            match self.peek().clone() {
                Token::Whitespace => {
                    self.next();
                }
                Token::Eof => return rules,
                Token::Cdo | Token::Cdc if top_level => {
                    self.next();
                }
                Token::AtKeyword(_) => {
                    if let Some(r) = self.consume_at_rule() {
                        rules.push(r);
                    }
                }
                _ => {
                    if let Some(r) = self.consume_qualified_rule() {
                        rules.push(r);
                    }
                }
            }
        }
    }

    fn consume_at_rule(&mut self) -> Option<RawRule> {
        let name = match self.next() {
            Token::AtKeyword(n) => n.to_ascii_lowercase(),
            _ => return None,
        };
        let mut prelude = Vec::new();
        loop {
            match self.peek() {
                Token::Semicolon => {
                    self.next();
                    return Some(RawRule::At {
                        name,
                        prelude,
                        block: None,
                    });
                }
                Token::Eof => {
                    return Some(RawRule::At {
                        name,
                        prelude,
                        block: None,
                    })
                }
                Token::LeftBrace => {
                    self.next();
                    let block = self.consume_block_contents('{');
                    return Some(RawRule::At {
                        name,
                        prelude,
                        block: Some(block),
                    });
                }
                _ => prelude.push(self.consume_component()),
            }
        }
    }

    fn consume_qualified_rule(&mut self) -> Option<RawRule> {
        let mut prelude = Vec::new();
        loop {
            match self.peek() {
                Token::Eof => return None,
                Token::LeftBrace => {
                    self.next();
                    let block = self.consume_block_contents('{');
                    return Some(RawRule::Qualified { prelude, block });
                }
                _ => prelude.push(self.consume_component()),
            }
        }
    }

    fn consume_component(&mut self) -> ComponentValue {
        match self.next() {
            Token::LeftBrace => ComponentValue::Block {
                open: '{',
                content: self.consume_block_contents('{'),
            },
            Token::LeftBracket => ComponentValue::Block {
                open: '[',
                content: self.consume_block_contents('['),
            },
            Token::LeftParen => ComponentValue::Block {
                open: '(',
                content: self.consume_block_contents('('),
            },
            Token::Function(name) => ComponentValue::Function {
                name: name.to_ascii_lowercase(),
                args: self.consume_block_contents('('),
            },
            t => ComponentValue::Token(t),
        }
    }

    /// Consumes values up to the matching close token (which is consumed).
    fn consume_block_contents(&mut self, open: char) -> Vec<ComponentValue> {
        let mut v = Vec::new();
        loop {
            let close = match (self.peek(), open) {
                (Token::RightBrace, '{') => true,
                (Token::RightBracket, '[') => true,
                (Token::RightParen, '(') => true,
                (Token::Eof, _) => return v,
                _ => false,
            };
            if close {
                self.next();
                return v;
            }
            v.push(self.consume_component());
        }
    }
}

/// Splits block contents into declarations ("consume a list of declarations").
pub fn declarations_from(values: &[ComponentValue]) -> Vec<Declaration> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < values.len() {
        match &values[i] {
            ComponentValue::Token(Token::Whitespace) | ComponentValue::Token(Token::Semicolon) => {
                i += 1;
            }
            ComponentValue::Token(Token::Ident(name)) => {
                let start = i;
                let mut j = i + 1;
                while j < values.len()
                    && !matches!(values[j], ComponentValue::Token(Token::Semicolon))
                {
                    j += 1;
                }
                if let Some(d) = parse_one_declaration(name, &values[start + 1..j]) {
                    out.push(d);
                }
                i = j;
            }
            _ => {
                // Parse error: skip to the next semicolon.
                while i < values.len()
                    && !matches!(values[i], ComponentValue::Token(Token::Semicolon))
                {
                    i += 1;
                }
            }
        }
    }
    out
}

fn parse_one_declaration(name: &str, rest: &[ComponentValue]) -> Option<Declaration> {
    let mut k = 0;
    while k < rest.len() && rest[k].is_whitespace() {
        k += 1;
    }
    if !matches!(rest.get(k), Some(ComponentValue::Token(Token::Colon))) {
        return None;
    }
    let mut value: Vec<ComponentValue> = rest[k + 1..].to_vec();
    while value.first().is_some_and(|v| v.is_whitespace()) {
        value.remove(0);
    }
    while value.last().is_some_and(|v| v.is_whitespace()) {
        value.pop();
    }
    let mut important = false;
    // Look for "! important" at the end.
    let non_ws: Vec<usize> = value
        .iter()
        .enumerate()
        .filter(|(_, v)| !v.is_whitespace())
        .map(|(i, _)| i)
        .collect();
    if non_ws.len() >= 2 {
        let a = non_ws[non_ws.len() - 2];
        let b = non_ws[non_ws.len() - 1];
        if matches!(value[a], ComponentValue::Token(Token::Delim('!')))
            && value[b]
                .ident()
                .is_some_and(|s| s.eq_ignore_ascii_case("important"))
        {
            important = true;
            value.truncate(a);
            while value.last().is_some_and(|v| v.is_whitespace()) {
                value.pop();
            }
        }
    }
    if value.is_empty() {
        return None;
    }
    let name = if name.starts_with("--") {
        name.to_string()
    } else {
        name.to_ascii_lowercase()
    };
    Some(Declaration {
        name,
        value,
        important,
    })
}

fn interpret_rule(r: RawRule) -> Option<Rule> {
    match r {
        RawRule::Qualified { prelude, block } => {
            let selectors = parse_selector_list(&prelude)?;
            Some(Rule::Style(StyleRule {
                selectors,
                declarations: declarations_from(&block),
            }))
        }
        RawRule::At {
            name,
            prelude,
            block,
        } => match (name.as_str(), block) {
            ("media", Some(block)) => {
                let query = MediaQueryList::parse(&prelude);
                let mut toks = Vec::new();
                flatten(&block, &mut toks);
                toks.push(Token::Eof);
                let rules = Parser::new(&toks)
                    .consume_rule_list(false)
                    .into_iter()
                    .filter_map(interpret_rule)
                    .collect();
                Some(Rule::Media { query, rules })
            }
            (n, _) => Some(Rule::At(n.to_string())),
        },
    }
}

/// Turns component values back into the token stream they came from.
fn flatten(values: &[ComponentValue], out: &mut Vec<Token>) {
    for v in values {
        match v {
            ComponentValue::Token(t) => out.push(t.clone()),
            ComponentValue::Function { name, args } => {
                out.push(Token::Function(name.clone()));
                flatten(args, out);
                out.push(Token::RightParen);
            }
            ComponentValue::Block { open, content } => {
                let (o, c) = match open {
                    '{' => (Token::LeftBrace, Token::RightBrace),
                    '[' => (Token::LeftBracket, Token::RightBracket),
                    _ => (Token::LeftParen, Token::RightParen),
                };
                out.push(o);
                flatten(content, out);
                out.push(c);
            }
        }
    }
}
