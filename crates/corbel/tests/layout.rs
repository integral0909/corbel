//! Layout tests: box geometry checked through the layout tree.

use corbel::{Options, Page};

fn page(html: &str, width: u32) -> Page {
    Page::from_html(
        html,
        Options {
            width,
            height: Some(600),
            base_dir: None,
        },
    )
}

/// (x, y, w, h) of the element with this id, rounded to 0.01px.
fn geom(p: &Page, id: &str) -> (f32, f32, f32, f32) {
    let n = p.element_by_id(id).unwrap_or_else(|| panic!("no #{id}"));
    let r = p
        .box_of(n)
        .unwrap_or_else(|| panic!("no box for #{id}\n{}", p.dump_layout()));
    let q = |v: f32| (v * 100.0).round() / 100.0;
    (q(r.x), q(r.y), q(r.w), q(r.h))
}

const RESET: &str = "<style>html,body{margin:0} body{font:16px/20px sans-serif}</style>";

#[test]
fn block_width_fills_container() {
    let p = page(
        &format!("{RESET}<div id=a style='margin:0 10px;padding:5px;border:2px solid'>x</div>"),
        400,
    );
    assert_eq!(geom(&p, "a"), (10.0, 0.0, 380.0, 34.0));
}

#[test]
fn explicit_width_and_auto_margins_center() {
    let p = page(
        &format!("{RESET}<div id=a style='width:200px;margin:0 auto;height:30px'></div>"),
        400,
    );
    assert_eq!(geom(&p, "a"), (100.0, 0.0, 200.0, 30.0));
}

#[test]
fn box_sizing_border_box() {
    let p = page(
        &format!("{RESET}<div id=a style='box-sizing:border-box;width:200px;padding:20px;border:5px solid;height:100px'></div>"),
        400,
    );
    assert_eq!(geom(&p, "a"), (0.0, 0.0, 200.0, 100.0));
}

#[test]
fn min_max_width() {
    let p = page(
        &format!("{RESET}<div id=a style='max-width:150px'>x</div><div id=b style='width:10px;min-width:60px'>y</div>"),
        400,
    );
    assert_eq!(geom(&p, "a").2, 150.0);
    assert_eq!(geom(&p, "b").2, 60.0);
}

#[test]
fn percentage_widths_and_heights() {
    let p = page(
        &format!("{RESET}<div style='width:300px;height:200px'><div id=a style='width:50%;height:25%'></div></div>"),
        400,
    );
    assert_eq!(geom(&p, "a"), (0.0, 0.0, 150.0, 50.0));
}

#[test]
fn sibling_margins_collapse() {
    let p = page(
        &format!("{RESET}<div id=a style='height:10px;margin-bottom:20px'></div><div id=b style='height:10px;margin-top:30px'></div>"),
        400,
    );
    assert_eq!(geom(&p, "b").1, 40.0);
}

#[test]
fn parent_child_top_margins_collapse() {
    let p = page(
        &format!("{RESET}<div id=a style='margin-top:10px'><div id=b style='margin-top:25px;height:5px'></div></div>"),
        400,
    );
    // The child's larger margin moves the parent.
    assert_eq!(geom(&p, "a").1, 25.0);
    assert_eq!(geom(&p, "b").1, 25.0);
}

#[test]
fn padding_prevents_margin_collapse() {
    let p = page(
        &format!("{RESET}<div id=a style='margin-top:10px;padding-top:1px'><div id=b style='margin-top:25px;height:5px'></div></div>"),
        400,
    );
    assert_eq!(geom(&p, "a").1, 10.0);
    assert_eq!(geom(&p, "b").1, 36.0);
}

#[test]
fn negative_margins_collapse_with_positive() {
    let p = page(
        &format!("{RESET}<div style='height:10px;margin-bottom:30px'></div><div id=b style='height:10px;margin-top:-10px'></div>"),
        400,
    );
    assert_eq!(geom(&p, "b").1, 30.0);
}

#[test]
fn empty_block_margins_collapse_through() {
    let p = page(
        &format!("{RESET}<div style='height:10px'></div><div style='margin:15px 0'></div><div id=c style='height:10px;margin-top:5px'></div>"),
        400,
    );
    assert_eq!(geom(&p, "c").1, 25.0);
}

#[test]
fn overflow_hidden_contains_child_margins() {
    let p = page(
        &format!("{RESET}<div id=a style='overflow:hidden'><div id=b style='margin-top:20px;height:10px'></div></div>"),
        400,
    );
    assert_eq!(geom(&p, "a"), (0.0, 0.0, 400.0, 30.0));
    assert_eq!(geom(&p, "b").1, 20.0);
}

