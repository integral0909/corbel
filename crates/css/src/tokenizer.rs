//! CSS tokenizer following CSS Syntax Module Level 3, section 4.

/// A CSS token.
#[derive(Clone, Debug, PartialEq)]
pub enum Token {
    Ident(String),
    Function(String),
    AtKeyword(String),
    Hash { value: String, is_id: bool },
    String(String),
    BadString,
    Url(String),
    BadUrl,
    Delim(char),
    Number { value: f32, is_int: bool },
    Percentage(f32),
    Dimension { value: f32, unit: String },
    Whitespace,
    Cdo,
    Cdc,
    Colon,
    Semicolon,
    Comma,
    LeftBracket,
    RightBracket,
    LeftParen,
    RightParen,
    LeftBrace,
    RightBrace,
    Eof,
}

impl Token {
    /// Writes the token back as CSS text (used for serialising values).
    pub fn to_css(&self) -> String {
        match self {
            Token::Ident(s) => s.clone(),
            Token::Function(s) => format!("{s}("),
            Token::AtKeyword(s) => format!("@{s}"),
            Token::Hash { value, .. } => format!("#{value}"),
            Token::String(s) => format!("\"{s}\""),
            Token::BadString => "\"".into(),
            Token::Url(u) => format!("url({u})"),
            Token::BadUrl => "url()".into(),
            Token::Delim(c) => c.to_string(),
            Token::Number { value, .. } => fmt_num(*value),
            Token::Percentage(v) => format!("{}%", fmt_num(*v)),
            Token::Dimension { value, unit } => format!("{}{unit}", fmt_num(*value)),
            Token::Whitespace => " ".into(),
            Token::Cdo => "<!--".into(),
            Token::Cdc => "-->".into(),
            Token::Colon => ":".into(),
            Token::Semicolon => ";".into(),
            Token::Comma => ",".into(),
            Token::LeftBracket => "[".into(),
            Token::RightBracket => "]".into(),
            Token::LeftParen => "(".into(),
            Token::RightParen => ")".into(),
            Token::LeftBrace => "{".into(),
            Token::RightBrace => "}".into(),
            Token::Eof => String::new(),
        }
    }
}

