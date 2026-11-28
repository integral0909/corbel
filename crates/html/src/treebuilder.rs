//! Tree construction.
//!
//! Implements the common insertion modes of the WHATWG tree construction
//! algorithm: implied `html`/`head`/`body`, implied end tags, the list of
//! active formatting elements with the adoption agency algorithm, table modes
//! with foster parenting, and a simplified `select` mode. Templates, frames
//! and foreign content (SVG and MathML) are only handled roughly.

use crate::dom::{Attribute, Document, NodeData, NodeId, QuirksMode};
use crate::tokenizer::{Doctype, State, Tag, Token, Tokenizer};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Initial,
    BeforeHtml,
    BeforeHead,
    InHead,
    InHeadNoscript,
    AfterHead,
    InBody,
    Text,
    InTable,
    InTableText,
    InCaption,
    InColumnGroup,
    InTableBody,
    InRow,
    InCell,
    InSelect,
    InSelectInTable,
    AfterBody,
    InFrameset,
    AfterFrameset,
    AfterAfterBody,
    AfterAfterFrameset,
}

#[derive(Clone, Debug)]
enum Fmt {
    Marker,
    Element(NodeId, Tag),
}

const SPECIAL: &[&str] = &[
    "address",
    "applet",
    "area",
    "article",
    "aside",
    "base",
    "basefont",
    "bgsound",
    "blockquote",
    "body",
    "br",
    "button",
    "caption",
    "center",
    "col",
    "colgroup",
    "dd",
    "details",
    "dir",
    "div",
    "dl",
    "dt",
    "embed",
    "fieldset",
    "figcaption",
    "figure",
    "footer",
    "form",
    "frame",
    "frameset",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "head",
    "header",
    "hgroup",
    "hr",
    "html",
    "iframe",
    "img",
    "input",
    "keygen",
    "li",
    "link",
    "listing",
    "main",
    "marquee",
    "menu",
    "meta",
    "nav",
    "noembed",
    "noframes",
    "noscript",
    "object",
    "ol",
    "p",
    "param",
    "plaintext",
    "pre",
    "script",
    "search",
    "section",
    "select",
    "source",
    "style",
    "summary",
    "table",
    "tbody",
    "td",
    "template",
    "textarea",
    "tfoot",
    "th",
    "thead",
    "title",
    "tr",
    "track",
    "ul",
    "wbr",
    "xmp",
];

const IMPLIED_END: &[&str] = &[
    "dd", "dt", "li", "optgroup", "option", "p", "rb", "rp", "rt", "rtc",
];

const FORMATTING: &[&str] = &[
    "a", "b", "big", "code", "em", "font", "i", "nobr", "s", "small", "strike", "strong", "tt", "u",
];

const HEADINGS: &[&str] = &["h1", "h2", "h3", "h4", "h5", "h6"];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Scope {
    Default,
    ListItem,
    Button,
    Table,
    Select,
}

fn is_ws_str(s: &str) -> bool {
    s.chars().all(|c| matches!(c, '\t' | '\n' | '\x0C' | ' '))
}

fn split_leading_ws(s: &str) -> (&str, &str) {
    let idx = s
        .find(|c: char| !matches!(c, '\t' | '\n' | '\x0C' | ' '))
        .unwrap_or(s.len());
    s.split_at(idx)
}

/// Parses an HTML document.
pub fn parse(input: &str) -> Document {
    TreeBuilder::new().run(input)
}

/// The tree builder state.
pub struct TreeBuilder {
    doc: Document,
    mode: Mode,
    original_mode: Mode,
    open: Vec<NodeId>,
    fmt: Vec<Fmt>,
    head: Option<NodeId>,
    form: Option<NodeId>,
    frameset_ok: bool,
    foster: bool,
    ignore_lf: bool,
    pending_table_text: Vec<String>,
    switch_to: Option<State>,
    /// Parse errors found by the tree builder.
    pub errors: Vec<String>,
}

impl Default for TreeBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl TreeBuilder {
    pub fn new() -> Self {
        TreeBuilder {
            doc: Document::new(),
            mode: Mode::Initial,
            original_mode: Mode::Initial,
            open: Vec::new(),
            fmt: Vec::new(),
            head: None,
            form: None,
            frameset_ok: true,
            foster: false,
            ignore_lf: false,
            pending_table_text: Vec::new(),
            switch_to: None,
            errors: Vec::new(),
        }
    }

    /// Runs the tokenizer and builds the document.
    pub fn run(mut self, input: &str) -> Document {
        let mut tok = Tokenizer::new(input);
        // The tree builder decides about text states itself.
        tok.auto_switch = false;
        loop {
            let t = tok.next_token();
            let eof = t == Token::Eof;
            self.process(t);
            if let Some(s) = self.switch_to.take() {
                tok.set_state(s);
            }
            let in_foreign = self
                .open
                .last()
                .and_then(|&n| self.doc.tag_name(n))
                .is_some_and(|n| n == "svg" || n == "math");
            tok.allow_cdata = in_foreign;
            if eof {
                break;
            }
        }
        self.doc
    }

    fn error(&mut self, msg: &str) {
        if self.errors.len() < 1000 {
            self.errors.push(msg.to_string());
        }
    }

    fn current(&self) -> Option<NodeId> {
        self.open.last().copied()
    }

    fn current_name(&self) -> &str {
        self.current()
            .and_then(|n| self.doc.tag_name(n))
            .unwrap_or("")
    }

    fn name_of(&self, n: NodeId) -> &str {
        self.doc.tag_name(n).unwrap_or("")
    }

    fn is_special(&self, n: NodeId) -> bool {
        SPECIAL.contains(&self.name_of(n))
    }

    fn in_scope_of(&self, names: &[&str], scope: Scope) -> bool {
        for &n in self.open.iter().rev() {
            let name = self.name_of(n);
            if names.contains(&name) {
                return true;
            }
            let boundary = match scope {
                Scope::Default => matches!(
                    name,
                    "applet"
                        | "caption"
                        | "html"
                        | "table"
                        | "td"
                        | "th"
                        | "marquee"
                        | "object"
                        | "template"
                        | "svg"
                        | "math"
                ),
                Scope::ListItem => matches!(
                    name,
                    "applet"
                        | "caption"
                        | "html"
                        | "table"
                        | "td"
                        | "th"
                        | "marquee"
                        | "object"
                        | "template"
                        | "svg"
                        | "math"
                        | "ol"
                        | "ul"
                ),
                Scope::Button => matches!(
                    name,
                    "applet"
                        | "caption"
                        | "html"
                        | "table"
                        | "td"
                        | "th"
                        | "marquee"
                        | "object"
                        | "template"
                        | "svg"
                        | "math"
                        | "button"
                ),
                Scope::Table => matches!(name, "html" | "table" | "template"),
                Scope::Select => !matches!(name, "optgroup" | "option"),
            };
            if boundary {
                return false;
            }
        }
        false
    }

    fn in_scope(&self, name: &str) -> bool {
        self.in_scope_of(&[name], Scope::Default)
    }

    fn element_in_scope(&self, node: NodeId) -> bool {
        for &n in self.open.iter().rev() {
            if n == node {
                return true;
            }
            if matches!(
                self.name_of(n),
                "applet"
                    | "caption"
                    | "html"
                    | "table"
                    | "td"
                    | "th"
                    | "marquee"
                    | "object"
                    | "template"
            ) {
                return false;
            }
        }
        false
    }

