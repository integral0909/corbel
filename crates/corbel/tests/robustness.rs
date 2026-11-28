//! Feeds randomly damaged HTML and CSS through the whole pipeline and
//! requires that nothing panics.

use corbel::{Options, Page};

/// Deterministic xorshift generator so failures are reproducible.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

const SEED_PAGE: &str = r#"<!DOCTYPE html><html><head><title>t &amp; u</title>
<style>
body { margin: 8px; font: 14px/1.4 sans-serif; }
.f { display: flex; gap: 4px; flex-wrap: wrap; justify-content: space-between; }
.f > div { flex: 1 1 60px; padding: 4px; border: 1px solid #ccc; border-radius: 4px; }
.abs { position: absolute; top: 10px; right: 10px; width: 30px; height: 30px; background: rgba(0,0,0,.4); }
.rel { position: relative; left: 3px; z-index: 2; opacity: .8; }
table { border-collapse: collapse; } td { border: 1px solid; padding: 2px 4px; }
ul li:nth-child(2n+1) { color: hsl(200, 50%, 40%); }
p::before { content: "> "; }
.fl { float: left; width: 40px; height: 40px; margin: 0 4px 4px 0; background: linear-gradient(45deg, red, blue); }
pre { white-space: pre-wrap; background: #eee; }
.shadow { box-shadow: 0 2px 6px rgba(0,0,0,.3), inset 0 0 2px red; }
@media (max-width: 300px) { .f { flex-direction: column; } }
</style></head>
<body>
<h1 class=rel>Title <small>sub</small></h1>
<div class=f><div>one</div><div class=shadow>two <b>bold <i>both</i></b></div><div style="flex:2">three</div></div>
<p><span class=fl></span>Some text that wraps around a float, with <a href=#>a link</a> and <code>code</code>.</p>
<ul><li>a<li>b<li>c</ul><ol start=5><li>x<li>y</ol>
<table><tr><td>1<td colspan=2>2<tr><td rowspan=2>3<td>4<td>5<tr><td>6<td>7</table>
<pre>  pre   text
next	line</pre>
<div class=abs></div>
<img src="missing.png" alt="missing image" width=20 height=20>
<input value="input"> <button>Go</button> <select><option>one</select>
</body></html>"#;

const NOISE: &[&str] = &[
    "<",
    ">",
    "</",
    "/>",
    "\"",
    "'",
    "=",
    "&",
    "&amp",
    "&#",
    "&#x",
    ";",
    "{",
    "}",
    ":",
    "(",
    ")",
    "<div>",
    "</div>",
    "<p>",
    "<table>",
    "<td>",
    "<tr>",
    "</table>",
    "<li>",
    "<b>",
    "</i>",
    "<!--",
    "-->",
    "<script>",
    "</style>",
    "<style>",
    "<svg>",
    "<![CDATA[",
    "\0",
    "\u{FFFD}",
    "display:flex;",
    "position:absolute;",
    "float:right;",
    "width:-5px;",
    "calc(",
    "%",
    "em",
    "!important",
    "@media",
    "url(",
    "\\",
    "\n",
    " ",
    "\t",
    "9999999999",
    "-0",
    "1e40",
    "nan",
    "display:table-cell;",
    "display:inline-block;",
    "margin:auto;",
    "z-index:-1;",
    "∞",
    "white-space:pre;",
    "font-size:0;",
    "font-size:900px;",
    "line-height:-1;",
    "content:attr(x);",
];

fn mutate(rng: &mut Rng, base: &str) -> String {
    let mut s: Vec<char> = base.chars().collect();
    let edits = 1 + rng.below(12);
    for _ in 0..edits {
        if s.is_empty() {
            break;
        }
        let pos = rng.below(s.len());
        match rng.below(5) {
            0 => {
                s.remove(pos);
            }
            1 => {
                let n: Vec<char> = NOISE[rng.below(NOISE.len())].chars().collect();
                for (k, c) in n.into_iter().enumerate() {
                    s.insert(pos + k, c);
                }
            }
            2 => {
                let len = rng.below(40).min(s.len() - pos);
                let chunk: Vec<char> = s[pos..pos + len].to_vec();
                let at = rng.below(s.len());
                for (k, c) in chunk.into_iter().enumerate() {
                    s.insert(at + k, c);
                }
            }
            3 => {
                let len = rng.below(60).min(s.len() - pos);
                s.drain(pos..pos + len);
            }
            _ => {
                s[pos] = char::from_u32(rng.next() as u32 % 0x3000).unwrap_or('x');
            }
        }
    }
    s.into_iter().collect()
}

fn render(html: &str, width: u32) {
    let page = Page::from_html(
        html,
        Options {
            width,
            height: Some(240),
            base_dir: None,
        },
    );
    let _ = page.dump_dom();
    let _ = page.dump_style();
    let _ = page.dump_layout();
    let img = page.render();
    assert_eq!(img.rgba.len(), (img.width * img.height * 4) as usize);
}

#[test]
fn damaged_html_and_css_do_not_panic() {
    // CORBEL_FUZZ_ITERS raises the number of cases for longer local runs.
    let iters = std::env::var("CORBEL_FUZZ_ITERS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(250);
    let mut rng = Rng(0x00C0_4BE1);
    for i in 0..iters {
        let html = mutate(&mut rng, SEED_PAGE);
        let width = [120, 240, 320][i % 3];
        render(&html, width);
    }
}

#[test]
fn random_bytes_do_not_panic() {
    let mut rng = Rng(42);
    for _ in 0..100 {
        let len = rng.below(400);
        let mut s = String::new();
        for _ in 0..len {
            if rng.below(3) == 0 {
                s.push_str(NOISE[rng.below(NOISE.len())]);
            } else {
                s.push(char::from_u32(rng.next() as u32 % 0x250).unwrap_or('?'));
            }
        }
        render(&s, 200);
        // The same text as a stylesheet.
        render(
            &format!("<style>{s}</style><div class=a><p>text</p></div>"),
            200,
        );
    }
}

#[test]
fn deep_nesting_does_not_overflow() {
    let mut s = String::new();
    for _ in 0..3000 {
        s.push_str("<div><span>");
    }
    s.push_str("deep");
    render(&s, 200);
    let mut t = String::from("<table>");
    for _ in 0..300 {
        t.push_str("<tr><td><table>");
    }
    render(&t, 200);
}

#[test]
fn extreme_values_are_clamped() {
    render(
        "<div style='width:1e30px;height:1e30px;margin:-1e30px;font-size:1e9px;border:1e9px solid'>x</div>",
        100,
    );
    render(
        "<div style='display:flex;flex-wrap:wrap'>"
            .to_string()
            .as_str(),
        100,
    );
    let many: String = (0..2000).map(|i| format!("<span>{i} </span>")).collect();
    render(&many, 100);
}
