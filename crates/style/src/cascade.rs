//! The cascade: rule matching, ordering by origin, importance, specificity
//! and source order, inheritance and a few computed-value fix-ups.

use crate::apply::{apply, is_early, ApplyState, Ctx};
use crate::computed::*;
use corbel_css::selector::{Compound, PseudoElement, Simple};
use corbel_css::{parse_declaration_list, Declaration, Element, Selector, Specificity, Stylesheet};
use corbel_html::{Document, NodeData, NodeId};
use std::collections::HashMap;
use std::rc::Rc;

/// The bundled user-agent stylesheet.
pub const UA_CSS: &str = include_str!("ua.css");

/// Where a stylesheet comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Origin {
    UserAgent,
    Author,
}

struct IndexedRule {
    selector: Selector,
    specificity: Specificity,
    origin: Origin,
    order: usize,
    decls: Rc<Vec<Declaration>>,
}

/// Prepared stylesheets, indexed for fast matching.
pub struct Cascade {
    rules: Vec<IndexedRule>,
    by_id: HashMap<String, Vec<usize>>,
    by_class: HashMap<String, Vec<usize>>,
    by_tag: HashMap<String, Vec<usize>>,
    universal: Vec<usize>,
}

/// Computed styles for a document.
pub struct Styles {
    /// Style per node, indexed by `NodeId.0`. Text nodes get the inherited part of their parent's style.
    pub nodes: Vec<Option<Rc<ComputedStyle>>>,
    pub before: HashMap<NodeId, Rc<ComputedStyle>>,
    pub after: HashMap<NodeId, Rc<ComputedStyle>>,
}

impl Styles {
    pub fn get(&self, id: NodeId) -> Option<&Rc<ComputedStyle>> {
        self.nodes.get(id.0).and_then(|s| s.as_ref())
    }
}

/// Element view used for selector matching, with precomputed siblings.
pub struct StyleDom<'a> {
    pub doc: &'a Document,
    prev: Vec<Option<NodeId>>,
    next: Vec<Option<NodeId>>,
    classes: Vec<Vec<String>>,
}

impl<'a> StyleDom<'a> {
    pub fn new(doc: &'a Document) -> Self {
        let n = doc.nodes.len();
        let mut prev = vec![None; n];
        let mut next = vec![None; n];
        let mut classes = vec![Vec::new(); n];
        for (i, node) in doc.nodes.iter().enumerate() {
            let mut last: Option<NodeId> = None;
            for &c in &node.children {
                if doc.is_element(c) {
                    prev[c.0] = last;
                    if let Some(l) = last {
                        next[l.0] = Some(c);
                    }
                    last = Some(c);
                }
            }
            if let Some(cls) = doc.attr(NodeId(i), "class") {
                classes[i] = cls.split_ascii_whitespace().map(String::from).collect();
            }
        }
        StyleDom {
            doc,
            prev,
            next,
            classes,
        }
    }

    pub fn element(&self, id: NodeId) -> El<'_> {
        El { dom: self, id }
    }
}

/// A handle implementing [`Element`].
#[derive(Clone, Copy)]
pub struct El<'a> {
    dom: &'a StyleDom<'a>,
    pub id: NodeId,
}

impl Element for El<'_> {
    fn parent_element(&self) -> Option<Self> {
        let p = self.dom.doc.parent(self.id)?;
        if self.dom.doc.is_element(p) {
            Some(El {
                dom: self.dom,
                id: p,
            })
        } else {
            None
        }
    }
    fn prev_sibling_element(&self) -> Option<Self> {
        self.dom.prev[self.id.0].map(|id| El { dom: self.dom, id })
    }
    fn next_sibling_element(&self) -> Option<Self> {
        self.dom.next[self.id.0].map(|id| El { dom: self.dom, id })
    }
    fn local_name(&self) -> &str {
        self.dom.doc.tag_name(self.id).unwrap_or("")
    }
    fn id(&self) -> Option<&str> {
        self.dom.doc.attr(self.id, "id")
    }
    fn has_class(&self, name: &str) -> bool {
        self.dom.classes[self.id.0].iter().any(|c| c == name)
    }
    fn attr(&self, name: &str) -> Option<&str> {
        self.dom.doc.attr(self.id, name)
    }
    fn is_empty(&self) -> bool {
        self.dom
            .doc
            .children(self.id)
            .iter()
            .all(|&c| match self.dom.doc.data(c) {
                NodeData::Element { .. } => false,
                NodeData::Text(t) => t.is_empty(),
                _ => true,
            })
    }
}