#[test]
fn line_breaking_wraps_text() {
    let p = page(
        &format!("{RESET}<div id=a style='width:100px'>aaaa bbbb cccc dddd eeee ffff</div>"),
        400,
    );
    let (_, _, w, h) = geom(&p, "a");
    assert_eq!(w, 100.0);
    assert!(
        h >= 40.0 && h % 20.0 == 0.0,
        "height {h} should be whole lines"
    );
}

#[test]
fn nowrap_keeps_one_line() {
    let p = page(
        &format!(
            "{RESET}<div id=a style='width:50px;white-space:nowrap'>aaaa bbbb cccc dddd</div>"
        ),
        400,
    );
    assert_eq!(geom(&p, "a").3, 20.0);
}

#[test]
fn pre_preserves_newlines() {
    let p = page(
        &format!("{RESET}<pre id=a style='margin:0;font:16px/20px monospace'>a\nb\n\nc</pre>"),
        400,
    );
    assert_eq!(geom(&p, "a").3, 80.0);
}

#[test]
fn br_forces_line_breaks() {
    let p = page(
        &format!("{RESET}<p id=a style='margin:0'>one<br>two<br><br>four</p>"),
        400,
    );
    assert_eq!(geom(&p, "a").3, 80.0);
}

#[test]
fn line_height_sets_line_box_height() {
    let p = page(
        &format!("{RESET}<p id=a style='margin:0;line-height:40px'>one</p>"),
        400,
    );
    assert_eq!(geom(&p, "a").3, 40.0);
    let p = page(
        &format!("{RESET}<p id=a style='margin:0;line-height:2'>one</p>"),
        400,
    );
    assert_eq!(geom(&p, "a").3, 32.0);
}

#[test]
fn text_align_center_and_right() {
    let html = format!(
        "{RESET}<div style='width:300px;text-align:center'><span id=c>abc</span></div>
         <div style='width:300px;text-align:right'><span id=r>abc</span></div>"
    );
    let p = page(&html, 400);
    let (cx, _, cw, _) = geom(&p, "c");
    assert!((cx + cw / 2.0 - 150.0).abs() < 0.5, "{cx} {cw}");
    let (rx, _, rw, _) = geom(&p, "r");
    assert!((rx + rw - 300.0).abs() < 0.5);
}

#[test]
fn inline_block_is_atomic() {
    let p = page(
        &format!("{RESET}<div><span id=a style='display:inline-block;width:50px;height:30px'></span><span id=b style='display:inline-block;width:60px;height:10px'></span></div>"),
        400,
    );
    let a = geom(&p, "a");
    let b = geom(&p, "b");
    assert_eq!((a.2, a.3), (50.0, 30.0));
    assert_eq!(b.0, 50.0);
    // Bottom edges sit on the same baseline.
    assert!((a.1 + a.3 - (b.1 + b.3)).abs() < 0.01);
}

#[test]
fn shrink_to_fit_inline_block() {
    let p = page(
        &format!("{RESET}<span id=a style='display:inline-block;padding:0 5px'>hello</span>"),
        400,
    );
    let (_, _, w, _) = geom(&p, "a");
    assert!(w > 40.0 && w < 60.0, "{w}");
}

#[test]
fn flex_grow_distributes_space() {
    let p = page(
        &format!("{RESET}<div style='display:flex;width:400px'><div id=a style='flex:1'></div><div id=b style='flex:3'></div><div id=c style='width:100px'></div></div>"),
        400,
    );
    assert_eq!(geom(&p, "a").2, 75.0);
    assert_eq!(geom(&p, "b"), (75.0, 0.0, 225.0, 0.0));
    assert_eq!(geom(&p, "c").0, 300.0);
}

#[test]
fn flex_shrink_and_gap() {
    let p = page(
        &format!("{RESET}<div style='display:flex;width:300px;gap:20px'><div id=a style='width:200px;overflow:hidden'></div><div id=b style='width:200px;flex-shrink:3;overflow:hidden'></div></div>"),
        400,
    );
    // Overflow of 120px is removed in proportion to shrink * basis (1:3).
    assert_eq!(geom(&p, "a").2, 170.0);
    assert_eq!(geom(&p, "b"), (190.0, 0.0, 110.0, 0.0));
}

#[test]
fn flex_justify_and_align() {
    let html = format!(
        "{RESET}<div style='display:flex;width:300px;height:100px;justify-content:space-between;align-items:center'>
         <div id=a style='width:50px;height:20px'></div><div id=b style='width:50px;height:40px'></div><div id=c style='width:50px;height:60px'></div></div>"
    );
    let p = page(&html, 400);
    assert_eq!(geom(&p, "a"), (0.0, 40.0, 50.0, 20.0));
    assert_eq!(geom(&p, "b"), (125.0, 30.0, 50.0, 40.0));
    assert_eq!(geom(&p, "c"), (250.0, 20.0, 50.0, 60.0));
}