    fn pop(&mut self) -> Option<NodeId> {
        self.open.pop()
    }

    fn pop_until(&mut self, names: &[&str]) {
        while let Some(n) = self.pop() {
            if names.contains(&self.name_of(n)) {
                break;
            }
        }
    }

    fn generate_implied_end_tags(&mut self, except: Option<&str>) {
        loop {
            let name = self.current_name().to_string();
            if IMPLIED_END.contains(&name.as_str()) && Some(name.as_str()) != except {
                self.pop();
            } else {
                break;
            }
        }
    }

    fn close_p_if_in_button_scope(&mut self) {
        if self.in_scope_of(&["p"], Scope::Button) {
            self.close_p();
        }
    }

    fn close_p(&mut self) {
        self.generate_implied_end_tags(Some("p"));
        if self.current_name() != "p" {
            self.error("unexpected-open-element-while-closing-p");
        }
        self.pop_until(&["p"]);
    }

    /// Where a new node should be inserted, taking foster parenting into account.
    /// Returns (parent, insert-before).
    fn insertion_place(&self, target: Option<NodeId>) -> (NodeId, Option<NodeId>) {
        let target = target.or(self.current()).unwrap_or(self.doc.root());
        if self.foster
            && matches!(
                self.name_of(target),
                "table" | "tbody" | "tfoot" | "thead" | "tr"
            )
        {
            if let Some(pos) = self.open.iter().rposition(|&n| self.name_of(n) == "table") {
                let table = self.open[pos];
                if let Some(parent) = self.doc.parent(table) {
                    return (parent, Some(table));
                }
                if pos > 0 {
                    return (self.open[pos - 1], None);
                }
            }
            return (self.open[0], None);
        }
        (target, None)
    }

    fn insert_node_at(&mut self, place: (NodeId, Option<NodeId>), node: NodeId) {
        match place.1 {
            Some(before) => self.doc.insert_before(place.0, node, before),
            None => self.doc.append(place.0, node),
        }
    }

    fn create_element(&mut self, tag: &Tag) -> NodeId {
        self.doc.create_element(&tag.name, tag.attrs.clone())
    }

    fn insert_element(&mut self, tag: &Tag) -> NodeId {
        let el = self.create_element(tag);
        let place = self.insertion_place(None);
        self.insert_node_at(place, el);
        self.open.push(el);
        el
    }

    fn insert_element_named(&mut self, name: &str) -> NodeId {
        let tag = Tag {
            name: name.to_string(),
            ..Default::default()
        };
        self.insert_element(&tag)
    }

    fn insert_text(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        let place = self.insertion_place(None);
        if place.0 == self.doc.root() {
            return;
        }
        match place.1 {
            Some(before) => self.doc.insert_text_before(place.0, text, before),
            None => self.doc.append_text(place.0, text),
        }
    }

    fn insert_comment(&mut self, text: &str, parent: Option<NodeId>) {
        let c = self.doc.create(NodeData::Comment(text.to_string()));
        match parent {
            Some(p) => self.doc.append(p, c),
            None => {
                let place = self.insertion_place(None);
                self.insert_node_at(place, c);
            }
        }
    }

    // ---- active formatting elements ----

    fn push_fmt(&mut self, el: NodeId, tag: &Tag) {
        // Noah's Ark clause: at most three identical entries after the last marker.
        let mut count = 0;
        let mut first_match = None;
        for i in (0..self.fmt.len()).rev() {
            match &self.fmt[i] {
                Fmt::Marker => break,
                Fmt::Element(_, t) => {
                    let mut a1 = t.attrs.clone();
                    let mut a2 = tag.attrs.clone();
                    a1.sort_by(|a, b| a.name.cmp(&b.name));
                    a2.sort_by(|a, b| a.name.cmp(&b.name));
                    if t.name == tag.name && a1 == a2 {
                        count += 1;
                        first_match = Some(i);
                    }
                }
            }
        }
        if count >= 3 {
            if let Some(i) = first_match {
                self.fmt.remove(i);
            }
        }
        self.fmt.push(Fmt::Element(el, tag.clone()));
    }

    fn reconstruct_fmt(&mut self) {
        if self.fmt.is_empty() {
            return;
        }
        let is_open = |b: &Self, f: &Fmt| match f {
            Fmt::Marker => true,
            Fmt::Element(n, _) => b.open.contains(n),
        };
        if is_open(self, self.fmt.last().unwrap()) {
            return;
        }
        let mut i = self.fmt.len() - 1;
        while i > 0 {
            if is_open(self, &self.fmt[i - 1]) {
                break;
            }
            i -= 1;
        }
        while i < self.fmt.len() {
            let tag = match &self.fmt[i] {
                Fmt::Element(_, t) => t.clone(),
                Fmt::Marker => {
                    i += 1;
                    continue;
                }
            };
            let el = self.insert_element(&tag);
            self.fmt[i] = Fmt::Element(el, tag);
            i += 1;
        }
    }

    fn clear_fmt_to_marker(&mut self) {
        while let Some(f) = self.fmt.pop() {
            if matches!(f, Fmt::Marker) {
                break;
            }
        }
    }

    fn fmt_index_of(&self, node: NodeId) -> Option<usize> {
        self.fmt
            .iter()
            .position(|f| matches!(f, Fmt::Element(n, _) if *n == node))
    }

