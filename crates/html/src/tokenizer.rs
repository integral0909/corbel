//! HTML tokenizer following the WHATWG tokenization state machine.
//!
//! Character references are handled by a helper function instead of the
//! separate character-reference states, which keeps the code shorter while
//! producing the same output for the cases covered by the tests.

use crate::entities;
use crate::Attribute;
use std::collections::VecDeque;

/// A start or end tag.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tag {
    pub name: String,
    pub attrs: Vec<Attribute>,
    pub self_closing: bool,
}

impl Tag {
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|a| a.name == name)
            .map(|a| a.value.as_str())
    }
}

/// A DOCTYPE token.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Doctype {
    pub name: Option<String>,
    pub public_id: Option<String>,
    pub system_id: Option<String>,
    pub force_quirks: bool,
}

/// Tokens produced by the tokenizer. Adjacent characters are merged.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Token {
    Doctype(Doctype),
    StartTag(Tag),
    EndTag(Tag),
    Comment(String),
    Characters(String),
    Eof,
}

/// Tokenizer states.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Data,
    Rcdata,
    Rawtext,
    ScriptData,
    Plaintext,
    TagOpen,
    EndTagOpen,
    TagName,
    RcdataLessThan,
    RcdataEndTagOpen,
    RcdataEndTagName,
    RawtextLessThan,
    RawtextEndTagOpen,
    RawtextEndTagName,
    ScriptDataLessThan,
    ScriptDataEndTagOpen,
    ScriptDataEndTagName,
    ScriptDataEscapeStart,
    ScriptDataEscapeStartDash,
    ScriptDataEscaped,
    ScriptDataEscapedDash,
    ScriptDataEscapedDashDash,
    ScriptDataEscapedLessThan,
    ScriptDataEscapedEndTagOpen,
    ScriptDataEscapedEndTagName,
    ScriptDataDoubleEscapeStart,
    ScriptDataDoubleEscaped,
    ScriptDataDoubleEscapedDash,
    ScriptDataDoubleEscapedDashDash,
    ScriptDataDoubleEscapedLessThan,
    ScriptDataDoubleEscapeEnd,
    BeforeAttributeName,
    AttributeName,
    AfterAttributeName,
    BeforeAttributeValue,
    AttributeValueDoubleQuoted,
    AttributeValueSingleQuoted,
    AttributeValueUnquoted,
    AfterAttributeValueQuoted,
    SelfClosingStartTag,
    BogusComment,
    MarkupDeclarationOpen,
    CommentStart,
    CommentStartDash,
    Comment,
    CommentLessThan,
    CommentLessThanBang,
    CommentLessThanBangDash,
    CommentLessThanBangDashDash,
    CommentEndDash,
    CommentEnd,
    CommentEndBang,
    Doctype,
    BeforeDoctypeName,
    DoctypeName,
    AfterDoctypeName,
    AfterDoctypePublicKeyword,
    BeforeDoctypePublicId,
    DoctypePublicIdDoubleQuoted,
    DoctypePublicIdSingleQuoted,
    AfterDoctypePublicId,
    BetweenDoctypePublicAndSystemIds,
    AfterDoctypeSystemKeyword,
    BeforeDoctypeSystemId,
    DoctypeSystemIdDoubleQuoted,
    DoctypeSystemIdSingleQuoted,
    AfterDoctypeSystemId,
    BogusDoctype,
    CdataSection,
}

/// The tokenizer. Call [`Tokenizer::next_token`] until it returns [`Token::Eof`].
pub struct Tokenizer {
    input: Vec<char>,
    pos: usize,
    state: State,
    queue: VecDeque<Token>,
    chars: String,
    tag: Tag,
    tag_is_end: bool,
    attr_name: String,
    attr_value: String,
    attr_open: bool,
    comment: String,
    doctype: Doctype,
    last_start_tag: String,
    temp: String,
    done: bool,
    /// When true, start tags such as `<title>` and `<script>` switch the
    /// tokenizer into the matching text state. The tree builder relies on it.
    pub auto_switch: bool,
    /// When true, `<![CDATA[` opens a CDATA section (used for foreign content).
    pub allow_cdata: bool,
    /// Parse errors seen so far (short descriptions).
    pub errors: Vec<&'static str>,
}

fn preprocess(input: &str) -> Vec<char> {
    let mut out = Vec::with_capacity(input.len());
    let mut it = input.chars().peekable();
    while let Some(c) = it.next() {
        if c == '\r' {
            if it.peek() == Some(&'\n') {
                it.next();
            }
            out.push('\n');
        } else {
            out.push(c);
        }
    }
    out
}

fn is_ws(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\x0C' | ' ')
}

impl Tokenizer {
    pub fn new(input: &str) -> Self {
        Tokenizer {
            input: preprocess(input),
            pos: 0,
            state: State::Data,
            queue: VecDeque::new(),
            chars: String::new(),
            tag: Tag::default(),
            tag_is_end: false,
            attr_name: String::new(),
            attr_value: String::new(),
            attr_open: false,
            comment: String::new(),
            doctype: Doctype::default(),
            last_start_tag: String::new(),
            temp: String::new(),
            done: false,
            auto_switch: true,
            allow_cdata: false,
            errors: Vec::new(),
        }
    }