#[test]
fn flex_stretch_is_default() {
    let p = page(
        &format!("{RESET}<div style='display:flex;height:80px'><div id=a style='width:10px'></div></div>"),
        400,
    );
    assert_eq!(geom(&p, "a").3, 80.0);
}

#[test]
fn flex_wrap_makes_lines() {
    let html = format!(
        "{RESET}<div style='display:flex;flex-wrap:wrap;width:250px'>
         <div id=a style='width:100px;height:10px'></div><div id=b style='width:100px;height:20px'></div><div id=c style='width:100px;height:10px'></div></div>"
    );
    let p = page(&html, 400);
    assert_eq!(geom(&p, "b"), (100.0, 0.0, 100.0, 20.0));
    assert_eq!(geom(&p, "c"), (0.0, 20.0, 100.0, 10.0));
}

#[test]
fn flex_column_and_reverse() {
    let html = format!(
        "{RESET}<div style='display:flex;flex-direction:column;height:100px;justify-content:flex-end'>
         <div id=a style='height:10px'></div><div id=b style='height:20px'></div></div>
         <div style='display:flex;flex-direction:row-reverse;width:200px'><div id=c style='width:50px'></div><div id=d style='width:30px'></div></div>"
    );
    let p = page(&html, 400);
    assert_eq!(geom(&p, "a").1, 70.0);
    assert_eq!(geom(&p, "b").1, 80.0);
    assert_eq!(geom(&p, "c").0, 150.0);
    assert_eq!(geom(&p, "d").0, 120.0);
}

#[test]
fn flex_auto_margin_pushes_item() {
    let p = page(
        &format!("{RESET}<div style='display:flex;width:300px'><div id=a style='width:50px'></div><div id=b style='width:50px;margin-left:auto'></div></div>"),
        400,
    );
    assert_eq!(geom(&p, "b").0, 250.0);
}

#[test]
fn flex_order_property() {
    let p = page(
        &format!("{RESET}<div style='display:flex'><div id=a style='width:10px;order:2'></div><div id=b style='width:20px'></div></div>"),
        400,
    );
    assert_eq!(geom(&p, "b").0, 0.0);
    assert_eq!(geom(&p, "a").0, 20.0);
}

#[test]
fn relative_positioning_offsets() {
    let p = page(
        &format!("{RESET}<div id=a style='position:relative;left:10px;top:-5px;height:20px'></div><div id=b style='height:20px'></div>"),
        400,
    );
    assert_eq!(geom(&p, "a"), (10.0, -5.0, 400.0, 20.0));
    // Relative positioning does not affect siblings.
    assert_eq!(geom(&p, "b").1, 20.0);
}

#[test]
fn absolute_positioning_uses_containing_block() {
    let html = format!(
        "{RESET}<div style='height:50px'></div><div style='position:relative;margin-left:20px;width:200px;height:100px;border:5px solid'>
         <div id=a style='position:absolute;right:10px;bottom:10px;width:30px;height:20px'></div>
         <div id=b style='position:absolute;left:0;right:0;top:0;height:5px'></div></div>"
    );
    let p = page(&html, 400);
    // Containing block is the padding box: x 25..225, y 55..155.
    assert_eq!(geom(&p, "a"), (185.0, 125.0, 30.0, 20.0));
    assert_eq!(geom(&p, "b"), (25.0, 55.0, 200.0, 5.0));
}

#[test]
fn absolute_static_position_and_fixed() {
    let html = format!(
        "{RESET}<div style='height:30px'></div><div id=a style='position:absolute;width:10px;height:10px'></div>
         <div id=f style='position:fixed;top:5px;left:7px;width:10px;height:10px'></div>"
    );
    let p = page(&html, 400);
    assert_eq!(geom(&p, "a"), (0.0, 30.0, 10.0, 10.0));
    assert_eq!(geom(&p, "f"), (7.0, 5.0, 10.0, 10.0));
}

#[test]
fn absolute_auto_margins_center() {
    let html = format!(
        "{RESET}<div style='position:relative;width:200px;height:200px'><div id=a style='position:absolute;inset:0;margin:auto;width:50px;height:40px'></div></div>"
    );
    let p = page(&html, 400);
    assert_eq!(geom(&p, "a"), (75.0, 80.0, 50.0, 40.0));
}