    /// The adoption agency algorithm. Returns false when the caller should
    /// fall back to the "any other end tag" steps.
    fn adoption_agency(&mut self, subject: &str) -> bool {
        if let Some(cur) = self.current() {
            if self.name_of(cur) == subject && self.fmt_index_of(cur).is_none() {
                self.pop();
                return true;
            }
        }
        for _ in 0..8 {
            // Find the formatting element.
            let mut fe_idx = None;
            for i in (0..self.fmt.len()).rev() {
                match &self.fmt[i] {
                    Fmt::Marker => break,
                    Fmt::Element(n, _) if self.name_of(*n) == subject => {
                        fe_idx = Some(i);
                        break;
                    }
                    _ => {}
                }
            }
            let Some(fe_idx) = fe_idx else {
                return false;
            };
            let (fe, fe_tag) = match &self.fmt[fe_idx] {
                Fmt::Element(n, t) => (*n, t.clone()),
                Fmt::Marker => return false,
            };
            let Some(fe_stack) = self.open.iter().position(|&n| n == fe) else {
                self.error("formatting-element-not-open");
                self.fmt.remove(fe_idx);
                return true;
            };
            if !self.element_in_scope(fe) {
                self.error("formatting-element-not-in-scope");
                return true;
            }
            if self.current() != Some(fe) {
                self.error("misnested-formatting-element");
            }
            let fb_stack = (fe_stack + 1..self.open.len()).find(|&i| self.is_special(self.open[i]));
            let Some(fb_stack) = fb_stack else {
                self.open.truncate(fe_stack);
                self.fmt.remove(fe_idx);
                return true;
            };
            let furthest_block = self.open[fb_stack];
            let common_ancestor = self.open[fe_stack.saturating_sub(1)];
            let mut bookmark = fe_idx;
            let mut node_idx = fb_stack;
            let mut last_node = furthest_block;
            let mut inner = 0;
            loop {
                inner += 1;
                node_idx -= 1;
                let node = self.open[node_idx];
                if node == fe {
                    break;
                }
                let mut node_fmt = self.fmt_index_of(node);
                if inner > 3 {
                    if let Some(i) = node_fmt {
                        self.fmt.remove(i);
                        if i < bookmark {
                            bookmark -= 1;
                        }
                        node_fmt = None;
                    }
                }
                let Some(nf) = node_fmt else {
                    self.open.remove(node_idx);
                    continue;
                };
                let tag = match &self.fmt[nf] {
                    Fmt::Element(_, t) => t.clone(),
                    Fmt::Marker => unreachable!(),
                };
                let new_el = self.create_element(&tag);
                self.fmt[nf] = Fmt::Element(new_el, tag);
                self.open[node_idx] = new_el;
                if last_node == furthest_block {
                    bookmark = nf + 1;
                }
                self.doc.append(new_el, last_node);
                last_node = new_el;
            }
            // Insert last_node at the appropriate place for common_ancestor.
            self.doc.detach(last_node);
            let place = self.insertion_place(Some(common_ancestor));
            self.insert_node_at(place, last_node);
            let new_el = self.create_element(&fe_tag);
            self.doc.reparent_children(furthest_block, new_el);
            self.doc.append(furthest_block, new_el);
            let old = self.fmt_index_of(fe).unwrap_or(0);
            self.fmt.remove(old);
            if old < bookmark {
                bookmark -= 1;
            }
            let bookmark = bookmark.min(self.fmt.len());
            self.fmt.insert(bookmark, Fmt::Element(new_el, fe_tag));
            if let Some(p) = self.open.iter().position(|&n| n == fe) {
                self.open.remove(p);
            }
            let fb_pos = self
                .open
                .iter()
                .position(|&n| n == furthest_block)
                .unwrap_or(self.open.len() - 1);
            self.open.insert(fb_pos + 1, new_el);
        }
        true
    }

    // ---- token dispatch ----

    fn process(&mut self, token: Token) {
        let token = if self.ignore_lf {
            self.ignore_lf = false;
            match token {
                Token::Characters(s) if s.starts_with('\n') => {
                    let rest = s[1..].to_string();
                    if rest.is_empty() {
                        return;
                    }
                    Token::Characters(rest)
                }
                t => t,
            }
        } else {
            token
        };
        self.process_in(self.mode, token);
    }

    fn process_in(&mut self, mode: Mode, token: Token) {
        match mode {
            Mode::Initial => self.initial(token),
            Mode::BeforeHtml => self.before_html(token),
            Mode::BeforeHead => self.before_head(token),
            Mode::InHead => self.in_head(token),
            Mode::InHeadNoscript => self.in_head_noscript(token),
            Mode::AfterHead => self.after_head(token),
            Mode::InBody => self.in_body(token),
            Mode::Text => self.text(token),
            Mode::InTable => self.in_table(token),
            Mode::InTableText => self.in_table_text(token),
            Mode::InCaption => self.in_caption(token),
            Mode::InColumnGroup => self.in_column_group(token),
            Mode::InTableBody => self.in_table_body(token),
            Mode::InRow => self.in_row(token),
            Mode::InCell => self.in_cell(token),
            Mode::InSelect | Mode::InSelectInTable => self.in_select(token),
            Mode::AfterBody => self.after_body(token),
            Mode::InFrameset | Mode::AfterFrameset => self.in_frameset(token),
            Mode::AfterAfterBody | Mode::AfterAfterFrameset => self.after_after_body(token),
        }
    }

    fn initial(&mut self, token: Token) {
        match token {
            Token::Characters(s) => {
                let (_, rest) = split_leading_ws(&s);
                if !rest.is_empty() {
                    self.doc.quirks = QuirksMode::Quirks;
                    self.mode = Mode::BeforeHtml;
                    self.process(Token::Characters(rest.to_string()));
                }
            }
            Token::Comment(c) => self.insert_comment(&c, Some(self.doc.root())),
            Token::Doctype(d) => {
                self.doc.quirks = quirks_for(&d);
                let n = self.doc.create(NodeData::Doctype {
                    name: d.name.clone().unwrap_or_default(),
                    public_id: d.public_id.clone(),
                    system_id: d.system_id.clone(),
                });
                let root = self.doc.root();
                self.doc.append(root, n);
                self.mode = Mode::BeforeHtml;
            }
            t => {
                self.doc.quirks = QuirksMode::Quirks;
                self.mode = Mode::BeforeHtml;
                self.process(t);
            }
        }
    }

    fn before_html(&mut self, token: Token) {
        match token {
            Token::Doctype(_) => self.error("unexpected-doctype"),
            Token::Comment(c) => self.insert_comment(&c, Some(self.doc.root())),
            Token::Characters(s) => {
                let (_, rest) = split_leading_ws(&s);
                if !rest.is_empty() {
                    self.implied_html();
                    self.process(Token::Characters(rest.to_string()));
                }
            }
            Token::StartTag(t) if t.name == "html" => {
                let el = self.create_element(&t);
                let root = self.doc.root();
                self.doc.append(root, el);
                self.open.push(el);
                self.mode = Mode::BeforeHead;
            }
            Token::EndTag(t) if !matches!(t.name.as_str(), "head" | "body" | "html" | "br") => {
                self.error("unexpected-end-tag");
            }
            t => {
                self.implied_html();
                self.process(t);
            }
        }
    }

    fn implied_html(&mut self) {
        let el = self.doc.create_element("html", Vec::new());
        let root = self.doc.root();
        self.doc.append(root, el);
        self.open.push(el);
        self.mode = Mode::BeforeHead;
    }

    fn before_head(&mut self, token: Token) {
        match token {
            Token::Characters(s) => {
                let (_, rest) = split_leading_ws(&s);
                if !rest.is_empty() {
                    self.implied_head();
                    self.process(Token::Characters(rest.to_string()));
                }
            }
            Token::Comment(c) => self.insert_comment(&c, None),
            Token::Doctype(_) => self.error("unexpected-doctype"),
            Token::StartTag(t) if t.name == "html" => self.in_body(Token::StartTag(t)),
            Token::StartTag(t) if t.name == "head" => {
                let h = self.insert_element(&t);
                self.head = Some(h);
                self.mode = Mode::InHead;
            }
            Token::EndTag(t) if !matches!(t.name.as_str(), "head" | "body" | "html" | "br") => {
                self.error("unexpected-end-tag");
            }
            t => {
                self.implied_head();
                self.process(t);
            }
        }
    }

    fn implied_head(&mut self) {
        let h = self.insert_element_named("head");
        self.head = Some(h);
        self.mode = Mode::InHead;
    }

    fn generic_text(&mut self, tag: &Tag, state: State) {
        self.insert_element(tag);
        self.switch_to = Some(state);
        self.original_mode = self.mode;
        self.mode = Mode::Text;
    }

