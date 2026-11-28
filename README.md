# corbel

corbel is an HTML and CSS rendering engine written in Rust. It parses a web
page, computes styles, lays the page out and paints it to a PNG file. It has
no dependencies outside the Rust standard library: the HTML parser, CSS
parser, layout engine, TrueType font reader, rasterizer and PNG encoder are
all part of this repository.

It is a learning-sized engine, not a browser. There is no JavaScript, no
network access and no grid layout. What it does support is listed below.

```sh
cargo run --release -- render examples/dashboard.html -o dashboard.png --width 800
```

![Rendered dashboard example](examples/dashboard.png)

More rendered pages: [blog article](examples/blog.png),
[pricing table](examples/pricing.png). The HTML sources are next to them in
[`examples/`](examples).

## Usage

```
corbel render <page.html> -o <out.png> [--width N] [--height N] [--time]
corbel dump-dom <page.html>
corbel dump-style <page.html> [--width N]
corbel dump-layout <page.html> [--width N] [--height N]
```

- `render` writes a PNG. The width defaults to 800px. Without `--height` the
  image is as tall as the page (with a 600px viewport for `vh` units); with
  `--height` the viewport has that height and the image is cropped to it.
  `--time` prints the time spent in each stage.
- `dump-dom` prints the parsed DOM in the html5lib test format.
- `dump-style` prints each element with the computed properties that differ
  from their initial values.
- `dump-layout` prints the fragment tree with absolute coordinates (here for
  `<p>Hello</p>`; the body's margin collapses with the paragraph's):

```
viewport 0,0 800x600
  block <html> 0,0 800x50.63
    block <body> 8,16 784x18.63
      block <p> 8,16 784x18.63
        line 8,16 784x18.63
          text "Hello" 8,16 43.29x18.63
```

Images (`<img>` and CSS `url()`) are loaded from local PNG files relative to
the HTML file, or from `data:image/png;base64,` URLs. `<link rel=stylesheet>`
files are read from disk the same way.

As a library:

```rust
let page = corbel::Page::from_html("<p>Hello</p>", corbel::Options::default());
let png_bytes = page.render_png();
```

## Architecture

```
 HTML text
    │  corbel-html: tokenizer (WHATWG state machine) → tree builder
    ▼
 DOM ──────────────┐
    │              │  corbel-css: tokenizer → parser → rules, selectors
    │  <style>  ───┤
    ▼              ▼
 corbel-style: match selectors, cascade, inherit, compute values
    │
    ▼
 corbel-layout: box tree → block / inline / flex / table layout → fragments
    │                          ▲
    │                          │ corbel-text: TrueType parser, metrics, shaping
    ▼                          │
 corbel-paint: display list → rasterizer (+ glyph bitmaps) → PNG encoder
    │
    ▼
 PNG file
```

| Crate | What it contains |
|-------|------------------|
| `corbel-html` | HTML tokenizer, named and numeric character references, tree builder with the common insertion modes, arena DOM and tree dump |
| `corbel-css` | CSS Syntax Level 3 tokenizer and parser, selectors with specificity and matching, media queries, color and length parsing including `calc()` |
| `corbel-style` | User-agent stylesheet, cascade, inheritance, shorthand expansion and computed values |
| `corbel-text` | TrueType parser, anti-aliased scanline rasterizer, the bundled DejaVu fonts, glyph cache, text measurement with kerning |
| `corbel-layout` | Box tree generation, block, inline, flex and table layout, floats, positioning, the fragment tree and its dump |
| `corbel-paint` | Display list, software canvas, gradients, borders, shadows, images, DEFLATE/zlib, CRC-32 and PNG encoder and decoder |
| `corbel` | The `Page` API and the command line tool |

[docs/internals.md](docs/internals.md) explains each stage in more detail.

## Supported CSS

| Area | Supported |
|------|-----------|
| Selectors | type, `*`, `.class`, `#id`, attributes (`=`, `~=`, `\|=`, `^=`, `$=`, `*=`, `i` flag), descendant, `>`, `+`, `~`, `:first-child`, `:last-child`, `:only-child`, `:nth-child()`, `:nth-last-child()`, `:*-of-type`, `:not()`, `:is()`, `:where()`, `:root`, `:empty`, `:link`, `:checked`, `:disabled`; `:hover` and other dynamic states never match; `::before` and `::after` with `content` |
| Cascade | user-agent, author and inline origins, `!important`, specificity, source order, presentational attributes (`width`, `bgcolor`, `align`...), `inherit`, `initial`, `unset` |
| At-rules | `@media` with media types, `min-`/`max-width`, `min-`/`max-height`, `orientation`; other at-rules are skipped |
| Units | `px`, `em`, `rem`, `%`, `vw`, `vh`, `vmin`, `vmax`, `pt`, `pc`, `in`, `cm`, `mm`, `ex`/`ch` (as 0.5em), `calc()` with `+ - * /` |
| Colors | named colors, `#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`, `rgb()`/`rgba()`, `hsl()`/`hsla()`, `transparent`, `currentColor` |
| Box model | `width`, `height`, `min-*`, `max-*`, `margin` (with `auto`), `padding`, `border-*` (solid, dashed, dotted, double, inset, outset, groove, ridge), `border-radius`, `box-sizing`, `aspect-ratio` (images) |
| Display | `block`, `inline`, `inline-block`, `flex`, `inline-flex`, `list-item`, `table` and its parts, `flow-root`, `contents`, `none` |
| Block layout | margin collapsing (siblings, parent/child, empty blocks), block formatting contexts, `float`, `clear`, `overflow: hidden` clipping |
| Inline layout | line breaking at spaces and hyphens, `white-space` (all values), `text-align` (including `justify`), `line-height`, `vertical-align`, `text-indent`, `letter-spacing`, `word-spacing`, `text-transform`, `text-decoration` |
| Flexbox | `flex-direction`, `flex-wrap`, `justify-content`, `align-items`, `align-self`, `align-content`, `flex-grow`, `flex-shrink`, `flex-basis`, `flex`, `order`, `gap`, auto margins |
| Tables | automatic column widths, `colspan`, `rowspan`, captions, `border-spacing`, a simple `border-collapse: collapse`, `vertical-align` in cells |
| Positioning | `relative`, `absolute`, `fixed` (relative to the first viewport), `sticky` (treated as static), `top`/`right`/`bottom`/`left`, `inset`, `z-index` |
| Backgrounds | `background-color`, `background-image` with PNG `url()`, `linear-gradient()`, `repeating-linear-gradient()`, `radial-gradient()` (centered circle only), `background-repeat`, `background-position`, `background-size` |
| Effects | `box-shadow` (outer and inset, blur, spread), `opacity`, `outline`, `visibility` |
| Fonts | `font-family` mapped to sans-serif, serif or monospace, `font-size` (keywords too), `font-weight`, `font-style`, `font` shorthand |
| Lists | `list-style-type` (disc, circle, square, decimal, alpha, roman...), `list-style-position`, `<ol start>`, `<li value>` |
| Images | `<img>` with PNG files, intrinsic size and aspect ratio, `object-fit`, rounded corners |