    /// Sets the current state (used by the tree builder and by tests).
    pub fn set_state(&mut self, s: State) {
        self.state = s;
    }

    /// Sets the name of the last start tag (needed by RCDATA/RAWTEXT tests).
    pub fn set_last_start_tag(&mut self, name: &str) {
        self.last_start_tag = name.to_string();
    }

    /// Tokenizes the whole input.
    pub fn run(mut self) -> Vec<Token> {
        let mut out = Vec::new();
        loop {
            let t = self.next_token();
            let eof = t == Token::Eof;
            out.push(t);
            if eof {
                return out;
            }
        }
    }

    /// Returns the next token.
    pub fn next_token(&mut self) -> Token {
        loop {
            if let Some(t) = self.queue.pop_front() {
                return t;
            }
            if self.done {
                return Token::Eof;
            }
            self.step();
        }
    }

    fn err(&mut self, e: &'static str) {
        if self.errors.len() < 1000 {
            self.errors.push(e);
        }
    }

    fn next(&mut self) -> Option<char> {
        let c = self.input.get(self.pos).copied();
        self.pos += 1;
        c
    }

    fn reconsume(&mut self) {
        self.pos -= 1;
    }

    fn peek_is(&self, s: &str, ci: bool) -> bool {
        let mut i = self.pos;
        for c in s.chars() {
            match self.input.get(i) {
                Some(&d) if d == c || (ci && d.eq_ignore_ascii_case(&c)) => {}
                _ => return false,
            }
            i += 1;
        }
        true
    }

    fn emit_char(&mut self, c: char) {
        self.chars.push(c);
    }

    fn emit_str(&mut self, s: &str) {
        self.chars.push_str(s);
    }

    fn flush_chars(&mut self) {
        if !self.chars.is_empty() {
            let s = std::mem::take(&mut self.chars);
            self.queue.push_back(Token::Characters(s));
        }
    }

    fn emit(&mut self, t: Token) {
        self.flush_chars();
        self.queue.push_back(t);
    }

    fn emit_eof(&mut self) {
        self.flush_chars();
        self.done = true;
    }

    fn new_tag(&mut self, end: bool) {
        self.tag = Tag::default();
        self.tag_is_end = end;
        self.attr_open = false;
    }

    fn start_attr(&mut self) {
        self.finish_attr();
        self.attr_open = true;
    }

    fn finish_attr(&mut self) {
        if self.attr_open {
            let name = std::mem::take(&mut self.attr_name);
            let value = std::mem::take(&mut self.attr_value);
            if self.tag.attrs.iter().any(|a| a.name == name) {
                self.err("duplicate-attribute");
            } else {
                self.tag.attrs.push(Attribute { name, value });
            }
            self.attr_open = false;
        }
    }

    fn emit_tag(&mut self) {
        self.finish_attr();
        let tag = std::mem::take(&mut self.tag);
        if self.tag_is_end {
            if !tag.attrs.is_empty() {
                self.err("end-tag-with-attributes");
            }
            self.emit(Token::EndTag(tag));
        } else {
            self.last_start_tag = tag.name.clone();
            if self.auto_switch {
                match tag.name.as_str() {
                    "title" | "textarea" => self.state = State::Rcdata,
                    "style" | "xmp" | "iframe" | "noembed" | "noframes" | "template" => {
                        self.state = State::Rawtext
                    }
                    "script" => self.state = State::ScriptData,
                    "plaintext" => self.state = State::Plaintext,
                    _ => {}
                }
            }
            self.emit(Token::StartTag(tag));
        }
    }

    fn appropriate_end_tag(&self) -> bool {
        self.tag_is_end && !self.last_start_tag.is_empty() && self.tag.name == self.last_start_tag
    }

    fn emit_comment(&mut self) {
        let c = std::mem::take(&mut self.comment);
        self.emit(Token::Comment(c));
    }

    fn emit_doctype(&mut self) {
        let d = std::mem::take(&mut self.doctype);
        self.emit(Token::Doctype(d));
    }

    /// Consumes a character reference after `&`. Returns the decoded text,
    /// or `None` when nothing should be decoded (the `&` is literal).
    fn char_ref(&mut self, in_attr: bool) -> Option<String> {
        let c = self.input.get(self.pos).copied();
        match c {
            Some('#') => {
                let start = self.pos;
                self.pos += 1;
                let hex = matches!(self.input.get(self.pos), Some('x') | Some('X'));
                if hex {
                    self.pos += 1;
                }
                let digits_start = self.pos;
                let mut value: u32 = 0;
                while let Some(&d) = self.input.get(self.pos) {
                    let v = if hex { d.to_digit(16) } else { d.to_digit(10) };
                    match v {
                        Some(v) => {
                            value = value
                                .saturating_mul(if hex { 16 } else { 10 })
                                .saturating_add(v);
                            self.pos += 1;
                        }
                        None => break,
                    }
                }
                if self.pos == digits_start {
                    self.err("absence-of-digits-in-numeric-character-reference");
                    self.pos = start;
                    return None;
                }
                if self.input.get(self.pos) == Some(&';') {
                    self.pos += 1;
                } else {
                    self.err("missing-semicolon-after-character-reference");
                }
                let ch = if value == 0 || value > 0x10FFFF || (0xD800..=0xDFFF).contains(&value) {
                    self.err("bad-character-reference");
                    '\u{FFFD}'
                } else if let Some(r) = entities::c1_replacement(value) {
                    r
                } else {
                    char::from_u32(value).unwrap_or('\u{FFFD}')
                };
                Some(ch.to_string())
            }
            Some(c) if c.is_ascii_alphanumeric() => {
                let m = entities::lookup(&self.input[self.pos..]);
                match m {
                    Some(m) => {
                        if in_attr && !m.semicolon {
                            let next = self.input.get(self.pos + m.consumed).copied();
                            if matches!(next, Some(n) if n == '=' || n.is_ascii_alphanumeric()) {
                                return None;
                            }
                        }
                        if !m.semicolon {
                            self.err("missing-semicolon-after-character-reference");
                        }
                        self.pos += m.consumed;
                        Some(m.ch.to_string())
                    }
                    None => None,
                }
            }
            _ => None,
        }
    }