    fn in_head(&mut self, token: Token) {
        match token {
            Token::Characters(s) => {
                let (ws, rest) = split_leading_ws(&s);
                self.insert_text(ws);
                if !rest.is_empty() {
                    self.pop();
                    self.mode = Mode::AfterHead;
                    self.process(Token::Characters(rest.to_string()));
                }
            }
            Token::Comment(c) => self.insert_comment(&c, None),
            Token::Doctype(_) => self.error("unexpected-doctype"),
            Token::StartTag(t) => match t.name.as_str() {
                "html" => self.in_body(Token::StartTag(t)),
                "base" | "basefont" | "bgsound" | "link" | "meta" => {
                    self.insert_element(&t);
                    self.pop();
                }
                "title" => self.generic_text(&t, State::Rcdata),
                "noframes" | "style" => self.generic_text(&t, State::Rawtext),
                "noscript" => {
                    self.insert_element(&t);
                    self.mode = Mode::InHeadNoscript;
                }
                "script" => self.generic_text(&t, State::ScriptData),
                "template" => self.generic_text(&t, State::Rawtext),
                "head" => self.error("unexpected-head"),
                _ => {
                    self.pop();
                    self.mode = Mode::AfterHead;
                    self.process(Token::StartTag(t));
                }
            },
            Token::EndTag(t) => match t.name.as_str() {
                "head" => {
                    self.pop();
                    self.mode = Mode::AfterHead;
                }
                "body" | "html" | "br" => {
                    self.pop();
                    self.mode = Mode::AfterHead;
                    self.process(Token::EndTag(t));
                }
                _ => self.error("unexpected-end-tag"),
            },
            Token::Eof => {
                self.pop();
                self.mode = Mode::AfterHead;
                self.process(Token::Eof);
            }
        }
    }

    fn in_head_noscript(&mut self, token: Token) {
        match token {
            Token::Doctype(_) => {}
            Token::StartTag(t) if t.name == "html" => self.in_body(Token::StartTag(t)),
            Token::EndTag(t) if t.name == "noscript" => {
                self.pop();
                self.mode = Mode::InHead;
            }
            Token::Characters(ref s) if is_ws_str(s) => self.in_head(token),
            Token::Comment(_) => self.in_head(token),
            Token::StartTag(ref t)
                if matches!(
                    t.name.as_str(),
                    "basefont" | "bgsound" | "link" | "meta" | "noframes" | "style"
                ) =>
            {
                self.in_head(token)
            }
            Token::EndTag(ref t) if t.name != "br" => self.error("unexpected-end-tag"),
            t => {
                self.pop();
                self.mode = Mode::InHead;
                self.process(t);
            }
        }
    }

    fn after_head(&mut self, token: Token) {
        match token {
            Token::Characters(s) => {
                let (ws, rest) = split_leading_ws(&s);
                self.insert_text(ws);
                if !rest.is_empty() {
                    self.implied_body();
                    self.process(Token::Characters(rest.to_string()));
                }
            }
            Token::Comment(c) => self.insert_comment(&c, None),
            Token::Doctype(_) => self.error("unexpected-doctype"),
            Token::StartTag(t) => match t.name.as_str() {
                "html" => self.in_body(Token::StartTag(t)),
                "body" => {
                    self.insert_element(&t);
                    self.frameset_ok = false;
                    self.mode = Mode::InBody;
                }
                "frameset" => {
                    self.insert_element(&t);
                    self.mode = Mode::InFrameset;
                }
                "base" | "basefont" | "bgsound" | "link" | "meta" | "noframes" | "script"
                | "style" | "template" | "title" => {
                    self.error("unexpected-start-tag-after-head");
                    if let Some(h) = self.head {
                        self.open.push(h);
                        self.in_head(Token::StartTag(t));
                        if let Some(p) = self.open.iter().rposition(|&n| n == h) {
                            self.open.remove(p);
                        }
                    }
                }
                "head" => self.error("unexpected-head"),
                _ => {
                    self.implied_body();
                    self.process(Token::StartTag(t));
                }
            },
            Token::EndTag(t) => match t.name.as_str() {
                "body" | "html" | "br" => {
                    self.implied_body();
                    self.process(Token::EndTag(t));
                }
                _ => self.error("unexpected-end-tag"),
            },
            Token::Eof => {
                self.implied_body();
                self.process(Token::Eof);
            }
        }
    }

    fn implied_body(&mut self) {
        self.insert_element_named("body");
        self.mode = Mode::InBody;
    }

    fn body_element(&self) -> Option<NodeId> {
        self.open
            .get(1)
            .copied()
            .filter(|&n| self.name_of(n) == "body")
    }

    fn in_body(&mut self, token: Token) {
        match token {
            Token::Characters(s) => {
                let s: String = s.chars().filter(|&c| c != '\0').collect();
                if s.is_empty() {
                    return;
                }
                self.reconstruct_fmt();
                self.insert_text(&s);
                if !is_ws_str(&s) {
                    self.frameset_ok = false;
                }
            }
            Token::Comment(c) => self.insert_comment(&c, None),
            Token::Doctype(_) => self.error("unexpected-doctype"),
            Token::StartTag(t) => self.in_body_start(t),
            Token::EndTag(t) => self.in_body_end(t),
            Token::Eof => {
                // Stop parsing.
            }
        }
    }