### Not supported

- JavaScript and the DOM API.
- Grid layout (`display: grid` is laid out as a block).
- Transforms, filters, animations, transitions.
- Web fonts and system fonts: every family maps to one of the bundled
  DejaVu faces. Bold and italic serif and monospace text is synthesized.
- Text shaping beyond advances and pair kerning: no ligatures, no complex
  scripts, no right-to-left text, no hyphenation.
- JPEG, GIF, WebP and SVG images. Only PNG is decoded.
- `position: sticky` behavior, scrolling, `::first-line`, `::first-letter`,
  `::marker` styling, counters, CSS variables (`var()`), `@font-face`,
  `@import`, `@supports`.
- Percentage `border-radius` on the vertical axis (elliptical corners), and
  rounded clipping for `overflow: hidden`.
- Fixed table layout; `border-collapse` is approximated by overlapping cell
  borders.
- Network loading. Only local files and data URLs are read.

## Testing

```sh
cargo test --workspace
```

There are 191 tests:

- tokenizer and tree-builder cases written in the html5lib format
  (`crates/html/tests`);
- CSS tokenizer, parser, selector matching and specificity, color and length
  parsing (`crates/css/tests`);
- cascade, inheritance and computed values (`crates/style/tests`);
- font parsing, metrics and glyph rasterization against the bundled fonts
  (`crates/text/tests`);
- DEFLATE and zlib round trips through the own inflater, streams and PNG
  files produced by another implementation (Python's `zlib`), and canvas
  tests (`crates/paint/tests`);
- layout geometry checked through the layout tree (`crates/corbel/tests/layout.rs`);
- golden image tests (`crates/corbel/tests/golden.rs`): pages in
  `crates/corbel/tests/golden/` are rendered and compared with checked-in
  PNGs. A pixel counts as different if a channel differs by more than 24, and
  a test fails if more than 0.5% of pixels differ. Run with
  `CORBEL_UPDATE_GOLDEN=1` to regenerate the references;
- a robustness test that feeds randomly damaged HTML and CSS, random bytes,
  very deep nesting and extreme values through the whole pipeline and only
  requires that nothing panics. `CORBEL_FUZZ_ITERS=5000` runs more cases;
- command line tests that run the `corbel` binary.

CI runs formatting, clippy with `-D warnings`, the tests on Linux, macOS and
Windows with stable Rust and on Linux with Rust 1.82 (the minimum supported
version), and renders the examples.

## Performance

Measured with `scripts/bench.sh 21` (median of 21 runs, release build) on an
Apple M1 laptop that was also running other work at the time (load average
around 18), so treat these as rough numbers:

| Page | Output | Parse + style + layout | Paint | PNG encode |
|------|--------|-----------------------:|------:|-----------:|
| `examples/blog.html` | 800x1510 | 4.4 ms | 42.8 ms | 39.3 ms |
| `examples/dashboard.html` | 800x686 | 1.9 ms | 14.9 ms | 17.8 ms |
| `examples/pricing.html` | 800x742 | 1.7 ms | 15.3 ms | 19.0 ms |

The blog article repeated ten times (800x13785 output) takes about 10 ms to
lay out, about 400 ms to paint and about 375 ms to encode. Painting uses
32-bit float pixels and full-area masks for shadows and rounded shapes, and
the PNG encoder is single threaded; both are the obvious places to speed up.

## Status and roadmap

corbel renders ordinary static pages: articles, dashboards built with
flexbox, simple tables and forms. Pages that depend on scripts, grid layout
or web fonts will look different from a browser.

Possible next steps:

1. A JavaScript engine hookup, starting with a small DOM API so pages can
   change the tree before layout.
2. CSS grid layout.
3. Incremental layout: keep the box tree and only re-lay out dirty subtrees.
4. GPU painting, or at least tiled and parallel rasterization on the CPU.
5. Text shaping with HarfBuzz-like features: GSUB ligatures, GPOS kerning,
   bidirectional text and font fallback across more faces.

## License

corbel is released under the MIT license, see [LICENSE](LICENSE).

The bundled DejaVu fonts in [`fonts/`](fonts) are under the Bitstream Vera
and Arev font licenses with public domain changes; see
[fonts/LICENSE-DejaVu.txt](fonts/LICENSE-DejaVu.txt).