    fn step(&mut self) {
        use State::*;
        match self.state {
            Data => match self.next() {
                Some('&') => match self.char_ref(false) {
                    Some(s) => self.emit_str(&s),
                    None => self.emit_char('&'),
                },
                Some('<') => self.state = TagOpen,
                Some('\0') => {
                    self.err("unexpected-null-character");
                    self.emit_char('\0');
                }
                Some(c) => self.emit_char(c),
                None => self.emit_eof(),
            },
            Rcdata => match self.next() {
                Some('&') => match self.char_ref(false) {
                    Some(s) => self.emit_str(&s),
                    None => self.emit_char('&'),
                },
                Some('<') => self.state = RcdataLessThan,
                Some('\0') => self.emit_char('\u{FFFD}'),
                Some(c) => self.emit_char(c),
                None => self.emit_eof(),
            },
            Rawtext => match self.next() {
                Some('<') => self.state = RawtextLessThan,
                Some('\0') => self.emit_char('\u{FFFD}'),
                Some(c) => self.emit_char(c),
                None => self.emit_eof(),
            },
            ScriptData => match self.next() {
                Some('<') => self.state = ScriptDataLessThan,
                Some('\0') => self.emit_char('\u{FFFD}'),
                Some(c) => self.emit_char(c),
                None => self.emit_eof(),
            },
            Plaintext => match self.next() {
                Some('\0') => self.emit_char('\u{FFFD}'),
                Some(c) => self.emit_char(c),
                None => self.emit_eof(),
            },
            TagOpen => match self.next() {
                Some('!') => self.state = MarkupDeclarationOpen,
                Some('/') => self.state = EndTagOpen,
                Some(c) if c.is_ascii_alphabetic() => {
                    self.new_tag(false);
                    self.reconsume();
                    self.state = TagName;
                }
                Some('?') => {
                    self.err("unexpected-question-mark-instead-of-tag-name");
                    self.comment.clear();
                    self.reconsume();
                    self.state = BogusComment;
                }
                None => {
                    self.err("eof-before-tag-name");
                    self.emit_char('<');
                    self.emit_eof();
                }
                Some(_) => {
                    self.err("invalid-first-character-of-tag-name");
                    self.emit_char('<');
                    self.reconsume();
                    self.state = Data;
                }
            },
            EndTagOpen => match self.next() {
                Some(c) if c.is_ascii_alphabetic() => {
                    self.new_tag(true);
                    self.reconsume();
                    self.state = TagName;
                }
                Some('>') => {
                    self.err("missing-end-tag-name");
                    self.state = Data;
                }
                None => {
                    self.err("eof-before-tag-name");
                    self.emit_str("</");
                    self.emit_eof();
                }
                Some(_) => {
                    self.err("invalid-first-character-of-tag-name");
                    self.comment.clear();
                    self.reconsume();
                    self.state = BogusComment;
                }
            },
            TagName => match self.next() {
                Some(c) if is_ws(c) => self.state = BeforeAttributeName,
                Some('/') => self.state = SelfClosingStartTag,
                Some('>') => {
                    self.state = Data;
                    self.emit_tag();
                }
                Some('\0') => self.tag.name.push('\u{FFFD}'),
                Some(c) => self.tag.name.push(c.to_ascii_lowercase()),
                None => {
                    self.err("eof-in-tag");
                    self.emit_eof();
                }
            },
            RcdataLessThan => self.text_less_than(RcdataEndTagOpen, Rcdata),
            RcdataEndTagOpen => self.text_end_tag_open(RcdataEndTagName, Rcdata),
            RcdataEndTagName => self.text_end_tag_name(Rcdata),
            RawtextLessThan => self.text_less_than(RawtextEndTagOpen, Rawtext),
            RawtextEndTagOpen => self.text_end_tag_open(RawtextEndTagName, Rawtext),
            RawtextEndTagName => self.text_end_tag_name(Rawtext),
            ScriptDataLessThan => match self.next() {
                Some('/') => {
                    self.temp.clear();
                    self.state = ScriptDataEndTagOpen;
                }
                Some('!') => {
                    self.state = ScriptDataEscapeStart;
                    self.emit_str("<!");
                }
                c => {
                    self.emit_char('<');
                    if c.is_some() {
                        self.reconsume();
                    }
                    self.state = ScriptData;
                }
            },
            ScriptDataEndTagOpen => self.text_end_tag_open(ScriptDataEndTagName, ScriptData),
            ScriptDataEndTagName => self.text_end_tag_name(ScriptData),
            ScriptDataEscapeStart => match self.next() {
                Some('-') => {
                    self.state = ScriptDataEscapeStartDash;
                    self.emit_char('-');
                }
                c => {
                    if c.is_some() {
                        self.reconsume();
                    }
                    self.state = ScriptData;
                }
            },
            ScriptDataEscapeStartDash => match self.next() {
                Some('-') => {
                    self.state = ScriptDataEscapedDashDash;
                    self.emit_char('-');
                }
                c => {
                    if c.is_some() {
                        self.reconsume();
                    }
                    self.state = ScriptData;
                }
            },
            ScriptDataEscaped => match self.next() {
                Some('-') => {
                    self.state = ScriptDataEscapedDash;
                    self.emit_char('-');
                }
                Some('<') => self.state = ScriptDataEscapedLessThan,
                Some('\0') => self.emit_char('\u{FFFD}'),
                Some(c) => self.emit_char(c),
                None => {
                    self.err("eof-in-script-html-comment-like-text");
                    self.emit_eof();
                }
            },
            ScriptDataEscapedDash => match self.next() {
                Some('-') => {
                    self.state = ScriptDataEscapedDashDash;
                    self.emit_char('-');
                }
                Some('<') => self.state = ScriptDataEscapedLessThan,
                Some('\0') => {
                    self.state = ScriptDataEscaped;
                    self.emit_char('\u{FFFD}');
                }
                Some(c) => {
                    self.state = ScriptDataEscaped;
                    self.emit_char(c);
                }
                None => {
                    self.err("eof-in-script-html-comment-like-text");
                    self.emit_eof();
                }
            },
            ScriptDataEscapedDashDash => match self.next() {
                Some('-') => self.emit_char('-'),
                Some('<') => self.state = ScriptDataEscapedLessThan,
                Some('>') => {
                    self.state = ScriptData;
                    self.emit_char('>');
                }
                Some('\0') => {
                    self.state = ScriptDataEscaped;
                    self.emit_char('\u{FFFD}');
                }
                Some(c) => {
                    self.state = ScriptDataEscaped;
                    self.emit_char(c);
                }
                None => {
                    self.err("eof-in-script-html-comment-like-text");
                    self.emit_eof();
                }
            },
            ScriptDataEscapedLessThan => match self.next() {
                Some('/') => {
                    self.temp.clear();
                    self.state = ScriptDataEscapedEndTagOpen;
                }
                Some(c) if c.is_ascii_alphabetic() => {
                    self.temp.clear();
                    self.emit_char('<');
                    self.reconsume();
                    self.state = ScriptDataDoubleEscapeStart;
                }
                c => {
                    self.emit_char('<');
                    if c.is_some() {
                        self.reconsume();
                    }
                    self.state = ScriptDataEscaped;
                }
            },
            ScriptDataEscapedEndTagOpen => {
                self.text_end_tag_open(ScriptDataEscapedEndTagName, ScriptDataEscaped)
            }
            ScriptDataEscapedEndTagName => self.text_end_tag_name(ScriptDataEscaped),
            ScriptDataDoubleEscapeStart => match self.next() {
                Some(c) if is_ws(c) || c == '/' || c == '>' => {
                    self.state = if self.temp == "script" {
                        ScriptDataDoubleEscaped
                    } else {
                        ScriptDataEscaped
                    };
                    self.emit_char(c);
                }
                Some(c) if c.is_ascii_alphabetic() => {
                    self.temp.push(c.to_ascii_lowercase());
                    self.emit_char(c);
                }
                c => {
                    if c.is_some() {
                        self.reconsume();
                    }
                    self.state = ScriptDataEscaped;
                }
            },
            ScriptDataDoubleEscaped => match self.next() {
                Some('-') => {
                    self.state = ScriptDataDoubleEscapedDash;
                    self.emit_char('-');
                }
                Some('<') => {
                    self.state = ScriptDataDoubleEscapedLessThan;
                    self.emit_char('<');
                }
                Some('\0') => self.emit_char('\u{FFFD}'),
                Some(c) => self.emit_char(c),
                None => {
                    self.err("eof-in-script-html-comment-like-text");
                    self.emit_eof();
                }
            },
            ScriptDataDoubleEscapedDash => match self.next() {
                Some('-') => {
                    self.state = ScriptDataDoubleEscapedDashDash;
                    self.emit_char('-');
                }
                Some('<') => {
                    self.state = ScriptDataDoubleEscapedLessThan;
                    self.emit_char('<');
                }
                Some('\0') => {
                    self.state = ScriptDataDoubleEscaped;
                    self.emit_char('\u{FFFD}');
                }
                Some(c) => {
                    self.state = ScriptDataDoubleEscaped;
                    self.emit_char(c);
                }
                None => {
                    self.err("eof-in-script-html-comment-like-text");
                    self.emit_eof();
                }
            },
            ScriptDataDoubleEscapedDashDash => match self.next() {
                Some('-') => self.emit_char('-'),
                Some('<') => {
                    self.state = ScriptDataDoubleEscapedLessThan;
                    self.emit_char('<');
                }
                Some('>') => {
                    self.state = ScriptData;
                    self.emit_char('>');
                }
                Some('\0') => {
                    self.state = ScriptDataDoubleEscaped;
                    self.emit_char('\u{FFFD}');
                }
                Some(c) => {
                    self.state = ScriptDataDoubleEscaped;
                    self.emit_char(c);
                }
                None => {
                    self.err("eof-in-script-html-comment-like-text");
                    self.emit_eof();
                }
            },
            ScriptDataDoubleEscapedLessThan => match self.next() {
                Some('/') => {
                    self.temp.clear();
                    self.state = ScriptDataDoubleEscapeEnd;
                    self.emit_char('/');
                }
                c => {
                    if c.is_some() {
                        self.reconsume();
                    }
                    self.state = ScriptDataDoubleEscaped;
                }
            },
            ScriptDataDoubleEscapeEnd => match self.next() {
                Some(c) if is_ws(c) || c == '/' || c == '>' => {
                    self.state = if self.temp == "script" {
                        ScriptDataEscaped
                    } else {
                        ScriptDataDoubleEscaped
                    };
                    self.emit_char(c);
                }
                Some(c) if c.is_ascii_alphabetic() => {
                    self.temp.push(c.to_ascii_lowercase());
                    self.emit_char(c);
                }
                c => {
                    if c.is_some() {
                        self.reconsume();
                    }
                    self.state = ScriptDataDoubleEscaped;
                }
            },
            BeforeAttributeName => match self.next() {
                Some(c) if is_ws(c) => {}
                Some('/') | Some('>') | None => {
                    if self.pos <= self.input.len() {
                        self.reconsume();
                    }
                    self.state = AfterAttributeName;
                }
                Some('=') => {
                    self.err("unexpected-equals-sign-before-attribute-name");
                    self.start_attr();
                    self.attr_name.push('=');
                    self.state = AttributeName;
                }
                Some(_) => {
                    self.start_attr();
                    self.reconsume();
                    self.state = AttributeName;
                }
            },
            AttributeName => match self.next() {
                Some(c) if is_ws(c) || c == '/' || c == '>' => {
                    self.reconsume();
                    self.state = AfterAttributeName;
                }
                None => {
                    self.reconsume();
                    self.state = AfterAttributeName;
                }
                Some('=') => self.state = BeforeAttributeValue,
                Some('\0') => self.attr_name.push('\u{FFFD}'),
                Some(c) => {
                    if matches!(c, '"' | '\'' | '<') {
                        self.err("unexpected-character-in-attribute-name");
                    }
                    self.attr_name.push(c.to_ascii_lowercase());
                }
            },
            AfterAttributeName => match self.next() {
                Some(c) if is_ws(c) => {}
                Some('/') => self.state = SelfClosingStartTag,
                Some('=') => self.state = BeforeAttributeValue,
                Some('>') => {
                    self.state = Data;
                    self.emit_tag();
                }
                None => {
                    self.err("eof-in-tag");
                    self.emit_eof();
                }
                Some(_) => {
                    self.start_attr();
                    self.reconsume();
                    self.state = AttributeName;
                }
            },
            BeforeAttributeValue => match self.next() {
                Some(c) if is_ws(c) => {}
                Some('"') => self.state = AttributeValueDoubleQuoted,
                Some('\'') => self.state = AttributeValueSingleQuoted,
                Some('>') => {
                    self.err("missing-attribute-value");
                    self.state = Data;
                    self.emit_tag();
                }
                c => {
                    if c.is_some() || self.pos > self.input.len() {
                        self.reconsume();
                    }
                    self.state = AttributeValueUnquoted;
                }
            },
            AttributeValueDoubleQuoted => self.quoted_value('"'),
            AttributeValueSingleQuoted => self.quoted_value('\''),
            AttributeValueUnquoted => match self.next() {
                Some(c) if is_ws(c) => self.state = BeforeAttributeName,
                Some('&') => match self.char_ref(true) {
                    Some(s) => self.attr_value.push_str(&s),
                    None => self.attr_value.push('&'),
                },
                Some('>') => {
                    self.state = Data;
                    self.emit_tag();
                }
                Some('\0') => self.attr_value.push('\u{FFFD}'),
                Some(c) => {
                    if matches!(c, '"' | '\'' | '<' | '=' | '`') {
                        self.err("unexpected-character-in-unquoted-attribute-value");
                    }
                    self.attr_value.push(c);
                }
                None => {
                    self.err("eof-in-tag");
                    self.emit_eof();
                }
            },
            AfterAttributeValueQuoted => match self.next() {
                Some(c) if is_ws(c) => self.state = BeforeAttributeName,
                Some('/') => self.state = SelfClosingStartTag,
                Some('>') => {
                    self.state = Data;
                    self.emit_tag();
                }
                None => {
                    self.err("eof-in-tag");
                    self.emit_eof();
                }
                Some(_) => {
                    self.err("missing-whitespace-between-attributes");
                    self.reconsume();
                    self.state = BeforeAttributeName;
                }
            },
            SelfClosingStartTag => match self.next() {
                Some('>') => {
                    self.tag.self_closing = true;
                    self.state = Data;
                    self.emit_tag();
                }
                None => {
                    self.err("eof-in-tag");
                    self.emit_eof();
                }
                Some(_) => {
                    self.err("unexpected-solidus-in-tag");
                    self.reconsume();
                    self.state = BeforeAttributeName;
                }
            },
            BogusComment => match self.next() {
                Some('>') => {
                    self.state = Data;
                    self.emit_comment();
                }
                None => {
                    self.emit_comment();
                    self.emit_eof();
                }
                Some('\0') => self.comment.push('\u{FFFD}'),
                Some(c) => self.comment.push(c),
            },
            MarkupDeclarationOpen => {
                if self.peek_is("--", false) {
                    self.pos += 2;
                    self.comment.clear();
                    self.state = CommentStart;
                } else if self.peek_is("doctype", true) {
                    self.pos += 7;
                    self.state = Doctype;
                } else if self.peek_is("[CDATA[", false) {
                    self.pos += 7;
                    if self.allow_cdata {
                        self.state = CdataSection;
                    } else {
                        self.err("cdata-in-html-content");
                        self.comment = "[CDATA[".to_string();
                        self.state = BogusComment;
                    }
                } else {
                    self.err("incorrectly-opened-comment");
                    self.comment.clear();
                    self.state = BogusComment;
                }
            }
            CommentStart => match self.next() {
                Some('-') => self.state = CommentStartDash,
                Some('>') => {
                    self.err("abrupt-closing-of-empty-comment");
                    self.state = Data;
                    self.emit_comment();
                }
                c => {
                    if c.is_some() || self.pos > self.input.len() {
                        self.reconsume();
                    }
                    self.state = Comment;
                }
            },
            CommentStartDash => match self.next() {
                Some('-') => self.state = CommentEnd,
                Some('>') => {
                    self.err("abrupt-closing-of-empty-comment");
                    self.state = Data;
                    self.emit_comment();
                }
                None => {
                    self.err("eof-in-comment");
                    self.emit_comment();
                    self.emit_eof();
                }
                Some(_) => {
                    self.comment.push('-');
                    self.reconsume();
                    self.state = Comment;
                }
            },
            Comment => match self.next() {
                Some('<') => {
                    self.comment.push('<');
                    self.state = CommentLessThan;
                }
                Some('-') => self.state = CommentEndDash,
                Some('\0') => self.comment.push('\u{FFFD}'),
                Some(c) => self.comment.push(c),
                None => {
                    self.err("eof-in-comment");
                    self.emit_comment();
                    self.emit_eof();
                }
            },
            CommentLessThan => match self.next() {
                Some('!') => {
                    self.comment.push('!');
                    self.state = CommentLessThanBang;
                }
                Some('<') => self.comment.push('<'),
                c => {
                    if c.is_some() || self.pos > self.input.len() {
                        self.reconsume();
                    }
                    self.state = Comment;
                }
            },
            CommentLessThanBang => match self.next() {
                Some('-') => self.state = CommentLessThanBangDash,
                _ => {
                    self.reconsume();
                    self.state = Comment;
                }
            },
            CommentLessThanBangDash => match self.next() {
                Some('-') => self.state = CommentLessThanBangDashDash,
                _ => {
                    self.reconsume();
                    self.state = CommentEndDash;
                }
            },
            CommentLessThanBangDashDash => {
                match self.next() {
                    Some('>') | None => {}
                    Some(_) => self.err("nested-comment"),
                }
                self.reconsume();
                self.state = CommentEnd;
            }
            CommentEndDash => match self.next() {
                Some('-') => self.state = CommentEnd,
                None => {
                    self.err("eof-in-comment");
                    self.emit_comment();
                    self.emit_eof();
                }
                Some(_) => {
                    self.comment.push('-');
                    self.reconsume();
                    self.state = Comment;
                }
            },
            CommentEnd => match self.next() {
                Some('>') => {
                    self.state = Data;
                    self.emit_comment();
                }
                Some('!') => self.state = CommentEndBang,
                Some('-') => self.comment.push('-'),
                None => {
                    self.err("eof-in-comment");
                    self.emit_comment();
                    self.emit_eof();
                }
                Some(_) => {
                    self.comment.push_str("--");
                    self.reconsume();
                    self.state = Comment;
                }
            },
            CommentEndBang => match self.next() {
                Some('-') => {
                    self.comment.push_str("--!");
                    self.state = CommentEndDash;
                }
                Some('>') => {
                    self.err("incorrectly-closed-comment");
                    self.state = Data;
                    self.emit_comment();
                }
                None => {
                    self.err("eof-in-comment");
                    self.emit_comment();
                    self.emit_eof();
                }
                Some(_) => {
                    self.comment.push_str("--!");
                    self.reconsume();
                    self.state = Comment;
                }
            },
            Doctype => match self.next() {
                Some(c) if is_ws(c) => self.state = BeforeDoctypeName,
                Some('>') => {
                    self.reconsume();
                    self.state = BeforeDoctypeName;
                }
                None => {
                    self.err("eof-in-doctype");
                    self.doctype = Default::default();
                    self.doctype.force_quirks = true;
                    self.emit_doctype();
                    self.emit_eof();
                }
                Some(_) => {
                    self.err("missing-whitespace-before-doctype-name");
                    self.reconsume();
                    self.state = BeforeDoctypeName;
                }
            },
            BeforeDoctypeName => match self.next() {
                Some(c) if is_ws(c) => {}
                Some('>') => {
                    self.err("missing-doctype-name");
                    self.doctype = Default::default();
                    self.doctype.force_quirks = true;
                    self.state = Data;
                    self.emit_doctype();
                }
                None => {
                    self.err("eof-in-doctype");
                    self.doctype = Default::default();
                    self.doctype.force_quirks = true;
                    self.emit_doctype();
                    self.emit_eof();
                }
                Some(c) => {
                    self.doctype = Default::default();
                    let c = if c == '\0' {
                        '\u{FFFD}'
                    } else {
                        c.to_ascii_lowercase()
                    };
                    self.doctype.name = Some(c.to_string());
                    self.state = DoctypeName;
                }
            },
            DoctypeName => match self.next() {
                Some(c) if is_ws(c) => self.state = AfterDoctypeName,
                Some('>') => {
                    self.state = Data;
                    self.emit_doctype();
                }
                None => {
                    self.err("eof-in-doctype");
                    self.doctype.force_quirks = true;
                    self.emit_doctype();
                    self.emit_eof();
                }
                Some(c) => {
                    let c = if c == '\0' {
                        '\u{FFFD}'
                    } else {
                        c.to_ascii_lowercase()
                    };
                    self.doctype.name.get_or_insert_with(String::new).push(c);
                }
            },
            AfterDoctypeName => {
                if self.pos < self.input.len() && is_ws(self.input[self.pos]) {
                    self.pos += 1;
                } else if self.peek_is(">", false) {
                    self.pos += 1;
                    self.state = Data;
                    self.emit_doctype();
                } else if self.pos >= self.input.len() {
                    self.err("eof-in-doctype");
                    self.doctype.force_quirks = true;
                    self.emit_doctype();
                    self.emit_eof();
                } else if self.peek_is("public", true) {
                    self.pos += 6;
                    self.state = AfterDoctypePublicKeyword;
                } else if self.peek_is("system", true) {
                    self.pos += 6;
                    self.state = AfterDoctypeSystemKeyword;
                } else {
                    self.err("invalid-character-sequence-after-doctype-name");
                    self.doctype.force_quirks = true;
                    self.state = BogusDoctype;
                }
            }
            AfterDoctypePublicKeyword | BeforeDoctypePublicId => {
                let after_kw = self.state == AfterDoctypePublicKeyword;
                match self.next() {
                    Some(c) if is_ws(c) => {
                        if after_kw {
                            self.state = BeforeDoctypePublicId;
                        }
                    }
                    Some(q @ ('"' | '\'')) => {
                        if after_kw {
                            self.err("missing-whitespace-after-doctype-public-keyword");
                        }
                        self.doctype.public_id = Some(String::new());
                        self.state = if q == '"' {
                            DoctypePublicIdDoubleQuoted
                        } else {
                            DoctypePublicIdSingleQuoted
                        };
                    }
                    Some('>') => {
                        self.err("missing-doctype-public-identifier");
                        self.doctype.force_quirks = true;
                        self.state = Data;
                        self.emit_doctype();
                    }
                    None => {
                        self.err("eof-in-doctype");
                        self.doctype.force_quirks = true;
                        self.emit_doctype();
                        self.emit_eof();
                    }
                    Some(_) => {
                        self.err("missing-quote-before-doctype-public-identifier");
                        self.doctype.force_quirks = true;
                        self.reconsume();
                        self.state = BogusDoctype;
                    }
                }
            }
            DoctypePublicIdDoubleQuoted | DoctypePublicIdSingleQuoted => {
                let q = if self.state == DoctypePublicIdDoubleQuoted {
                    '"'
                } else {
                    '\''
                };
                match self.next() {
                    Some(c) if c == q => self.state = AfterDoctypePublicId,
                    Some('\0') => self.push_public('\u{FFFD}'),
                    Some('>') => {
                        self.err("abrupt-doctype-public-identifier");
                        self.doctype.force_quirks = true;
                        self.state = Data;
                        self.emit_doctype();
                    }
                    Some(c) => self.push_public(c),
                    None => {
                        self.err("eof-in-doctype");
                        self.doctype.force_quirks = true;
                        self.emit_doctype();
                        self.emit_eof();
                    }
                }
            }
            AfterDoctypePublicId | BetweenDoctypePublicAndSystemIds => {
                let after = self.state == AfterDoctypePublicId;
                match self.next() {
                    Some(c) if is_ws(c) => {
                        if after {
                            self.state = BetweenDoctypePublicAndSystemIds;
                        }
                    }
                    Some('>') => {
                        self.state = Data;
                        self.emit_doctype();
                    }
                    Some(q @ ('"' | '\'')) => {
                        if after {
                            self.err(
                                "missing-whitespace-between-doctype-public-and-system-identifiers",
                            );
                        }
                        self.doctype.system_id = Some(String::new());
                        self.state = if q == '"' {
                            DoctypeSystemIdDoubleQuoted
                        } else {
                            DoctypeSystemIdSingleQuoted
                        };
                    }
                    None => {
                        self.err("eof-in-doctype");
                        self.doctype.force_quirks = true;
                        self.emit_doctype();
                        self.emit_eof();
                    }
                    Some(_) => {
                        self.err("missing-quote-before-doctype-system-identifier");
                        self.doctype.force_quirks = true;
                        self.reconsume();
                        self.state = BogusDoctype;
                    }
                }
            }
            AfterDoctypeSystemKeyword | BeforeDoctypeSystemId => {
                let after_kw = self.state == AfterDoctypeSystemKeyword;
                match self.next() {
                    Some(c) if is_ws(c) => {
                        if after_kw {
                            self.state = BeforeDoctypeSystemId;
                        }
                    }
                    Some(q @ ('"' | '\'')) => {
                        if after_kw {
                            self.err("missing-whitespace-after-doctype-system-keyword");
                        }
                        self.doctype.system_id = Some(String::new());
                        self.state = if q == '"' {
                            DoctypeSystemIdDoubleQuoted
                        } else {
                            DoctypeSystemIdSingleQuoted
                        };
                    }
                    Some('>') => {
                        self.err("missing-doctype-system-identifier");
                        self.doctype.force_quirks = true;
                        self.state = Data;
                        self.emit_doctype();
                    }
                    None => {
                        self.err("eof-in-doctype");
                        self.doctype.force_quirks = true;
                        self.emit_doctype();
                        self.emit_eof();
                    }
                    Some(_) => {
                        self.err("missing-quote-before-doctype-system-identifier");
                        self.doctype.force_quirks = true;
                        self.reconsume();
                        self.state = BogusDoctype;
                    }
                }
            }
            DoctypeSystemIdDoubleQuoted | DoctypeSystemIdSingleQuoted => {
                let q = if self.state == DoctypeSystemIdDoubleQuoted {
                    '"'
                } else {
                    '\''
                };
                match self.next() {
                    Some(c) if c == q => self.state = AfterDoctypeSystemId,
                    Some('\0') => self.push_system('\u{FFFD}'),
                    Some('>') => {
                        self.err("abrupt-doctype-system-identifier");
                        self.doctype.force_quirks = true;
                        self.state = Data;
                        self.emit_doctype();
                    }
                    Some(c) => self.push_system(c),
                    None => {
                        self.err("eof-in-doctype");
                        self.doctype.force_quirks = true;
                        self.emit_doctype();
                        self.emit_eof();
                    }
                }
            }
            AfterDoctypeSystemId => match self.next() {
                Some(c) if is_ws(c) => {}
                Some('>') => {
                    self.state = Data;
                    self.emit_doctype();
                }
                None => {
                    self.err("eof-in-doctype");
                    self.doctype.force_quirks = true;
                    self.emit_doctype();
                    self.emit_eof();
                }
                Some(_) => {
                    self.err("unexpected-character-after-doctype-system-identifier");
                    self.reconsume();
                    self.state = BogusDoctype;
                }
            },
            BogusDoctype => match self.next() {
                Some('>') => {
                    self.state = Data;
                    self.emit_doctype();
                }
                None => {
                    self.emit_doctype();
                    self.emit_eof();
                }
                Some(_) => {}
            },
            CdataSection => {
                if self.peek_is("]]>", false) {
                    self.pos += 3;
                    self.state = Data;
                } else {
                    match self.next() {
                        Some(c) => self.emit_char(c),
                        None => {
                            self.err("eof-in-cdata");
                            self.emit_eof();
                        }
                    }
                }
            }
        }
    }

