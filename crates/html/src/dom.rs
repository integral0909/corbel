//! An arena based DOM.
//!
//! Nodes live in one `Vec` inside [`Document`] and refer to each other by
//! [`NodeId`]. The tree builder is the main writer; later stages only read.

use std::fmt::Write as _;

/// Index of a node inside a [`Document`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeId(pub usize);

/// One attribute of an element.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attribute {
    pub name: String,
    pub value: String,
}

/// The payload of a node.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NodeData {
    Document,
    Doctype {
        name: String,
        public_id: Option<String>,
        system_id: Option<String>,
    },
    Element {
        name: String,
        attrs: Vec<Attribute>,
    },
    Text(String),
    Comment(String),
}

/// A node with its tree links.
#[derive(Clone, Debug)]
pub struct Node {
    pub parent: Option<NodeId>,
    pub children: Vec<NodeId>,
    pub data: NodeData,
}

/// Quirks mode as decided by the doctype.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuirksMode {
    NoQuirks,
    LimitedQuirks,
    Quirks,
}

/// A parsed document.
#[derive(Clone, Debug)]
pub struct Document {
    pub nodes: Vec<Node>,
    pub quirks: QuirksMode,
}

impl Default for Document {
    fn default() -> Self {
        Self::new()
    }
}

impl Document {
    /// Creates a document that holds only the root document node.
    pub fn new() -> Self {
        Document {
            nodes: vec![Node {
                parent: None,
                children: Vec::new(),
                data: NodeData::Document,
            }],
            quirks: QuirksMode::NoQuirks,
        }
    }

    /// The document node.
    pub fn root(&self) -> NodeId {
        NodeId(0)
    }

    pub fn node(&self, id: NodeId) -> &Node {
        &self.nodes[id.0]
    }

    pub fn data(&self, id: NodeId) -> &NodeData {
        &self.nodes[id.0].data
    }

    pub fn children(&self, id: NodeId) -> &[NodeId] {
        &self.nodes[id.0].children
    }

    pub fn parent(&self, id: NodeId) -> Option<NodeId> {
        self.nodes[id.0].parent
    }

    /// Creates a detached node.
    pub fn create(&mut self, data: NodeData) -> NodeId {
        self.nodes.push(Node {
            parent: None,
            children: Vec::new(),
            data,
        });
        NodeId(self.nodes.len() - 1)
    }

    pub fn create_element(&mut self, name: &str, attrs: Vec<Attribute>) -> NodeId {
        self.create(NodeData::Element {
            name: name.to_string(),
            attrs,
        })
    }

    /// Removes a node from its parent. The node stays in the arena.
    pub fn detach(&mut self, id: NodeId) {
        if let Some(p) = self.nodes[id.0].parent.take() {
            self.nodes[p.0].children.retain(|&c| c != id);
        }
    }

    /// Appends `child` as the last child of `parent`.
    pub fn append(&mut self, parent: NodeId, child: NodeId) {
        self.detach(child);
        self.nodes[child.0].parent = Some(parent);
        self.nodes[parent.0].children.push(child);
    }

    /// Inserts `child` into `parent` right before `before`.
    pub fn insert_before(&mut self, parent: NodeId, child: NodeId, before: NodeId) {
        self.detach(child);
        let pos = self.nodes[parent.0]
            .children
            .iter()
            .position(|&c| c == before)
            .unwrap_or(self.nodes[parent.0].children.len());
        self.nodes[child.0].parent = Some(parent);
        self.nodes[parent.0].children.insert(pos, child);
    }

    /// Appends text, merging with a preceding text node when there is one.
    pub fn append_text(&mut self, parent: NodeId, text: &str) {
        if let Some(&last) = self.nodes[parent.0].children.last() {
            if let NodeData::Text(t) = &mut self.nodes[last.0].data {
                t.push_str(text);
                return;
            }
        }
        let n = self.create(NodeData::Text(text.to_string()));
        self.append(parent, n);
    }

    /// Inserts text before `before`, merging with the previous sibling text node.
    pub fn insert_text_before(&mut self, parent: NodeId, text: &str, before: NodeId) {
        let kids = &self.nodes[parent.0].children;
        if let Some(pos) = kids.iter().position(|&c| c == before) {
            if pos > 0 {
                let prev = kids[pos - 1];
                if let NodeData::Text(t) = &mut self.nodes[prev.0].data {
                    t.push_str(text);
                    return;
                }
            }
        }
        let n = self.create(NodeData::Text(text.to_string()));
        self.insert_before(parent, n, before);
    }

    /// Moves all children of `from` to the end of `to`.
    pub fn reparent_children(&mut self, from: NodeId, to: NodeId) {
        let kids = std::mem::take(&mut self.nodes[from.0].children);
        for k in kids {
            self.nodes[k.0].parent = Some(to);
            self.nodes[to.0].children.push(k);
        }
    }

