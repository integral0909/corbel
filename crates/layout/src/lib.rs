//! Layout for corbel.
//!
//! The box tree ([`boxtree`]) is built from the styled DOM, then laid out
//! into a fragment tree ([`fragment`]) with block, inline, flex and table
//! formatting plus relative, absolute and fixed positioning and floats.

pub mod block;
pub mod boxtree;
pub mod flex;
pub mod fragment;
pub mod inline;
pub mod table;

pub use block::LayoutCtx;
pub use boxtree::{build_box_tree, dump_boxes, BoxKind, ImageData, ImageLoader, LayoutBox};
pub use fragment::{Edges, Fragment, FragmentKind, Rect, TextRun};

/// Lays out a box tree in a viewport and returns the fragment tree, rooted
/// at a viewport fragment.
pub fn layout(root: &LayoutBox, viewport: (f32, f32)) -> Fragment {
    let ctx = LayoutCtx::new(viewport);
    block::layout_root(&ctx, root)
}

/// Parses nothing, styles nothing: a helper that runs box generation and
/// layout for an already styled document.
pub fn layout_document(
    doc: &corbel_html::Document,
    styles: &corbel_style::Styles,
    viewport: (f32, f32),
    images: &ImageLoader,
) -> Option<Fragment> {
    let root = build_box_tree(doc, styles, images)?;
    Some(layout(&root, viewport))
}