    fn push_public(&mut self, c: char) {
        self.doctype
            .public_id
            .get_or_insert_with(String::new)
            .push(c);
    }

    fn push_system(&mut self, c: char) {
        self.doctype
            .system_id
            .get_or_insert_with(String::new)
            .push(c);
    }

    fn quoted_value(&mut self, q: char) {
        match self.next() {
            Some(c) if c == q => self.state = State::AfterAttributeValueQuoted,
            Some('&') => match self.char_ref(true) {
                Some(s) => self.attr_value.push_str(&s),
                None => self.attr_value.push('&'),
            },
            Some('\0') => self.attr_value.push('\u{FFFD}'),
            Some(c) => self.attr_value.push(c),
            None => {
                self.err("eof-in-tag");
                self.emit_eof();
            }
        }
    }

    fn text_less_than(&mut self, end_open: State, back: State) {
        match self.next() {
            Some('/') => {
                self.temp.clear();
                self.state = end_open;
            }
            c => {
                self.emit_char('<');
                if c.is_some() {
                    self.reconsume();
                }
                self.state = back;
            }
        }
    }

    fn text_end_tag_open(&mut self, name_state: State, back: State) {
        match self.next() {
            Some(c) if c.is_ascii_alphabetic() => {
                self.new_tag(true);
                self.reconsume();
                self.state = name_state;
            }
            c => {
                self.emit_str("</");
                if c.is_some() {
                    self.reconsume();
                }
                self.state = back;
            }
        }
    }

    fn text_end_tag_name(&mut self, back: State) {
        let c = self.next();
        match c {
            Some(c) if is_ws(c) && self.appropriate_end_tag() => {
                self.state = State::BeforeAttributeName;
                return;
            }
            Some('/') if self.appropriate_end_tag() => {
                self.state = State::SelfClosingStartTag;
                return;
            }
            Some('>') if self.appropriate_end_tag() => {
                self.state = State::Data;
                self.emit_tag();
                return;
            }
            Some(c) if c.is_ascii_alphabetic() => {
                self.tag.name.push(c.to_ascii_lowercase());
                self.temp.push(c);
                return;
            }
            _ => {}
        }
        let mut s = String::from("</");
        s.push_str(&self.temp);
        self.emit_str(&s);
        if c.is_some() {
            self.reconsume();
        }
        self.state = back;
    }
}