fn rightmost(sel: &Selector) -> Option<&Compound> {
    sel.compounds.last()
}

impl Cascade {
    /// Builds a cascade from the UA sheet and author sheets (in document order).
    pub fn new(ua: &Stylesheet, author: &[Stylesheet], viewport: (f32, f32)) -> Cascade {
        let mut c = Cascade {
            rules: Vec::new(),
            by_id: HashMap::new(),
            by_class: HashMap::new(),
            by_tag: HashMap::new(),
            universal: Vec::new(),
        };
        let mut order = 0;
        let mut add_sheet = |c: &mut Cascade, sheet: &Stylesheet, origin: Origin| {
            sheet.for_each_style_rule(viewport.0, viewport.1, &mut |rule| {
                let decls = Rc::new(rule.declarations.clone());
                for sel in &rule.selectors {
                    let idx = c.rules.len();
                    c.rules.push(IndexedRule {
                        selector: sel.clone(),
                        specificity: sel.specificity(),
                        origin,
                        order,
                        decls: decls.clone(),
                    });
                    c.index(idx);
                }
                order += 1;
            });
        };
        add_sheet(&mut c, ua, Origin::UserAgent);
        for s in author {
            add_sheet(&mut c, s, Origin::Author);
        }
        c
    }

    /// A cascade with only the user-agent stylesheet.
    pub fn with_ua(author: &[Stylesheet], viewport: (f32, f32)) -> Cascade {
        Cascade::new(&Stylesheet::parse(UA_CSS), author, viewport)
    }

    fn index(&mut self, idx: usize) {
        let Some(comp) = rightmost(&self.rules[idx].selector) else {
            return;
        };
        let mut id_key = None;
        let mut class_key = None;
        let mut tag_key = None;
        for s in &comp.0 {
            match s {
                Simple::Id(i) if id_key.is_none() => id_key = Some(i.clone()),
                Simple::Class(c) if class_key.is_none() => class_key = Some(c.clone()),
                Simple::Type(t) if tag_key.is_none() => tag_key = Some(t.clone()),
                _ => {}
            }
        }
        if let Some(k) = id_key {
            self.by_id.entry(k).or_default().push(idx);
        } else if let Some(k) = class_key {
            self.by_class.entry(k).or_default().push(idx);
        } else if let Some(k) = tag_key {
            self.by_tag.entry(k).or_default().push(idx);
        } else {
            self.universal.push(idx);
        }
    }

    fn candidates(&self, dom: &StyleDom, id: NodeId, out: &mut Vec<usize>) {
        out.clear();
        out.extend_from_slice(&self.universal);
        let doc = dom.doc;
        if let Some(i) = doc.attr(id, "id") {
            if let Some(v) = self.by_id.get(i) {
                out.extend_from_slice(v);
            }
        }
        for c in &dom.classes[id.0] {
            if let Some(v) = self.by_class.get(c) {
                out.extend_from_slice(v);
            }
        }
        if let Some(t) = doc.tag_name(id) {
            if let Some(v) = self.by_tag.get(t) {
                out.extend_from_slice(v);
            }
        }
        out.sort_unstable();
        out.dedup();
    }