    /// The tag name if this is an element.
    pub fn tag_name(&self, id: NodeId) -> Option<&str> {
        match &self.nodes[id.0].data {
            NodeData::Element { name, .. } => Some(name),
            _ => None,
        }
    }

    pub fn is_element(&self, id: NodeId) -> bool {
        matches!(self.nodes[id.0].data, NodeData::Element { .. })
    }

    pub fn attrs(&self, id: NodeId) -> &[Attribute] {
        match &self.nodes[id.0].data {
            NodeData::Element { attrs, .. } => attrs,
            _ => &[],
        }
    }

    /// Looks up an attribute value.
    pub fn attr(&self, id: NodeId, name: &str) -> Option<&str> {
        self.attrs(id)
            .iter()
            .find(|a| a.name == name)
            .map(|a| a.value.as_str())
    }

    /// Adds attributes that are not yet present (used for repeated `<html>`/`<body>`).
    pub fn merge_attrs(&mut self, id: NodeId, extra: &[Attribute]) {
        if let NodeData::Element { attrs, .. } = &mut self.nodes[id.0].data {
            for a in extra {
                if !attrs.iter().any(|b| b.name == a.name) {
                    attrs.push(a.clone());
                }
            }
        }
    }

    /// Element children only.
    pub fn element_children(&self, id: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        self.nodes[id.0]
            .children
            .iter()
            .copied()
            .filter(move |&c| self.is_element(c))
    }

    /// The `<html>` element, if present.
    pub fn document_element(&self) -> Option<NodeId> {
        self.element_children(self.root()).next()
    }

    /// First element with the given tag name in tree order.
    pub fn find_element(&self, tag: &str) -> Option<NodeId> {
        self.descendants(self.root())
            .find(|&n| self.tag_name(n) == Some(tag))
    }

    /// All descendants of `id` in tree order, not including `id`.
    pub fn descendants(&self, id: NodeId) -> Descendants<'_> {
        let mut stack: Vec<NodeId> = self.children(id).to_vec();
        stack.reverse();
        Descendants { doc: self, stack }
    }

    /// Concatenated text of all descendant text nodes.
    pub fn text_content(&self, id: NodeId) -> String {
        let mut s = String::new();
        for n in self.descendants(id) {
            if let NodeData::Text(t) = &self.nodes[n.0].data {
                s.push_str(t);
            }
        }
        s
    }

    /// Dumps the tree in the html5lib tree-construction test format.
    pub fn dump(&self) -> String {
        let mut out = String::new();
        // Iterative walk so that deep trees cannot overflow the stack.
        let mut stack: Vec<(NodeId, usize)> = self
            .children(self.root())
            .iter()
            .rev()
            .map(|&c| (c, 0))
            .collect();
        while let Some((id, depth)) = stack.pop() {
            self.dump_node(id, depth, &mut out);
            for &c in self.children(id).iter().rev() {
                stack.push((c, depth + 1));
            }
        }
        out
    }

    fn dump_node(&self, id: NodeId, depth: usize, out: &mut String) {
        let indent = "  ".repeat(depth);
        match &self.nodes[id.0].data {
            NodeData::Document => {}
            NodeData::Doctype {
                name,
                public_id,
                system_id,
            } => {
                if public_id.is_some() || system_id.is_some() {
                    let _ = writeln!(
                        out,
                        "| {indent}<!DOCTYPE {} \"{}\" \"{}\">",
                        name,
                        public_id.as_deref().unwrap_or(""),
                        system_id.as_deref().unwrap_or("")
                    );
                } else {
                    let _ = writeln!(out, "| {indent}<!DOCTYPE {name}>");
                }
            }
            NodeData::Element { name, attrs } => {
                let _ = writeln!(out, "| {indent}<{name}>");
                let mut sorted: Vec<&Attribute> = attrs.iter().collect();
                sorted.sort_by(|a, b| a.name.cmp(&b.name));
                for a in sorted {
                    let _ = writeln!(out, "| {indent}  {}=\"{}\"", a.name, a.value);
                }
            }
            NodeData::Text(t) => {
                let _ = writeln!(out, "| {indent}\"{t}\"");
            }
            NodeData::Comment(c) => {
                let _ = writeln!(out, "| {indent}<!-- {c} -->");
            }
        }
    }
}

/// Iterator returned by [`Document::descendants`].
pub struct Descendants<'a> {
    doc: &'a Document,
    stack: Vec<NodeId>,
}

impl Iterator for Descendants<'_> {
    type Item = NodeId;
    fn next(&mut self) -> Option<NodeId> {
        let n = self.stack.pop()?;
        let kids = self.doc.children(n);
        self.stack.extend(kids.iter().rev().copied());
        Some(n)
    }
}