    fn in_body_start(&mut self, t: Tag) {
        let name = t.name.clone();
        match name.as_str() {
            "html" => {
                self.error("unexpected-html");
                if let Some(&h) = self.open.first() {
                    self.doc.merge_attrs(h, &t.attrs);
                }
            }
            "base" | "basefont" | "bgsound" | "link" | "meta" | "noframes" | "script" | "style"
            | "template" | "title" => self.in_head(Token::StartTag(t)),
            "body" => {
                self.error("unexpected-body");
                if let Some(b) = self.body_element() {
                    self.frameset_ok = false;
                    self.doc.merge_attrs(b, &t.attrs);
                }
            }
            "frameset" => self.error("unexpected-frameset"),
            "address" | "article" | "aside" | "blockquote" | "center" | "details" | "dialog"
            | "dir" | "div" | "dl" | "fieldset" | "figcaption" | "figure" | "footer" | "header"
            | "hgroup" | "main" | "menu" | "nav" | "ol" | "p" | "search" | "section"
            | "summary" | "ul" => {
                self.close_p_if_in_button_scope();
                self.insert_element(&t);
            }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                self.close_p_if_in_button_scope();
                if HEADINGS.contains(&self.current_name()) {
                    self.error("nested-heading");
                    self.pop();
                }
                self.insert_element(&t);
            }
            "pre" | "listing" => {
                self.close_p_if_in_button_scope();
                self.insert_element(&t);
                self.ignore_lf = true;
                self.frameset_ok = false;
            }
            "form" => {
                if self.form.is_some() {
                    self.error("nested-form");
                    return;
                }
                self.close_p_if_in_button_scope();
                let f = self.insert_element(&t);
                self.form = Some(f);
            }
            "li" | "dd" | "dt" => {
                self.frameset_ok = false;
                let targets: &[&str] = if name == "li" { &["li"] } else { &["dd", "dt"] };
                for i in (0..self.open.len()).rev() {
                    let node = self.open[i];
                    let nn = self.name_of(node).to_string();
                    if targets.contains(&nn.as_str()) {
                        self.generate_implied_end_tags(Some(&nn));
                        self.pop_until(&[nn.as_str()]);
                        break;
                    }
                    if self.is_special(node) && !matches!(nn.as_str(), "address" | "div" | "p") {
                        break;
                    }
                }
                self.close_p_if_in_button_scope();
                self.insert_element(&t);
            }
            "plaintext" => {
                self.close_p_if_in_button_scope();
                self.insert_element(&t);
                self.switch_to = Some(State::Plaintext);
            }
            "button" => {
                if self.in_scope("button") {
                    self.error("nested-button");
                    self.generate_implied_end_tags(None);
                    self.pop_until(&["button"]);
                }
                self.reconstruct_fmt();
                self.insert_element(&t);
                self.frameset_ok = false;
            }
            "a" => {
                let mut existing = None;
                for f in self.fmt.iter().rev() {
                    match f {
                        Fmt::Marker => break,
                        Fmt::Element(n, _) if self.name_of(*n) == "a" => {
                            existing = Some(*n);
                            break;
                        }
                        _ => {}
                    }
                }
                if let Some(old) = existing {
                    self.error("nested-a");
                    self.adoption_agency("a");
                    if let Some(i) = self.fmt_index_of(old) {
                        self.fmt.remove(i);
                    }
                    if let Some(i) = self.open.iter().position(|&n| n == old) {
                        self.open.remove(i);
                    }
                }
                self.reconstruct_fmt();
                let el = self.insert_element(&t);
                self.push_fmt(el, &t);
            }
            "b" | "big" | "code" | "em" | "font" | "i" | "s" | "small" | "strike" | "strong"
            | "tt" | "u" => {
                self.reconstruct_fmt();
                let el = self.insert_element(&t);
                self.push_fmt(el, &t);
            }
            "nobr" => {
                self.reconstruct_fmt();
                if self.in_scope("nobr") {
                    self.error("nested-nobr");
                    self.adoption_agency("nobr");
                    self.reconstruct_fmt();
                }
                let el = self.insert_element(&t);
                self.push_fmt(el, &t);
            }
            "applet" | "marquee" | "object" => {
                self.reconstruct_fmt();
                self.insert_element(&t);
                self.fmt.push(Fmt::Marker);
                self.frameset_ok = false;
            }
            "table" => {
                if self.doc.quirks != QuirksMode::Quirks {
                    self.close_p_if_in_button_scope();
                }
                self.insert_element(&t);
                self.frameset_ok = false;
                self.mode = Mode::InTable;
            }
            "area" | "br" | "embed" | "img" | "keygen" | "wbr" => {
                self.reconstruct_fmt();
                self.insert_element(&t);
                self.pop();
                self.frameset_ok = false;
            }
            "input" => {
                self.reconstruct_fmt();
                self.insert_element(&t);
                self.pop();
                if !t
                    .attr("type")
                    .is_some_and(|v| v.eq_ignore_ascii_case("hidden"))
                {
                    self.frameset_ok = false;
                }
            }
            "param" | "source" | "track" => {
                self.insert_element(&t);
                self.pop();
            }
            "hr" => {
                self.close_p_if_in_button_scope();
                self.insert_element(&t);
                self.pop();
                self.frameset_ok = false;
            }
            "image" => {
                self.error("image-tag");
                let mut t2 = t;
                t2.name = "img".to_string();
                self.in_body_start(t2);
            }
            "textarea" => {
                self.insert_element(&t);
                self.ignore_lf = true;
                self.switch_to = Some(State::Rcdata);
                self.original_mode = self.mode;
                self.frameset_ok = false;
                self.mode = Mode::Text;
            }
            "xmp" => {
                self.close_p_if_in_button_scope();
                self.reconstruct_fmt();
                self.frameset_ok = false;
                self.generic_text(&t, State::Rawtext);
            }
            "iframe" => {
                self.frameset_ok = false;
                self.generic_text(&t, State::Rawtext);
            }
            "noembed" => self.generic_text(&t, State::Rawtext),
            "select" => {
                self.reconstruct_fmt();
                self.insert_element(&t);
                self.frameset_ok = false;
                self.mode = if matches!(
                    self.mode,
                    Mode::InTable
                        | Mode::InCaption
                        | Mode::InTableBody
                        | Mode::InRow
                        | Mode::InCell
                ) {
                    Mode::InSelectInTable
                } else {
                    Mode::InSelect
                };
            }
            "optgroup" | "option" => {
                if self.current_name() == "option" {
                    self.pop();
                }
                self.reconstruct_fmt();
                self.insert_element(&t);
            }
            "rb" | "rtc" => {
                if self.in_scope("ruby") {
                    self.generate_implied_end_tags(None);
                }
                self.insert_element(&t);
            }
            "rp" | "rt" => {
                if self.in_scope("ruby") {
                    self.generate_implied_end_tags(Some("rtc"));
                }
                self.insert_element(&t);
            }
            "math" | "svg" => {
                self.reconstruct_fmt();
                self.insert_element(&t);
                if t.self_closing {
                    self.pop();
                }
            }
            "caption" | "col" | "colgroup" | "frame" | "head" | "tbody" | "td" | "tfoot" | "th"
            | "thead" | "tr" => self.error("unexpected-start-tag-ignored"),
            _ => {
                self.reconstruct_fmt();
                self.insert_element(&t);
                if t.self_closing && self.in_foreign() {
                    self.pop();
                }
            }
        }
    }

    fn in_foreign(&self) -> bool {
        self.open
            .iter()
            .any(|&n| matches!(self.name_of(n), "svg" | "math"))
    }

    fn in_body_end(&mut self, t: Tag) {
        let name = t.name.clone();
        match name.as_str() {
            "body" | "html" => {
                if !self.in_scope("body") {
                    self.error("unexpected-end-tag");
                    return;
                }
                self.mode = Mode::AfterBody;
                if name == "html" {
                    self.process(Token::EndTag(t));
                }
            }
            "address" | "article" | "aside" | "blockquote" | "button" | "center" | "details"
            | "dialog" | "dir" | "div" | "dl" | "fieldset" | "figcaption" | "figure" | "footer"
            | "header" | "hgroup" | "listing" | "main" | "menu" | "nav" | "ol" | "pre"
            | "search" | "section" | "summary" | "ul" => {
                if !self.in_scope(&name) {
                    self.error("unexpected-end-tag");
                    return;
                }
                self.generate_implied_end_tags(None);
                self.pop_until(&[name.as_str()]);
            }
            "form" => {
                let node = self.form.take();
                match node {
                    Some(n) if self.element_in_scope(n) => {
                        self.generate_implied_end_tags(None);
                        if let Some(i) = self.open.iter().position(|&x| x == n) {
                            self.open.remove(i);
                        }
                    }
                    _ => self.error("unexpected-end-tag"),
                }
            }
            "p" => {
                if !self.in_scope_of(&["p"], Scope::Button) {
                    self.error("unexpected-end-p");
                    self.insert_element_named("p");
                }
                self.close_p();
            }
            "li" => {
                if !self.in_scope_of(&["li"], Scope::ListItem) {
                    self.error("unexpected-end-tag");
                    return;
                }
                self.generate_implied_end_tags(Some("li"));
                self.pop_until(&["li"]);
            }
            "dd" | "dt" => {
                if !self.in_scope(&name) {
                    self.error("unexpected-end-tag");
                    return;
                }
                self.generate_implied_end_tags(Some(&name));
                self.pop_until(&[name.as_str()]);
            }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                if !self.in_scope_of(HEADINGS, Scope::Default) {
                    self.error("unexpected-end-tag");
                    return;
                }
                self.generate_implied_end_tags(None);
                self.pop_until(HEADINGS);
            }
            n if FORMATTING.contains(&n) => {
                if !self.adoption_agency(n) {
                    self.any_other_end_tag(n);
                }
            }
            "applet" | "marquee" | "object" => {
                if !self.in_scope(&name) {
                    self.error("unexpected-end-tag");
                    return;
                }
                self.generate_implied_end_tags(None);
                self.pop_until(&[name.as_str()]);
                self.clear_fmt_to_marker();
            }
            "br" => {
                self.error("end-br");
                self.in_body_start(Tag {
                    name: "br".into(),
                    ..Default::default()
                });
            }
            _ => self.any_other_end_tag(&name),
        }
    }

    fn any_other_end_tag(&mut self, name: &str) {
        for i in (0..self.open.len()).rev() {
            let node = self.open[i];
            if self.name_of(node) == name {
                self.generate_implied_end_tags(Some(name));
                self.open.truncate(i);
                return;
            }
            if self.is_special(node) {
                self.error("unexpected-end-tag");
                return;
            }
        }
    }

    fn text(&mut self, token: Token) {
        match token {
            Token::Characters(s) => self.insert_text(&s),
            Token::Eof => {
                self.error("eof-in-text");
                self.pop();
                self.mode = self.original_mode;
                self.process(Token::Eof);
            }
            Token::EndTag(_) => {
                self.pop();
                self.mode = self.original_mode;
            }
            _ => {}
        }
    }

    fn clear_to_table_context(&mut self, names: &[&str]) {
        while let Some(n) = self.current() {
            let nn = self.name_of(n);
            if names.contains(&nn) || nn == "html" || nn == "template" {
                break;
            }
            self.pop();
        }
    }

    fn reset_insertion_mode(&mut self) {
        for i in (0..self.open.len()).rev() {
            let node = self.open[i];
            let last = i == 0;
            let mode = match self.name_of(node) {
                "select" => Some(Mode::InSelect),
                "td" | "th" if !last => Some(Mode::InCell),
                "tr" => Some(Mode::InRow),
                "tbody" | "thead" | "tfoot" => Some(Mode::InTableBody),
                "caption" => Some(Mode::InCaption),
                "colgroup" => Some(Mode::InColumnGroup),
                "table" => Some(Mode::InTable),
                "head" if !last => Some(Mode::InHead),
                "body" => Some(Mode::InBody),
                "frameset" => Some(Mode::InFrameset),
                "html" => Some(if self.head.is_none() {
                    Mode::BeforeHead
                } else {
                    Mode::AfterHead
                }),
                _ => None,
            };
            if let Some(m) = mode {
                self.mode = m;
                return;
            }
            if last {
                self.mode = Mode::InBody;
                return;
            }
        }
        self.mode = Mode::InBody;
    }

    fn in_table(&mut self, token: Token) {
        match token {
            Token::Characters(s)
                if matches!(
                    self.current_name(),
                    "table" | "tbody" | "template" | "tfoot" | "thead" | "tr"
                ) =>
            {
                self.pending_table_text.clear();
                self.original_mode = self.mode;
                self.mode = Mode::InTableText;
                self.process(Token::Characters(s));
            }
            Token::Comment(c) => self.insert_comment(&c, None),
            Token::Doctype(_) => self.error("unexpected-doctype"),
            Token::StartTag(t) => match t.name.as_str() {
                "caption" => {
                    self.clear_to_table_context(&["table"]);
                    self.fmt.push(Fmt::Marker);
                    self.insert_element(&t);
                    self.mode = Mode::InCaption;
                }
                "colgroup" => {
                    self.clear_to_table_context(&["table"]);
                    self.insert_element(&t);
                    self.mode = Mode::InColumnGroup;
                }
                "col" => {
                    self.clear_to_table_context(&["table"]);
                    self.insert_element_named("colgroup");
                    self.mode = Mode::InColumnGroup;
                    self.process(Token::StartTag(t));
                }
                "tbody" | "tfoot" | "thead" => {
                    self.clear_to_table_context(&["table"]);
                    self.insert_element(&t);
                    self.mode = Mode::InTableBody;
                }
                "td" | "th" | "tr" => {
                    self.clear_to_table_context(&["table"]);
                    self.insert_element_named("tbody");
                    self.mode = Mode::InTableBody;
                    self.process(Token::StartTag(t));
                }
                "table" => {
                    self.error("nested-table");
                    if self.in_scope_of(&["table"], Scope::Table) {
                        self.pop_until(&["table"]);
                        self.reset_insertion_mode();
                        self.process(Token::StartTag(t));
                    }
                }
                "style" | "script" | "template" => self.in_head(Token::StartTag(t)),
                "input"
                    if t.attr("type")
                        .is_some_and(|v| v.eq_ignore_ascii_case("hidden")) =>
                {
                    self.insert_element(&t);
                    self.pop();
                }
                "form" => {
                    if self.form.is_none() {
                        let f = self.insert_element(&t);
                        self.form = Some(f);
                        self.pop();
                    }
                }
                _ => {
                    self.error("foster-parented-start-tag");
                    self.foster = true;
                    self.in_body(Token::StartTag(t));
                    self.foster = false;
                }
            },
            Token::EndTag(t) => match t.name.as_str() {
                "table" => {
                    if self.in_scope_of(&["table"], Scope::Table) {
                        self.pop_until(&["table"]);
                        self.reset_insertion_mode();
                    } else {
                        self.error("unexpected-end-table");
                    }
                }
                "body" | "caption" | "col" | "colgroup" | "html" | "tbody" | "td" | "tfoot"
                | "th" | "thead" | "tr" => self.error("unexpected-end-tag"),
                _ => {
                    self.foster = true;
                    self.in_body(Token::EndTag(t));
                    self.foster = false;
                }
            },
            Token::Eof => self.in_body(Token::Eof),
            t => {
                self.foster = true;
                self.in_body(t);
                self.foster = false;
            }
        }
    }

    fn in_table_text(&mut self, token: Token) {
        match token {
            Token::Characters(s) => {
                let s: String = s.chars().filter(|&c| c != '\0').collect();
                self.pending_table_text.push(s);
            }
            t => {
                let text: String = self.pending_table_text.concat();
                self.pending_table_text.clear();
                if !is_ws_str(&text) {
                    self.error("foster-parented-text");
                    self.foster = true;
                    self.reconstruct_fmt();
                    self.insert_text(&text);
                    self.foster = false;
                    self.frameset_ok = false;
                } else {
                    self.insert_text(&text);
                }
                self.mode = self.original_mode;
                self.process(t);
            }
        }
    }

    fn in_caption(&mut self, token: Token) {
        let closes = match &token {
            Token::EndTag(t) if t.name == "caption" => Some(false),
            Token::StartTag(t)
                if matches!(
                    t.name.as_str(),
                    "caption"
                        | "col"
                        | "colgroup"
                        | "tbody"
                        | "td"
                        | "tfoot"
                        | "th"
                        | "thead"
                        | "tr"
                ) =>
            {
                Some(true)
            }
            Token::EndTag(t) if t.name == "table" => Some(true),
            _ => None,
        };
        match closes {
            Some(reprocess) => {
                if !self.in_scope_of(&["caption"], Scope::Table) {
                    self.error("unexpected-caption-end");
                    return;
                }
                self.generate_implied_end_tags(None);
                self.pop_until(&["caption"]);
                self.clear_fmt_to_marker();
                self.mode = Mode::InTable;
                if reprocess {
                    self.process(token);
                }
            }
            None => match token {
                Token::EndTag(ref t)
                    if matches!(
                        t.name.as_str(),
                        "body"
                            | "col"
                            | "colgroup"
                            | "html"
                            | "tbody"
                            | "td"
                            | "tfoot"
                            | "th"
                            | "thead"
                            | "tr"
                    ) =>
                {
                    self.error("unexpected-end-tag")
                }
                t => self.in_body(t),
            },
        }
    }

    fn in_column_group(&mut self, token: Token) {
        match token {
            Token::Characters(s) => {
                let (ws, rest) = split_leading_ws(&s);
                self.insert_text(ws);
                if !rest.is_empty() {
                    self.close_colgroup_and(Token::Characters(rest.to_string()));
                }
            }
            Token::Comment(c) => self.insert_comment(&c, None),
            Token::StartTag(t) if t.name == "html" => self.in_body(Token::StartTag(t)),
            Token::StartTag(t) if t.name == "col" => {
                self.insert_element(&t);
                self.pop();
            }
            Token::EndTag(t) if t.name == "colgroup" => {
                if self.current_name() == "colgroup" {
                    self.pop();
                    self.mode = Mode::InTable;
                }
            }
            Token::EndTag(t) if t.name == "col" => self.error("unexpected-end-col"),
            Token::Eof => self.in_body(Token::Eof),
            t => self.close_colgroup_and(t),
        }
    }

    fn close_colgroup_and(&mut self, t: Token) {
        if self.current_name() == "colgroup" {
            self.pop();
            self.mode = Mode::InTable;
            self.process(t);
        }
    }

    fn in_table_body(&mut self, token: Token) {
        match token {
            Token::StartTag(t) if t.name == "tr" => {
                self.clear_to_table_context(&["tbody", "tfoot", "thead"]);
                self.insert_element(&t);
                self.mode = Mode::InRow;
            }
            Token::StartTag(t) if t.name == "th" || t.name == "td" => {
                self.error("cell-without-row");
                self.clear_to_table_context(&["tbody", "tfoot", "thead"]);
                self.insert_element_named("tr");
                self.mode = Mode::InRow;
                self.process(Token::StartTag(t));
            }
            Token::EndTag(t) if matches!(t.name.as_str(), "tbody" | "tfoot" | "thead") => {
                if !self.in_scope_of(&[t.name.as_str()], Scope::Table) {
                    self.error("unexpected-end-tag");
                    return;
                }
                self.clear_to_table_context(&["tbody", "tfoot", "thead"]);
                self.pop();
                self.mode = Mode::InTable;
            }
            Token::StartTag(ref t)
                if matches!(
                    t.name.as_str(),
                    "caption" | "col" | "colgroup" | "tbody" | "tfoot" | "thead"
                ) =>
            {
                self.leave_table_body(token)
            }
            Token::EndTag(ref t) if t.name == "table" => self.leave_table_body(token),
            Token::EndTag(ref t)
                if matches!(
                    t.name.as_str(),
                    "body" | "caption" | "col" | "colgroup" | "html" | "td" | "th" | "tr"
                ) =>
            {
                self.error("unexpected-end-tag")
            }
            t => self.in_table(t),
        }
    }

    fn leave_table_body(&mut self, token: Token) {
        if !self.in_scope_of(&["tbody", "thead", "tfoot"], Scope::Table) {
            self.error("unexpected-token-in-table-body");
            return;
        }
        self.clear_to_table_context(&["tbody", "tfoot", "thead"]);
        self.pop();
        self.mode = Mode::InTable;
        self.process(token);
    }

    fn in_row(&mut self, token: Token) {
        match token {
            Token::StartTag(t) if t.name == "th" || t.name == "td" => {
                self.clear_to_table_context(&["tr"]);
                self.insert_element(&t);
                self.mode = Mode::InCell;
                self.fmt.push(Fmt::Marker);
            }
            Token::EndTag(t) if t.name == "tr" => {
                if !self.in_scope_of(&["tr"], Scope::Table) {
                    self.error("unexpected-end-tr");
                    return;
                }
                self.clear_to_table_context(&["tr"]);
                self.pop();
                self.mode = Mode::InTableBody;
            }
            Token::StartTag(ref t)
                if matches!(
                    t.name.as_str(),
                    "caption" | "col" | "colgroup" | "tbody" | "tfoot" | "thead" | "tr"
                ) =>
            {
                self.leave_row(token)
            }
            Token::EndTag(ref t) if t.name == "table" => self.leave_row(token),
            Token::EndTag(ref t) if matches!(t.name.as_str(), "tbody" | "tfoot" | "thead") => {
                if !self.in_scope_of(&[t.name.as_str()], Scope::Table) {
                    self.error("unexpected-end-tag");
                    return;
                }
                self.leave_row(token)
            }
            Token::EndTag(ref t)
                if matches!(
                    t.name.as_str(),
                    "body" | "caption" | "col" | "colgroup" | "html" | "td" | "th"
                ) =>
            {
                self.error("unexpected-end-tag")
            }
            t => self.in_table(t),
        }
    }

    fn leave_row(&mut self, token: Token) {
        if !self.in_scope_of(&["tr"], Scope::Table) {
            self.error("unexpected-token-in-row");
            return;
        }
        self.clear_to_table_context(&["tr"]);
        self.pop();
        self.mode = Mode::InTableBody;
        self.process(token);
    }

    fn close_cell(&mut self) {
        self.generate_implied_end_tags(None);
        self.pop_until(&["td", "th"]);
        self.clear_fmt_to_marker();
        self.mode = Mode::InRow;
    }

    fn in_cell(&mut self, token: Token) {
        match token {
            Token::EndTag(t) if t.name == "td" || t.name == "th" => {
                if !self.in_scope_of(&[t.name.as_str()], Scope::Table) {
                    self.error("unexpected-end-tag");
                    return;
                }
                self.close_cell();
            }
            Token::StartTag(ref t)
                if matches!(
                    t.name.as_str(),
                    "caption"
                        | "col"
                        | "colgroup"
                        | "tbody"
                        | "td"
                        | "tfoot"
                        | "th"
                        | "thead"
                        | "tr"
                ) =>
            {
                if !self.in_scope_of(&["td", "th"], Scope::Table) {
                    self.error("unexpected-start-tag");
                    return;
                }
                self.close_cell();
                self.process(token);
            }
            Token::EndTag(ref t)
                if matches!(
                    t.name.as_str(),
                    "body" | "caption" | "col" | "colgroup" | "html"
                ) =>
            {
                self.error("unexpected-end-tag")
            }
            Token::EndTag(ref t)
                if matches!(
                    t.name.as_str(),
                    "table" | "tbody" | "tfoot" | "thead" | "tr"
                ) =>
            {
                if !self.in_scope_of(&[t.name.as_str()], Scope::Table) {
                    self.error("unexpected-end-tag");
                    return;
                }
                self.close_cell();
                self.process(token);
            }
            t => self.in_body(t),
        }
    }

    fn in_select(&mut self, token: Token) {
        let in_table = self.mode == Mode::InSelectInTable;
        match token {
            Token::Characters(s) => {
                let s: String = s.chars().filter(|&c| c != '\0').collect();
                self.insert_text(&s);
            }
            Token::Comment(c) => self.insert_comment(&c, None),
            Token::Doctype(_) => {}
            Token::StartTag(t) => match t.name.as_str() {
                "html" => self.in_body(Token::StartTag(t)),
                "option" => {
                    if self.current_name() == "option" {
                        self.pop();
                    }
                    self.insert_element(&t);
                }
                "optgroup" => {
                    if self.current_name() == "option" {
                        self.pop();
                    }
                    if self.current_name() == "optgroup" {
                        self.pop();
                    }
                    self.insert_element(&t);
                }
                "select" => {
                    if self.in_scope_of(&["select"], Scope::Select) {
                        self.pop_until(&["select"]);
                        self.reset_insertion_mode();
                    }
                }
                "input" | "keygen" | "textarea" => {
                    if self.in_scope_of(&["select"], Scope::Select) {
                        self.pop_until(&["select"]);
                        self.reset_insertion_mode();
                        self.process(Token::StartTag(t));
                    }
                }
                "caption" | "table" | "tbody" | "tfoot" | "thead" | "tr" | "td" | "th"
                    if in_table =>
                {
                    self.pop_until(&["select"]);
                    self.reset_insertion_mode();
                    self.process(Token::StartTag(t));
                }
                "script" | "template" => self.in_head(Token::StartTag(t)),
                _ => self.error("unexpected-start-tag-in-select"),
            },
            Token::EndTag(t) => match t.name.as_str() {
                "optgroup" => {
                    let n = self.open.len();
                    if self.current_name() == "option"
                        && n >= 2
                        && self.name_of(self.open[n - 2]) == "optgroup"
                    {
                        self.pop();
                    }
                    if self.current_name() == "optgroup" {
                        self.pop();
                    }
                }
                "option" => {
                    if self.current_name() == "option" {
                        self.pop();
                    }
                }
                "select" => {
                    if self.in_scope_of(&["select"], Scope::Select) {
                        self.pop_until(&["select"]);
                        self.reset_insertion_mode();
                    }
                }
                "caption" | "table" | "tbody" | "tfoot" | "thead" | "tr" | "td" | "th"
                    if in_table =>
                {
                    if self.in_scope_of(&[t.name.as_str()], Scope::Table) {
                        self.pop_until(&["select"]);
                        self.reset_insertion_mode();
                        self.process(Token::EndTag(t));
                    }
                }
                _ => self.error("unexpected-end-tag-in-select"),
            },
            Token::Eof => self.in_body(Token::Eof),
        }
    }

    fn after_body(&mut self, token: Token) {
        match token {
            Token::Characters(ref s) if is_ws_str(s) => self.in_body(token),
            Token::Comment(c) => {
                let html = self.open.first().copied();
                self.insert_comment(&c, html);
            }
            Token::Doctype(_) => {}
            Token::StartTag(ref t) if t.name == "html" => self.in_body(token),
            Token::EndTag(ref t) if t.name == "html" => self.mode = Mode::AfterAfterBody,
            Token::Eof => {}
            t => {
                self.error("content-after-body");
                self.mode = Mode::InBody;
                self.process(t);
            }
        }
    }

    fn in_frameset(&mut self, token: Token) {
        match token {
            Token::Characters(s) => {
                let ws: String = s
                    .chars()
                    .filter(|c| matches!(c, '\t' | '\n' | '\x0C' | ' '))
                    .collect();
                self.insert_text(&ws);
            }
            Token::Comment(c) => self.insert_comment(&c, None),
            Token::StartTag(t) if t.name == "frameset" => {
                self.insert_element(&t);
            }
            Token::StartTag(t) if t.name == "frame" => {
                self.insert_element(&t);
                self.pop();
            }
            Token::EndTag(t) if t.name == "frameset" => {
                if self.open.len() > 1 {
                    self.pop();
                }
                if self.current_name() != "frameset" {
                    self.mode = Mode::AfterFrameset;
                }
            }
            Token::EndTag(t) if t.name == "html" => self.mode = Mode::AfterAfterFrameset,
            _ => {}
        }
    }

    fn after_after_body(&mut self, token: Token) {
        match token {
            Token::Comment(c) => {
                let root = self.doc.root();
                self.insert_comment(&c, Some(root));
            }
            Token::Doctype(_) => {}
            Token::Characters(ref s) if is_ws_str(s) => self.in_body(token),
            Token::StartTag(ref t) if t.name == "html" => self.in_body(token),
            Token::Eof => {}
            t => {
                if self.mode == Mode::AfterAfterFrameset {
                    return;
                }
                self.error("content-after-html");
                self.mode = Mode::InBody;
                self.process(t);
            }
        }
    }
}