    /// Computes styles for every node in the document.
    pub fn compute(&self, doc: &Document, viewport: (f32, f32)) -> Styles {
        let dom = StyleDom::new(doc);
        let mut styles = Styles {
            nodes: vec![None; doc.nodes.len()],
            before: HashMap::new(),
            after: HashMap::new(),
        };
        let root_style = Rc::new(ComputedStyle::initial());
        let mut cand = Vec::new();
        let mut root_font_size = MEDIUM_FONT_SIZE;
        let mut text_cache: Option<(usize, Rc<ComputedStyle>)> = None;
        // Iterative pre-order walk so deep documents do not overflow the stack.
        let mut stack: Vec<(NodeId, Rc<ComputedStyle>, bool)> = doc
            .children(doc.root())
            .iter()
            .rev()
            .map(|&c| (c, root_style.clone(), true))
            .collect();
        while let Some((id, parent, parent_is_root)) = stack.pop() {
            let style = match doc.data(id) {
                NodeData::Element { .. } => {
                    let s = self.style_element(
                        &dom,
                        id,
                        &parent,
                        parent_is_root,
                        root_font_size,
                        viewport,
                        &mut cand,
                        &mut styles,
                    );
                    if parent_is_root {
                        root_font_size = s.font_size;
                    }
                    s
                }
                NodeData::Text(_) => {
                    // Text gets only the inherited properties of its parent.
                    let key = Rc::as_ptr(&parent) as usize;
                    match &text_cache {
                        Some((k, st)) if *k == key => st.clone(),
                        _ => {
                            let st = Rc::new(ComputedStyle::inherit_from(&parent));
                            text_cache = Some((key, st.clone()));
                            st
                        }
                    }
                }
                _ => continue,
            };
            styles.nodes[id.0] = Some(style.clone());
            if doc.is_element(id) {
                for &c in doc.children(id).iter().rev() {
                    stack.push((c, style.clone(), false));
                }
            }
        }
        styles
    }

    #[allow(clippy::too_many_arguments)]
    fn style_element(
        &self,
        dom: &StyleDom,
        id: NodeId,
        parent: &Rc<ComputedStyle>,
        is_root: bool,
        root_font_size: f32,
        viewport: (f32, f32),
        cand: &mut Vec<usize>,
        styles: &mut Styles,
    ) -> Rc<ComputedStyle> {
        self.candidates(dom, id, cand);
        let el = dom.element(id);
        // (priority, specificity, order, decl index, declaration)
        let mut normal: Vec<(u8, Specificity, usize, usize, &Declaration)> = Vec::new();
        let mut before: Vec<(u8, Specificity, usize, usize, &Declaration)> = Vec::new();
        let mut after: Vec<(u8, Specificity, usize, usize, &Declaration)> = Vec::new();
        for &ri in cand.iter() {
            let r = &self.rules[ri];
            if !r.selector.matches(el) {
                continue;
            }
            let target = match r.selector.pseudo_element {
                None => &mut normal,
                Some(PseudoElement::Before) => &mut before,
                Some(PseudoElement::After) => &mut after,
                Some(PseudoElement::Unsupported) => continue,
            };
            for (di, d) in r.decls.iter().enumerate() {
                let prio = match (r.origin, d.important) {
                    (Origin::UserAgent, false) => 0,
                    (Origin::Author, false) => 1,
                    (Origin::Author, true) => 3,
                    (Origin::UserAgent, true) => 5,
                };
                target.push((prio, r.specificity, r.order, di, d));
            }
        }
        let inline: Vec<Declaration> = dom
            .doc
            .attr(id, "style")
            .map(parse_declaration_list)
            .unwrap_or_default();
        for (di, d) in inline.iter().enumerate() {
            let prio = if d.important { 4 } else { 2 };
            normal.push((prio, Specificity::default(), usize::MAX, di, d));
        }
        // Presentational hints from a few legacy attributes.
        let hints = presentational_hints(dom.doc, id);
        for (di, d) in hints.iter().enumerate() {
            // Hints sit between UA and author rules.
            normal.push((0, Specificity(u32::MAX), usize::MAX - 1, di, d));
        }
        let ctx = Ctx {
            parent,
            root_font_size: if is_root {
                MEDIUM_FONT_SIZE
            } else {
                root_font_size
            },
            viewport,
        };
        let mut s = cascade_into(&mut normal, &ctx);
        fixup(&mut s, parent, is_root, dom.doc.tag_name(id).unwrap_or(""));
        let s = Rc::new(s);
        for (list, map) in [
            (&mut before, &mut styles.before),
            (&mut after, &mut styles.after),
        ] {
            if list.is_empty() {
                continue;
            }
            let pctx = Ctx {
                parent: &s,
                root_font_size: ctx.root_font_size,
                viewport,
            };
            let mut ps = cascade_into(list, &pctx);
            if ps.content.is_some() && ps.display != Display::None {
                fixup(&mut ps, &s, false, "");
                map.insert(id, Rc::new(ps));
            }
        }
        s
    }
}

