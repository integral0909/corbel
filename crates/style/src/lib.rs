//! Style computation for corbel: the cascade (user-agent, author and inline
//! origins, `!important`, specificity, source order), inheritance, initial
//! values and computed values.

pub mod apply;
pub mod cascade;
pub mod computed;

pub use cascade::{Cascade, Origin, StyleDom, Styles, UA_CSS};
pub use computed::*;

use corbel_css::Stylesheet;
use corbel_html::{Document, NodeData, NodeId};

/// Collects the text of all `<style>` elements in document order.
pub fn style_elements(doc: &Document) -> Vec<String> {
    doc.descendants(doc.root())
        .filter(|&n| doc.tag_name(n) == Some("style"))
        .map(|n| doc.text_content(n))
        .collect()
}

/// Hrefs of `<link rel=stylesheet>` elements in document order.
pub fn stylesheet_links(doc: &Document) -> Vec<String> {
    doc.descendants(doc.root())
        .filter(|&n| {
            doc.tag_name(n) == Some("link")
                && doc.attr(n, "rel").is_some_and(|r| {
                    r.split_ascii_whitespace()
                        .any(|w| w.eq_ignore_ascii_case("stylesheet"))
                })
        })
        .filter_map(|n| doc.attr(n, "href").map(String::from))
        .collect()
}

/// Computes styles using the UA sheet plus the given author CSS sources.
pub fn compute_styles(doc: &Document, author_css: &[String], viewport: (f32, f32)) -> Styles {
    let sheets: Vec<Stylesheet> = author_css.iter().map(|s| Stylesheet::parse(s)).collect();
    Cascade::with_ua(&sheets, viewport).compute(doc, viewport)
}

/// Writes computed styles as text: one block per element listing properties
/// that differ from their initial values.
pub fn dump_styles(doc: &Document, styles: &Styles) -> String {
    let initial = ComputedStyle::initial();
    let mut out = String::new();
    let mut stack: Vec<(NodeId, usize)> = vec![(doc.root(), 0)];
    while let Some((id, depth)) = stack.pop() {
        if let NodeData::Element { name, .. } = doc.data(id) {
            let mut label = name.clone();
            if let Some(i) = doc.attr(id, "id") {
                label.push('#');
                label.push_str(i);
            }
            if let Some(c) = doc.attr(id, "class") {
                for c in c.split_ascii_whitespace() {
                    label.push('.');
                    label.push_str(c);
                }
            }
            let indent = "  ".repeat(depth);
            out.push_str(&format!("{indent}{label}\n"));
            if let Some(s) = styles.get(id) {
                for p in ComputedStyle::PROPERTY_NAMES {
                    let v = s.get(p);
                    if v != initial.get(p) || *p == "display" {
                        out.push_str(&format!("{indent}  {p}: {}\n", v.unwrap_or_default()));
                    }
                }
            }
        }
        let next_depth = if doc.is_element(id) { depth + 1 } else { depth };
        for &c in doc.children(id).iter().rev() {
            if doc.is_element(c) {
                stack.push((c, next_depth));
            }
        }
    }
    out
}
