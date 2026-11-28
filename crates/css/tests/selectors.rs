//! Selector parsing, specificity and matching.

use corbel_css::selector::Element;
use corbel_css::{parse_selectors, Specificity};

/// A tiny element tree for tests.
struct Tree {
    nodes: Vec<TNode>,
}

struct TNode {
    name: &'static str,
    id: Option<&'static str>,
    classes: Vec<&'static str>,
    attrs: Vec<(&'static str, &'static str)>,
    parent: Option<usize>,
    children: Vec<usize>,
}

#[derive(Clone, Copy)]
struct El<'a> {
    t: &'a Tree,
    i: usize,
}

impl Element for El<'_> {
    fn parent_element(&self) -> Option<Self> {
        self.t.nodes[self.i].parent.map(|i| El { t: self.t, i })
    }
    fn prev_sibling_element(&self) -> Option<Self> {
        let p = self.t.nodes[self.i].parent?;
        let sib = &self.t.nodes[p].children;
        let pos = sib.iter().position(|&c| c == self.i)?;
        if pos == 0 {
            None
        } else {
            Some(El {
                t: self.t,
                i: sib[pos - 1],
            })
        }
    }
    fn next_sibling_element(&self) -> Option<Self> {
        let p = self.t.nodes[self.i].parent?;
        let sib = &self.t.nodes[p].children;
        let pos = sib.iter().position(|&c| c == self.i)?;
        sib.get(pos + 1).map(|&i| El { t: self.t, i })
    }
    fn local_name(&self) -> &str {
        self.t.nodes[self.i].name
    }
    fn id(&self) -> Option<&str> {
        self.t.nodes[self.i].id
    }
    fn has_class(&self, name: &str) -> bool {
        self.t.nodes[self.i].classes.contains(&name)
    }
    fn attr(&self, name: &str) -> Option<&str> {
        self.t.nodes[self.i]
            .attrs
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, v)| *v)
    }
    fn is_empty(&self) -> bool {
        self.t.nodes[self.i].children.is_empty()
    }
}