fn quirks_for(d: &Doctype) -> QuirksMode {
    if d.force_quirks || d.name.as_deref() != Some("html") {
        return QuirksMode::Quirks;
    }
    let public = d.public_id.as_deref().unwrap_or("").to_ascii_lowercase();
    let system = d.system_id.as_deref().map(|s| s.to_ascii_lowercase());
    if public == "-//w3o//dtd w3 html strict 3.0//en//"
        || public == "-/w3c/dtd html 4.0 transitional/en"
        || public == "html"
        || system.as_deref() == Some("http://www.ibm.com/data/dtd/v11/ibmxhtml1-transitional.dtd")
    {
        return QuirksMode::Quirks;
    }
    const PREFIXES: &[&str] = &[
        "+//silmaril//dtd html pro v0r11 19970101//",
        "-//as//dtd html 3.0 aswedit + extensions//",
        "-//ietf//dtd html 2.0",
        "-//ietf//dtd html 3",
        "-//ietf//dtd html level",
        "-//ietf//dtd html strict",
        "-//ietf//dtd html//",
        "-//metrius//dtd metrius presentational//",
        "-//microsoft//dtd internet explorer",
        "-//netscape comm. corp.//dtd",
        "-//softquad",
        "-//w3c//dtd html 3",
        "-//w3c//dtd w3 html//",
        "-//w3o//dtd w3 html 3.0//",
        "-//webtechs//dtd mozilla html",
    ];
    if PREFIXES.iter().any(|p| public.starts_with(p)) {
        return QuirksMode::Quirks;
    }
    let html4 = public.starts_with("-//w3c//dtd html 4.01 frameset//")
        || public.starts_with("-//w3c//dtd html 4.01 transitional//");
    if system.is_none() && html4 {
        return QuirksMode::Quirks;
    }
    if public.starts_with("-//w3c//dtd xhtml 1.0 frameset//")
        || public.starts_with("-//w3c//dtd xhtml 1.0 transitional//")
        || (system.is_some() && html4)
    {
        return QuirksMode::LimitedQuirks;
    }
    QuirksMode::NoQuirks
}

/// Attribute helper used by tests.
pub fn attr(name: &str, value: &str) -> Attribute {
    Attribute {
        name: name.to_string(),
        value: value.to_string(),
    }
}
