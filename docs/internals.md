# How corbel works

This document walks through the pipeline from HTML text to PNG bytes. Each
section names the files to read for details.

## 1. HTML parsing (`crates/html`)

**Tokenizer** (`tokenizer.rs`). The input is first normalized: `\r\n` and
`\r` become `\n`. The tokenizer is the state machine from the WHATWG HTML
standard: one `match` arm per state (data, tag open, attribute name, comment,
DOCTYPE, RCDATA, RAWTEXT, the script data escape states and so on). Each
step reads one character and either changes state, appends to the current
token, or emits a token. Adjacent characters are merged into one
`Characters` token so later stages do not handle text one character at a
time.

Character references (`&amp;`, `&#x41;`) are decoded by one helper function
instead of separate states. Named references use the longest match against
the table in `entities.rs`. Latin-1 names and the basic escapes also match
without a trailing semicolon, as browsers do; inside attribute values such a
match is skipped when the next character is `=` or alphanumeric.

**Tree builder** (`treebuilder.rs`). The tree builder keeps a stack of open
elements and an insertion mode, and each token is handled by the function for
the current mode. This is what turns `<p>One<p>Two` into two sibling
paragraphs, inserts the missing `<html>`, `<head>` and `<body>`, and puts
`<td>` into an implied `<tbody>` and `<tr>`.

Formatting elements (`<b>`, `<i>`, `<a>`...) are also kept in a list of
active formatting elements. When a block starts inside them they are
re-opened ("reconstructed"), and misnested end tags such as
`<b><i></b></i>` are repaired with the adoption agency algorithm. Content
that appears directly inside a `<table>` is moved in front of the table
(foster parenting).

The tree builder decides when the tokenizer must switch to RCDATA (for
`<title>`, `<textarea>`), RAWTEXT (`<style>`) or script data, since those
elements change how their content is read.

**DOM** (`dom.rs`). Nodes live in one `Vec` and refer to each other by
index (`NodeId`). There is no reference counting and no unsafe code.
`Document::dump` prints the tree in the html5lib test format, which the tests
compare against.

## 2. CSS parsing (`crates/css`)

**Tokenizer** (`tokenizer.rs`) follows CSS Syntax Level 3: identifiers,
functions, at-keywords, hashes, strings, URLs, numbers, percentages,
dimensions, delimiters and the bracket tokens. Comments are dropped.

**Parser** (`parser.rs`) groups tokens into component values (a token, a
function with its arguments, or a `{}`/`[]`/`()` block), then into rules and
declarations. Errors are handled the way the spec says: a bad declaration is
skipped up to the next `;`, and a rule with an invalid selector is dropped
entirely. `!important` is detected at the end of each declaration.

**Selectors** (`selector.rs`) are parsed into compound selectors joined by
combinators. Matching runs right to left: the rightmost compound must match
the element, then the combinator says where to look for the next one (the
parent, any ancestor, the previous sibling, any previous sibling).
Specificity is counted as (ids, classes/attributes/pseudo-classes, types).

**Values** (`values.rs`) turns component values into colors and lengths.
A `Length` is a sum of terms (px, em, rem, %, vw...), which makes `calc()`
simple: `calc(100% - 2em)` is `{pct: 100, em: -2}`. The terms are resolved
later, when the font size and viewport are known.

**Media queries** (`media.rs`) support media types and width/height
features, evaluated against the viewport.

## 3. Style computation (`crates/style`)

The cascade (`cascade.rs`) starts from the user-agent stylesheet (`ua.css`)
and the author stylesheets. Rules are indexed by the id, class or tag of
their rightmost compound selector, so each element only checks rules that
can possibly match.

For each element (in tree order, so the parent is done first), the matching
declarations are sorted by:

1. origin and importance: user-agent normal, author normal, inline normal,
   author `!important`, inline `!important`, user-agent `!important`;
2. specificity;
3. source order.

The style starts as a copy of the parent's inherited properties with
initial values for the rest, and the declarations are applied in that order
(`apply.rs`), so later ones win. Applying a declaration parses its value; an
invalid value leaves the property unchanged. Shorthands such as `margin`,
`border`, `background`, `font` and `flex` are expanded while applying.
`font-size` and `color` are applied in a first pass because `em` lengths and
`currentColor` depend on them.

Computed values are stored in a plain struct (`computed.rs`). Lengths are
resolved to pixels except percentages, which stay as `Lp { px, pct }` until
layout knows what they are a percentage of. A few fix-ups follow the
cascade: floats, absolutely positioned boxes, the root and flex items become
block-level ("blockification").

Text nodes get a style that holds only the inherited properties of their
parent.

## 4. Box tree (`crates/layout/src/boxtree.rs`)

The styled DOM is turned into boxes. `display: none` creates nothing,
`display: contents` creates only its children. Images become replaced
boxes, `<br>` becomes a line break, form controls become inline blocks with
their value or placeholder as text, and list items get a marker string.
`::before`/`::after` content becomes an extra child.

Then the children of each container are fixed up so layout only sees valid
mixes: in a block that contains both blocks and inline content, each run of
inline content is wrapped in an anonymous block; text directly inside a flex
container is wrapped in an anonymous flex item; table parts missing from the
markup (row groups, rows, cells) are added.

## 5. Layout (`crates/layout`)

Layout produces a tree of fragments. A fragment has a kind (box, line,
inline piece, text, image), a style, and a rectangle relative to its parent
fragment. Absolute coordinates are only computed when painting or dumping.