impl Tree {
    fn add(
        &mut self,
        parent: Option<usize>,
        name: &'static str,
        id: Option<&'static str>,
        classes: &[&'static str],
        attrs: &[(&'static str, &'static str)],
    ) -> usize {
        let i = self.nodes.len();
        self.nodes.push(TNode {
            name,
            id,
            classes: classes.to_vec(),
            attrs: attrs.to_vec(),
            parent,
            children: vec![],
        });
        if let Some(p) = parent {
            self.nodes[p].children.push(i);
        }
        i
    }
}

/// html > body > (div#main.box.wide > (p.a, p.b[lang=en-US], span), ul > li*5)
fn sample() -> (Tree, Vec<usize>) {
    let mut t = Tree { nodes: vec![] };
    let html = t.add(None, "html", None, &[], &[]);
    let body = t.add(Some(html), "body", None, &[], &[]);
    let div = t.add(
        Some(body),
        "div",
        Some("main"),
        &["box", "wide"],
        &[("data-x", "one two")],
    );
    let p1 = t.add(Some(div), "p", None, &["a"], &[]);
    let p2 = t.add(
        Some(div),
        "p",
        None,
        &["b"],
        &[("lang", "en-US"), ("title", "Hello World")],
    );
    let span = t.add(Some(div), "span", None, &[], &[]);
    let ul = t.add(Some(body), "ul", None, &[], &[]);
    let mut ids = vec![html, body, div, p1, p2, span, ul];
    for _ in 0..5 {
        ids.push(t.add(Some(ul), "li", None, &[], &[]));
    }
    (t, ids)
}

fn matches(t: &Tree, i: usize, sel: &str) -> bool {
    let list = parse_selectors(sel).unwrap_or_else(|| panic!("parse {sel}"));
    list.iter().any(|s| s.matches(El { t, i }))
}

#[test]
fn simple_selectors() {
    let (t, n) = sample();
    assert!(matches(&t, n[2], "div"));
    assert!(matches(&t, n[2], "*"));
    assert!(matches(&t, n[2], "#main"));
    assert!(matches(&t, n[2], ".box.wide"));
    assert!(!matches(&t, n[2], ".box.narrow"));
    assert!(matches(&t, n[2], "div#main.box"));
    assert!(!matches(&t, n[3], "div"));
}

#[test]
fn attribute_operators() {
    let (t, n) = sample();
    let p2 = n[4];
    assert!(matches(&t, p2, "[lang]"));
    assert!(matches(&t, p2, "[lang=en-US]"));
    assert!(matches(&t, p2, "[lang|=en]"));
    assert!(matches(&t, p2, "[title^=Hello]"));
    assert!(matches(&t, p2, "[title$=\"World\"]"));
    assert!(matches(&t, p2, "[title*=lo\\ W]"));
    assert!(matches(&t, p2, "[title=\"hello world\" i]"));
    assert!(!matches(&t, p2, "[title=\"hello world\"]"));
    assert!(matches(&t, n[2], "[data-x~=two]"));
    assert!(!matches(&t, n[2], "[data-x~=tw]"));
}

#[test]
fn combinators() {
    let (t, n) = sample();
    assert!(matches(&t, n[3], "body p"));
    assert!(matches(&t, n[3], "div > p"));
    assert!(!matches(&t, n[3], "body > p"));
    assert!(matches(&t, n[4], "p.a + p"));
    assert!(matches(&t, n[5], "p.a ~ span"));
    assert!(!matches(&t, n[5], "p.a + span"));
    assert!(matches(&t, n[7], "html body>ul li"));
}

#[test]
fn structural_pseudo_classes() {
    let (t, n) = sample();
    let lis = &n[7..12];
    assert!(matches(&t, lis[0], "li:first-child"));
    assert!(matches(&t, lis[4], "li:last-child"));
    assert!(matches(&t, lis[1], "li:nth-child(2n)"));
    assert!(matches(&t, lis[2], "li:nth-child(odd)"));
    assert!(matches(&t, lis[3], "li:nth-child(even)"));
    assert!(matches(&t, lis[2], "li:nth-child(3)"));
    assert!(matches(&t, lis[0], "li:nth-child(-n+2)"));
    assert!(matches(&t, lis[1], "li:nth-child(-n + 2)"));
    assert!(!matches(&t, lis[2], "li:nth-child(-n+2)"));
    assert!(matches(&t, lis[4], "li:nth-child(2n+1)"));
    assert!(matches(&t, lis[3], "li:nth-last-child(2)"));
    assert!(matches(&t, n[0], ":root"));
    assert!(!matches(&t, n[1], ":root"));
    assert!(matches(&t, n[5], "span:empty"));
    assert!(matches(&t, n[4], "p:last-of-type"));
    assert!(matches(&t, n[5], "span:only-of-type"));
}

#[test]
fn negation_and_is() {
    let (t, n) = sample();
    assert!(matches(&t, n[3], "p:not(.b)"));
    assert!(!matches(&t, n[4], "p:not(.b)"));
    assert!(matches(&t, n[4], ":is(p, span).b"));
    assert!(matches(&t, n[5], "div :where(span)"));
}

#[test]
fn hover_never_matches() {
    let (t, n) = sample();
    assert!(!matches(&t, n[3], "p:hover"));
    assert!(matches(&t, n[3], "p:hover, p"));
}

#[test]
fn invalid_selectors() {
    for s in [
        "",
        "p >",
        "> p",
        "p:bogus",
        "a..b",
        "#1x",
        "p::before span",
        "[=x]",
        "p + + a",
    ] {
        assert!(parse_selectors(s).is_none(), "{s} should be invalid");
    }
}

#[test]
fn specificity_values() {
    let spec = |s: &str| parse_selectors(s).unwrap()[0].specificity();
    assert_eq!(spec("*"), Specificity::new(0, 0, 0));
    assert_eq!(spec("li"), Specificity::new(0, 0, 1));
    assert_eq!(spec("ul li"), Specificity::new(0, 0, 2));
    assert_eq!(spec("ul ol+li"), Specificity::new(0, 0, 3));
    assert_eq!(spec("h1 + *[rel=up]"), Specificity::new(0, 1, 1));
    assert_eq!(spec("ul ol li.red"), Specificity::new(0, 1, 3));
    assert_eq!(spec("li.red.level"), Specificity::new(0, 2, 1));
    assert_eq!(spec("#x34y"), Specificity::new(1, 0, 0));
    assert_eq!(spec("#s12:not(FOO)"), Specificity::new(1, 0, 1));
    assert_eq!(spec(":where(#a) p"), Specificity::new(0, 0, 1));
    assert_eq!(spec("p::before"), Specificity::new(0, 0, 2));
    assert!(spec("#a") > spec(".a.b.c.d"));
}

#[test]
fn pseudo_elements_parse() {
    use corbel_css::selector::PseudoElement;
    let s = &parse_selectors("p.x::after").unwrap()[0];
    assert_eq!(s.pseudo_element, Some(PseudoElement::After));
    let s = &parse_selectors("p:before").unwrap()[0];
    assert_eq!(s.pseudo_element, Some(PseudoElement::Before));
}
