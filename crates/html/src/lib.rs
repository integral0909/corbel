//! HTML parsing for corbel: a WHATWG style tokenizer, a tree builder and an
//! arena DOM.
//!
//! ```
//! let doc = corbel_html::parse("<p>Hello <b>world</b>");
//! assert!(doc.dump().contains("\"world\""));
//! ```

pub mod dom;
pub mod entities;
pub mod tokenizer;
pub mod treebuilder;

pub use dom::{Attribute, Document, NodeData, NodeId, QuirksMode};
pub use tokenizer::{Doctype, State, Tag, Token, Tokenizer};
pub use treebuilder::parse;