**Block layout** (`block.rs`). A block's width comes from its containing
block unless `width` is set; auto margins center it. Children are laid out
top to bottom. Vertical margins collapse: a `CollapsedMargin` keeps the
largest positive and the most negative margin seen so far, and is only
resolved into a gap when content separates the margins. The first child's
top margin moves outside its parent when the parent has no top border or
padding, and an empty block lets margins pass through it.

Floats are placed in a `FloatCtx` that belongs to the block formatting
context. Line boxes ask it how much horizontal space is free at their
height, `clear` moves a block below earlier floats, and blocks that start a
new formatting context (for example `overflow: hidden`) contain their floats
and avoid floats outside.

Floats, inline blocks and absolutely positioned boxes with `width: auto`
use shrink-to-fit width: `min(max(min-content, available), max-content)`.
Min-content and max-content widths are computed recursively and cached.

**Inline layout** (`inline.rs`). The inline content of a block is flattened
into a list of pieces: words with their trailing spaces, inline box starts
and ends, atomic inlines (inline blocks, images), forced breaks, floats and
placeholders. White space is processed first according to `white-space`.
Each text run is shaped once with the font (advances plus kerning), and
pieces take slices of it.

Lines are filled greedily: a group of pieces without a break opportunity
inside is placed if it fits, otherwise a new line starts. Trailing spaces
are removed from each line before `text-align` (and `justify`, which spreads
extra space over the spaces in the line).

Vertical alignment works per line. Every inline box gets a baseline offset
from `vertical-align` and a height from its font's ascent, descent and
`line-height` (half the leading goes above and half below). The line box is
as tall as the union of these, including the block's own "strut". Atomic
inlines sit on the baseline with the baseline of their first line (or their
bottom margin edge when they have no line or clip their overflow), or are
centered for `middle`. Browsers use the last line here; for single-line
buttons and badges the result is the same.

**Flexbox** (`flex.rs`) follows the spec's algorithm: compute each item's
base size from `flex-basis`, its width/height or its content; break items
into lines if wrapping; resolve flexible lengths (grow or shrink, clamp to
min/max, freeze violators and repeat); lay out items at their main size to
learn their cross size; stretch, align and justify. An item's automatic
minimum width is its min-content width, as in browsers.

**Tables** (`table.rs`) build a grid of cells honoring `colspan` and
`rowspan`, compute min and max widths per column from the cells, and
distribute the table width between them. Rows are as tall as their tallest
cell; cells are laid out again at the final row height and their content is
shifted for `vertical-align: middle` or `bottom`.

**Positioning.** Relative offsets are added after a box is placed. An
absolutely positioned box leaves a zero-size placeholder fragment where it
would have been. When its containing block (the nearest positioned box, or
the viewport) has finished layout, it looks for placeholders in its own
fragment tree, which gives the static position, and lays the boxes out
against its padding box. Fixed boxes are handled the same way by the
viewport.

Layouts that do not depend on surrounding floats (flex items, table cells,
inline blocks) are cached by box, size and constraints, because flex and
table layout measure items more than once.

## 6. Text (`crates/text`)

`ttf.rs` reads the TrueType tables that are needed: `cmap` (formats 4 and
12) to map characters to glyphs, `hmtx` for advances, `kern` for pair
kerning, `loca` and `glyf` for outlines (including composite glyphs made of
other glyphs with transforms), and metrics from `head`, `hhea`, `OS/2` and
`post`. Hinting instructions are ignored.

`raster.rs` is the rasterizer used for glyphs and for all shapes the painter
draws. Each edge adds its signed area to an accumulation buffer, and a
running sum along each row gives the exact coverage of every pixel, which is
the anti-aliasing. Quadratic curves are split into short lines first.

`font.rs` maps CSS font families to the bundled DejaVu faces (sans, sans
bold, oblique, bold oblique, mono, serif), synthesizes bold (by drawing the
outline twice with a small offset) and italic (by skewing) where a face is
missing, falls back to other faces for missing characters, and caches glyph
bitmaps by face, size and a quarter-pixel horizontal offset.

## 7. Painting (`crates/paint`)

`display.rs` walks the fragment tree and builds a display list in CSS
painting order: for each stacking context, its own background and border,
then positioned descendants with negative `z-index`, then block
backgrounds, then floats, then inline content (text and atomic inlines), and
last positioned descendants with `z-index: auto` or positive values.
`overflow: hidden` adds clip items and `opacity` adds layer items.

`canvas.rs` executes the list on a canvas of premultiplied float RGBA
pixels. Rectangles get exact coverage at fractional edges; rounded
rectangles, borders and rings go through the rasterizer as polygons. Box
shadows rasterize the shadow shape into a mask, blur it with three box blur
passes (close to a Gaussian), and cut out the box itself. Gradients compute
a color per pixel from the position along the gradient line. Images are
scaled with bilinear filtering. Text draws the cached glyph coverage
bitmaps in the text color.

## 8. PNG output (`crates/paint/src/png.rs`, `deflate.rs`)

The encoder writes RGB (or RGBA if any pixel is translucent). For each row
it picks the PNG filter (none, sub, up, average, Paeth) with the smallest sum
of absolute residuals. The filtered bytes are compressed with the own
DEFLATE implementation: LZ77 with hash chains finds repeated strings, then
each block is written as stored, fixed-Huffman or dynamic-Huffman, whichever
is smallest. Dynamic Huffman code lengths are limited to 15 bits with the
package-merge algorithm. A zlib header and Adler-32 checksum wrap the stream,
and each PNG chunk ends with a CRC-32.

The decoder, used for `<img>`, does the reverse: it checks chunk CRCs,
inflates the data (stored, fixed and dynamic blocks), undoes the filters,
handles Adam7 interlacing, palettes, transparency and all bit depths, and
returns 8-bit RGBA.