/// Formats a number without a trailing `.0`.
pub fn fmt_num(v: f32) -> String {
    if v == v.trunc() && v.abs() < 1e9 {
        format!("{}", v as i64)
    } else {
        let s = format!("{v:.4}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

/// Turns CSS source into tokens. The returned list ends with [`Token::Eof`].
pub fn tokenize(input: &str) -> Vec<Token> {
    let mut t = Tokenizer::new(input);
    let mut out = Vec::new();
    loop {
        let tok = t.next_token();
        let eof = tok == Token::Eof;
        out.push(tok);
        if eof {
            return out;
        }
    }
}

struct Tokenizer {
    s: Vec<char>,
    pos: usize,
}

fn is_name_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_' || c as u32 >= 0x80
}

fn is_name(c: char) -> bool {
    is_name_start(c) || c.is_ascii_digit() || c == '-'
}

fn is_ws(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n')
}

impl Tokenizer {
    fn new(input: &str) -> Self {
        // Preprocess: CR, FF and CRLF become LF, NUL becomes U+FFFD.
        let mut s = Vec::with_capacity(input.len());
        let mut it = input.chars().peekable();
        while let Some(c) = it.next() {
            match c {
                '\r' => {
                    if it.peek() == Some(&'\n') {
                        it.next();
                    }
                    s.push('\n');
                }
                '\x0C' => s.push('\n'),
                '\0' => s.push('\u{FFFD}'),
                c => s.push(c),
            }
        }
        Tokenizer { s, pos: 0 }
    }

    fn peek(&self, n: usize) -> Option<char> {
        self.s.get(self.pos + n).copied()
    }

    fn valid_escape(a: Option<char>, b: Option<char>) -> bool {
        a == Some('\\') && b.is_some() && b != Some('\n')
    }

    fn starts_ident(&self, off: usize) -> bool {
        let a = self.peek(off);
        let b = self.peek(off + 1);
        let c = self.peek(off + 2);
        match a {
            Some('-') => {
                matches!(b, Some(x) if is_name_start(x) || x == '-') || Self::valid_escape(b, c)
            }
            Some(x) if is_name_start(x) => true,
            Some('\\') => Self::valid_escape(a, b),
            _ => false,
        }
    }

    fn starts_number(&self) -> bool {
        match self.peek(0) {
            Some('+') | Some('-') => match self.peek(1) {
                Some(d) if d.is_ascii_digit() => true,
                Some('.') => matches!(self.peek(2), Some(d) if d.is_ascii_digit()),
                _ => false,
            },
            Some('.') => matches!(self.peek(1), Some(d) if d.is_ascii_digit()),
            Some(d) => d.is_ascii_digit(),
            None => false,
        }
    }

    fn consume_comments(&mut self) {
        while self.peek(0) == Some('/') && self.peek(1) == Some('*') {
            self.pos += 2;
            loop {
                match self.peek(0) {
                    None => return,
                    Some('*') if self.peek(1) == Some('/') => {
                        self.pos += 2;
                        break;
                    }
                    _ => self.pos += 1,
                }
            }
        }
    }

    fn next_token(&mut self) -> Token {
        self.consume_comments();
        let Some(c) = self.peek(0) else {
            return Token::Eof;
        };
        match c {
            c if is_ws(c) => {
                while matches!(self.peek(0), Some(c) if is_ws(c)) {
                    self.pos += 1;
                }
                Token::Whitespace
            }
            '"' | '\'' => {
                self.pos += 1;
                self.consume_string(c)
            }
            '#' => {
                self.pos += 1;
                let next = self.peek(0);
                if matches!(next, Some(x) if is_name(x))
                    || Self::valid_escape(self.peek(0), self.peek(1))
                {
                    let is_id = self.starts_ident(0);
                    let value = self.consume_name();
                    Token::Hash { value, is_id }
                } else {
                    Token::Delim('#')
                }
            }
            '(' => {
                self.pos += 1;
                Token::LeftParen
            }
            ')' => {
                self.pos += 1;
                Token::RightParen
            }
            '+' | '.' => {
                if self.starts_number() {
                    self.consume_numeric()
                } else {
                    self.pos += 1;
                    Token::Delim(c)
                }
            }
            ',' => {
                self.pos += 1;
                Token::Comma
            }
            '-' => {
                if self.starts_number() {
                    self.consume_numeric()
                } else if self.peek(1) == Some('-') && self.peek(2) == Some('>') {
                    self.pos += 3;
                    Token::Cdc
                } else if self.starts_ident(0) {
                    self.consume_ident_like()
                } else {
                    self.pos += 1;
                    Token::Delim('-')
                }
            }
            ':' => {
                self.pos += 1;
                Token::Colon
            }
            ';' => {
                self.pos += 1;
                Token::Semicolon
            }
            '<' => {
                if self.peek(1) == Some('!')
                    && self.peek(2) == Some('-')
                    && self.peek(3) == Some('-')
                {
                    self.pos += 4;
                    Token::Cdo
                } else {
                    self.pos += 1;
                    Token::Delim('<')
                }
            }
            '@' => {
                self.pos += 1;
                if self.starts_ident(0) {
                    Token::AtKeyword(self.consume_name())
                } else {
                    Token::Delim('@')
                }
            }
            '[' => {
                self.pos += 1;
                Token::LeftBracket
            }
            '\\' => {
                if Self::valid_escape(self.peek(0), self.peek(1)) {
                    self.consume_ident_like()
                } else {
                    self.pos += 1;
                    Token::Delim('\\')
                }
            }
            ']' => {
                self.pos += 1;
                Token::RightBracket
            }
            '{' => {
                self.pos += 1;
                Token::LeftBrace
            }
            '}' => {
                self.pos += 1;
                Token::RightBrace
            }
            d if d.is_ascii_digit() => self.consume_numeric(),
            c if is_name_start(c) => self.consume_ident_like(),
            c => {
                self.pos += 1;
                Token::Delim(c)
            }
        }
    }

    fn consume_escape(&mut self) -> char {
        // The backslash is already consumed.
        let Some(c) = self.peek(0) else {
            return '\u{FFFD}';
        };
        if c.is_ascii_hexdigit() {
            let mut v = 0u32;
            let mut n = 0;
            while n < 6 {
                match self.peek(0) {
                    Some(h) if h.is_ascii_hexdigit() => {
                        v = v * 16 + h.to_digit(16).unwrap_or(0);
                        self.pos += 1;
                        n += 1;
                    }
                    _ => break,
                }
            }
            if matches!(self.peek(0), Some(w) if is_ws(w)) {
                self.pos += 1;
            }
            if v == 0 || (0xD800..=0xDFFF).contains(&v) || v > 0x10FFFF {
                '\u{FFFD}'
            } else {
                char::from_u32(v).unwrap_or('\u{FFFD}')
            }
        } else {
            self.pos += 1;
            c
        }
    }

    fn consume_name(&mut self) -> String {
        let mut s = String::new();
        loop {
            match self.peek(0) {
                Some(c) if is_name(c) => {
                    s.push(c);
                    self.pos += 1;
                }
                Some('\\') if Self::valid_escape(self.peek(0), self.peek(1)) => {
                    self.pos += 1;
                    s.push(self.consume_escape());
                }
                _ => return s,
            }
        }
    }

    fn consume_number(&mut self) -> (f32, bool) {
        let mut repr = String::new();
        let mut is_int = true;
        if matches!(self.peek(0), Some('+') | Some('-')) {
            repr.push(self.peek(0).unwrap_or('+'));
            self.pos += 1;
        }
        while matches!(self.peek(0), Some(d) if d.is_ascii_digit()) {
            repr.push(self.peek(0).unwrap_or('0'));
            self.pos += 1;
        }
        if self.peek(0) == Some('.') && matches!(self.peek(1), Some(d) if d.is_ascii_digit()) {
            is_int = false;
            repr.push('.');
            self.pos += 1;
            while matches!(self.peek(0), Some(d) if d.is_ascii_digit()) {
                repr.push(self.peek(0).unwrap_or('0'));
                self.pos += 1;
            }
        }
        if matches!(self.peek(0), Some('e') | Some('E')) {
            let sign = matches!(self.peek(1), Some('+') | Some('-'));
            let digit_at = if sign { 2 } else { 1 };
            if matches!(self.peek(digit_at), Some(d) if d.is_ascii_digit()) {
                is_int = false;
                repr.push('e');
                self.pos += 1;
                if sign {
                    repr.push(self.peek(0).unwrap_or('+'));
                    self.pos += 1;
                }
                while matches!(self.peek(0), Some(d) if d.is_ascii_digit()) {
                    repr.push(self.peek(0).unwrap_or('0'));
                    self.pos += 1;
                }
            }
        }
        let v: f32 = repr.parse().unwrap_or(0.0);
        (if v.is_finite() { v } else { 0.0 }, is_int)
    }

    fn consume_numeric(&mut self) -> Token {
        let (value, is_int) = self.consume_number();
        if self.starts_ident(0) {
            let unit = self.consume_name();
            Token::Dimension { value, unit }
        } else if self.peek(0) == Some('%') {
            self.pos += 1;
            Token::Percentage(value)
        } else {
            Token::Number { value, is_int }
        }
    }

    fn consume_ident_like(&mut self) -> Token {
        let name = self.consume_name();
        if name.eq_ignore_ascii_case("url") && self.peek(0) == Some('(') {
            self.pos += 1;
            while matches!(self.peek(0), Some(c) if is_ws(c))
                && matches!(self.peek(1), Some(c) if is_ws(c))
            {
                self.pos += 1;
            }
            let a = self.peek(0);
            let b = self.peek(1);
            let quoted = |c: Option<char>| matches!(c, Some('"') | Some('\''));
            if quoted(a) || (matches!(a, Some(c) if is_ws(c)) && quoted(b)) {
                Token::Function(name)
            } else {
                self.consume_url()
            }
        } else if self.peek(0) == Some('(') {
            self.pos += 1;
            Token::Function(name)
        } else {
            Token::Ident(name)
        }
    }

    fn consume_string(&mut self, quote: char) -> Token {
        let mut s = String::new();
        loop {
            match self.peek(0) {
                None => return Token::String(s),
                Some(c) if c == quote => {
                    self.pos += 1;
                    return Token::String(s);
                }
                Some('\n') => return Token::BadString,
                Some('\\') => match self.peek(1) {
                    None => self.pos += 1,
                    Some('\n') => self.pos += 2,
                    Some(_) => {
                        self.pos += 1;
                        s.push(self.consume_escape());
                    }
                },
                Some(c) => {
                    s.push(c);
                    self.pos += 1;
                }
            }
        }
    }

    fn consume_url(&mut self) -> Token {
        let mut s = String::new();
        while matches!(self.peek(0), Some(c) if is_ws(c)) {
            self.pos += 1;
        }
        loop {
            match self.peek(0) {
                None => return Token::Url(s),
                Some(')') => {
                    self.pos += 1;
                    return Token::Url(s);
                }
                Some(c) if is_ws(c) => {
                    while matches!(self.peek(0), Some(c) if is_ws(c)) {
                        self.pos += 1;
                    }
                    match self.peek(0) {
                        Some(')') => {
                            self.pos += 1;
                            return Token::Url(s);
                        }
                        None => return Token::Url(s),
                        _ => {
                            self.consume_bad_url();
                            return Token::BadUrl;
                        }
                    }
                }
                Some('"') | Some('\'') | Some('(') => {
                    self.consume_bad_url();
                    return Token::BadUrl;
                }
                Some('\\') => {
                    if Self::valid_escape(self.peek(0), self.peek(1)) {
                        self.pos += 1;
                        s.push(self.consume_escape());
                    } else {
                        self.consume_bad_url();
                        return Token::BadUrl;
                    }
                }
                Some(c) => {
                    s.push(c);
                    self.pos += 1;
                }
            }
        }
    }

    fn consume_bad_url(&mut self) {
        loop {
            match self.peek(0) {
                None => return,
                Some(')') => {
                    self.pos += 1;
                    return;
                }
                Some('\\') if Self::valid_escape(self.peek(0), self.peek(1)) => {
                    self.pos += 1;
                    self.consume_escape();
                }
                _ => self.pos += 1,
            }
        }
    }
}
