//! CSS for corbel: a CSS Syntax Level 3 tokenizer and parser, selectors with
//! specificity and matching, media queries and basic value parsing.
//!
//! ```
//! let sheet = corbel_css::Stylesheet::parse("p.note > a { color: red !important }");
//! assert_eq!(sheet.rules.len(), 1);
//! ```

pub mod media;
pub mod parser;
pub mod selector;
pub mod tokenizer;
pub mod values;

pub use parser::{
    parse_declaration_list, parse_value, to_css, ComponentValue, Declaration, Rule, StyleRule,
    Stylesheet,
};
pub use selector::{parse_selectors, Element, Selector, Specificity};
pub use tokenizer::{tokenize, Token};
pub use values::{Color, ColorValue, Length};