#[test]
fn floats_shift_line_boxes() {
    let html = format!(
        "{RESET}<div style='width:300px'><div id=f style='float:left;width:100px;height:50px'></div><span id=t>text</span></div>"
    );
    let p = page(&html, 400);
    assert_eq!(geom(&p, "f"), (0.0, 0.0, 100.0, 50.0));
    assert_eq!(geom(&p, "t").0, 100.0);
}

#[test]
fn right_float_and_clear() {
    let html = format!(
        "{RESET}<div style='width:300px'><div id=f style='float:right;width:100px;height:50px'></div><div id=c style='clear:both;height:10px'></div></div>"
    );
    let p = page(&html, 400);
    assert_eq!(geom(&p, "f").0, 200.0);
    assert_eq!(geom(&p, "c").1, 50.0);
}

#[test]
fn bfc_root_contains_floats() {
    let html = format!(
        "{RESET}<div id=a style='overflow:hidden'><div style='float:left;width:10px;height:70px'></div></div>"
    );
    let p = page(&html, 400);
    assert_eq!(geom(&p, "a").3, 70.0);
}

#[test]
fn list_items_and_markers() {
    let p = page(
        &format!("{RESET}<ul id=u style='margin:0'><li id=a>one</li><li id=b>two</li></ul>"),
        400,
    );
    assert_eq!(geom(&p, "a"), (40.0, 0.0, 360.0, 20.0));
    assert_eq!(geom(&p, "b").1, 20.0);
    let dump = p.dump_layout();
    assert!(dump.contains("text \"\u{2022} \""), "{dump}");
    let p = page(
        &format!("{RESET}<ol start=3><li>a</li><li>b</li></ol>"),
        400,
    );
    assert!(p.dump_layout().contains("text \"4. \""));
}

#[test]
fn table_columns_share_width() {
    let html = format!(
        "{RESET}<table id=t style='border-spacing:0;width:300px'><tr><td id=a style='padding:0'>x</td><td id=b style='padding:0;width:200px'>y</td></tr>
         <tr><td id=c colspan=2 style='padding:0'>z</td></tr></table>"
    );
    let p = page(&html, 400);
    assert_eq!(geom(&p, "t").2, 300.0);
    let a = geom(&p, "a");
    let b = geom(&p, "b");
    assert!((a.2 + b.2 - 300.0).abs() < 0.01);
    assert!(b.2 >= 200.0);
    assert_eq!(geom(&p, "c").2, 300.0);
    assert_eq!(geom(&p, "c").1, a.1 + a.3);
}

#[test]
fn table_row_height_is_tallest_cell() {
    let html = format!(
        "{RESET}<table style='border-spacing:0'><tr><td id=a style='padding:0;height:50px'>x</td><td id=b style='padding:0'>y</td></tr></table>"
    );
    let p = page(&html, 400);
    assert_eq!(geom(&p, "b").3, 50.0);
}

#[test]
fn images_use_intrinsic_or_attribute_size() {
    let p = page(
        &format!("{RESET}<img id=a width=40 height=30><img id=b style='width:20px;height:10px'>"),
        400,
    );
    assert_eq!((geom(&p, "a").2, geom(&p, "a").3), (40.0, 30.0));
    assert_eq!(geom(&p, "b").0, 40.0);
}

#[test]
fn display_none_generates_no_box() {
    let p = page(
        &format!("{RESET}<div id=a style='display:none'>x</div><div id=b>y</div>"),
        400,
    );
    let n = p.element_by_id("a").unwrap();
    assert!(p.box_of(n).is_none());
    assert_eq!(geom(&p, "b").1, 0.0);
}

#[test]
fn em_rem_vw_units_in_layout() {
    let html = format!(
        "{RESET}<div id=a style='font-size:20px;width:10em;height:2rem'></div><div id=b style='width:50vw;height:10vh'></div>"
    );
    let p = page(&html, 400);
    assert_eq!(geom(&p, "a"), (0.0, 0.0, 200.0, 32.0));
    assert_eq!(geom(&p, "b"), (0.0, 32.0, 200.0, 60.0));
}

#[test]
fn layout_dump_format() {
    let p = page(&format!("{RESET}<p style='margin:0'>Hi</p>"), 200);
    let d = p.dump_layout();
    let lines: Vec<&str> = d.lines().collect();
    assert_eq!(lines[0], "viewport 0,0 200x600");
    assert_eq!(lines[1], "  block <html> 0,0 200x20");
    assert_eq!(lines[2], "    block <body> 0,0 200x20");
    assert_eq!(lines[3], "      block <p> 0,0 200x20");
    assert!(lines[4].starts_with("        line 0,0 200x20"));
    assert!(lines[5].starts_with("          text \"Hi\" 0,"));
}