type Entry<'a> = (u8, Specificity, usize, usize, &'a Declaration);

fn cascade_into(list: &mut [Entry], ctx: &Ctx) -> ComputedStyle {
    list.sort_by(|a, b| (a.0, a.1, a.2, a.3).cmp(&(b.0, b.1, b.2, b.3)));
    let mut s = ComputedStyle::inherit_from(ctx.parent);
    let mut st = ApplyState::default();
    for e in list.iter().filter(|e| is_early(&e.4.name)) {
        apply(&mut s, &e.4.name, &e.4.value, ctx, &mut st);
    }
    for e in list.iter().filter(|e| !is_early(&e.4.name)) {
        apply(&mut s, &e.4.name, &e.4.value, ctx, &mut st);
    }
    st.finish(&mut s);
    s
}

/// Adjustments that depend on other properties or on the parent.
fn fixup(s: &mut ComputedStyle, parent: &ComputedStyle, is_root: bool, tag: &str) {
    if s.position.is_out_of_flow() {
        s.float = Float::None;
    }
    let parent_is_flex = matches!(parent.display, Display::Flex | Display::InlineFlex) && !is_root;
    if is_root || s.float != Float::None || s.position.is_out_of_flow() || parent_is_flex {
        s.display = s.display.blockify();
    }
    if tag == "img" && s.display == Display::Inline {
        // Replaced elements behave as atomic inlines.
        s.display = Display::InlineBlock;
    }
    // overflow: visible becomes auto when the other axis clips.
    if s.overflow_x.clips() && !s.overflow_y.clips() {
        s.overflow_y = Overflow::Auto;
    }
    if s.overflow_y.clips() && !s.overflow_x.clips() {
        s.overflow_x = Overflow::Auto;
    }
}

fn hint(name: &str, value: &str) -> Declaration {
    Declaration {
        name: name.to_string(),
        value: corbel_css::parse_value(value),
        important: false,
    }
}

fn dimension_attr(v: &str) -> Option<String> {
    let v = v.trim();
    let digits: String = v
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    if digits.is_empty() {
        return None;
    }
    if v[digits.len()..].starts_with('%') {
        Some(format!("{digits}%"))
    } else {
        Some(format!("{digits}px"))
    }
}

fn presentational_hints(doc: &Document, id: NodeId) -> Vec<Declaration> {
    let mut out = Vec::new();
    let tag = doc.tag_name(id).unwrap_or("");
    if matches!(
        tag,
        "img" | "td" | "th" | "table" | "iframe" | "video" | "canvas" | "hr" | "col"
    ) {
        if let Some(w) = doc.attr(id, "width").and_then(dimension_attr) {
            out.push(hint("width", &w));
        }
        if let Some(h) = doc.attr(id, "height").and_then(dimension_attr) {
            out.push(hint("height", &h));
        }
    }
    if let Some(bg) = doc.attr(id, "bgcolor") {
        out.push(hint("background-color", bg));
    }
    if tag == "font" {
        if let Some(c) = doc.attr(id, "color") {
            out.push(hint("color", c));
        }
    }
    if let Some(a) = doc.attr(id, "align") {
        if matches!(
            tag,
            "p" | "div" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "td" | "th" | "tr"
        ) {
            out.push(hint("text-align", a));
        }
    }
    if tag == "table" {
        if let Some(b) = doc.attr(id, "border") {
            let w = b.trim().parse::<f32>().unwrap_or(1.0);
            if w > 0.0 {
                out.push(hint("border", &format!("{w}px outset gray")));
            }
        }
        if let Some(c) = doc.attr(id, "cellspacing").and_then(dimension_attr) {
            out.push(hint("border-spacing", &c));
        }
    }
    out
}
