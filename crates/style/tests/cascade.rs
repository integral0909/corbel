//! Cascade, inheritance and computed value tests.

use corbel_style::{compute_styles, ComputedStyle, Styles};

fn styles(html: &str) -> (corbel_html::Document, Styles) {
    let doc = corbel_html::parse(html);
    let css = corbel_style::style_elements(&doc);
    let s = compute_styles(&doc, &css, (800.0, 600.0));
    (doc, s)
}

fn prop(html: &str, id: &str, name: &str) -> String {
    let (doc, s) = styles(html);
    let node = doc
        .descendants(doc.root())
        .find(|&n| doc.attr(n, "id") == Some(id))
        .unwrap_or_else(|| panic!("no #{id}"));
    let st: &ComputedStyle = s.get(node).unwrap();
    st.get(name).unwrap()
}

#[test]
fn ua_defaults() {
    let h = "<body id=b><p id=p>x</p><span id=s>y</span><h1 id=h>t</h1><head id=hd>";
    assert_eq!(prop(h, "b", "margin-top"), "8px");
    assert_eq!(prop(h, "p", "display"), "block");
    assert_eq!(prop(h, "p", "margin-top"), "16px");
    assert_eq!(prop(h, "s", "display"), "inline");
    assert_eq!(prop(h, "h", "font-size"), "32px");
    assert_eq!(prop(h, "h", "font-weight"), "700");
    assert_eq!(prop(h, "h", "margin-top"), "21.44px");
}

#[test]
fn specificity_and_order() {
    let h = "<style>p{color:red} .a{color:green} p{color:blue} #x{color:#123456} .a.b{color:yellow}</style>
             <p id=x class='a b'>1</p><p id=y class=a>2</p><p id=z>3</p><p id=w class='a b'>4</p>";
    assert_eq!(prop(h, "x", "color"), "rgb(18, 52, 86)");
    assert_eq!(prop(h, "y", "color"), "rgb(0, 128, 0)");
    assert_eq!(prop(h, "z", "color"), "rgb(0, 0, 255)");
    assert_eq!(prop(h, "w", "color"), "rgb(255, 255, 0)");
}

#[test]
fn important_and_inline() {
    let h = "<style>#a{color:red} p{color:green!important} #c{color:red!important}</style>
             <p id=a style='color:blue'>1</p>
             <p id=b style='color:blue'>2</p>
             <p id=c style='color:blue !important'>3</p>
             <div id=d style='color: purple'>4</div>";
    // inline beats id selectors, but not author !important
    assert_eq!(prop(h, "a", "color"), "rgb(0, 128, 0)");
    assert_eq!(prop(h, "b", "color"), "rgb(0, 128, 0)");
    // inline !important beats author !important
    assert_eq!(prop(h, "c", "color"), "rgb(0, 0, 255)");
    assert_eq!(prop(h, "d", "color"), "rgb(128, 0, 128)");
}

#[test]
fn author_beats_ua_and_ua_important_is_rare() {
    let h = "<style>p{margin:0} b{font-weight:normal}</style><p id=p>x <b id=b>y</b></p>";
    assert_eq!(prop(h, "p", "margin-top"), "0px");
    assert_eq!(prop(h, "b", "font-weight"), "400");
}

#[test]
fn inheritance() {
    let h = "<style>div{color:red; font-size:20px; border:1px solid; padding:3px}</style>
             <div><p id=p>x</p></div>";
    assert_eq!(prop(h, "p", "color"), "rgb(255, 0, 0)");
    assert_eq!(prop(h, "p", "font-size"), "20px");
    // border and padding are not inherited
    assert_eq!(prop(h, "p", "border-top-width"), "0px");
    assert_eq!(prop(h, "p", "padding-top"), "0px");
}

#[test]
fn inherit_initial_unset_keywords() {
    let h = "<style>div{border:2px solid blue; color:red} p{border-top-width:inherit; border-style:solid} 
             span{color:initial} i{color:unset} em{margin:inherit}</style>
             <div style='margin:7px'><p id=p>x <span id=s>s</span> <i id=i>i</i><em id=e>e</em></p></div>";
    assert_eq!(prop(h, "p", "border-top-width"), "2px");
    assert_eq!(prop(h, "p", "border-left-width"), "3px");
    assert_eq!(prop(h, "s", "color"), "rgb(0, 0, 0)");
    assert_eq!(prop(h, "i", "color"), "rgb(255, 0, 0)");
    assert_eq!(prop(h, "e", "margin-left"), "0px");
}

#[test]
fn em_rem_percent_and_viewport_units() {
    let h = "<style>html{font-size:10px} div{font-size:2em; width:50%; margin-left:1.5em; padding-top:2rem; height:10vh; min-width:10vw}
             p{font-size:150%; text-indent:2em; line-height:1.5em}</style>
             <div id=d><p id=p>x</p></div>";
    assert_eq!(prop(h, "d", "font-size"), "20px");
    assert_eq!(prop(h, "d", "width"), "50%");
    assert_eq!(prop(h, "d", "margin-left"), "30px");
    assert_eq!(prop(h, "d", "padding-top"), "20px");
    assert_eq!(prop(h, "d", "height"), "60px");
    assert_eq!(prop(h, "d", "min-width"), "80px");
    assert_eq!(prop(h, "p", "font-size"), "30px");
    assert_eq!(prop(h, "p", "text-indent"), "60px");
    assert_eq!(prop(h, "p", "line-height"), "45px");
}

#[test]
fn em_uses_own_font_size_regardless_of_order() {
    let h = "<style>p{margin-top:1em; font-size:30px}</style><p id=p>x</p>";
    assert_eq!(prop(h, "p", "margin-top"), "30px");
}

#[test]
fn pt_and_calc() {
    let h = "<style>p{font-size:12pt; width:calc(100% - 2em)}</style><p id=p>x</p>";
    assert_eq!(prop(h, "p", "font-size"), "16px");
    assert_eq!(prop(h, "p", "width"), "calc(100% + -32px)");
}

#[test]
fn margin_padding_shorthands() {
    let h = "<style>#a{margin:1px 2px} #b{margin:1px 2px 3px} #c{padding:1px 2px 3px 4px} #d{margin:0 auto}</style>
             <p id=a></p><p id=b></p><p id=c></p><p id=d></p>";
    assert_eq!(prop(h, "a", "margin-left"), "2px");
    assert_eq!(prop(h, "a", "margin-bottom"), "1px");
    assert_eq!(prop(h, "b", "margin-left"), "2px");
    assert_eq!(prop(h, "b", "margin-bottom"), "3px");
    assert_eq!(prop(h, "c", "padding-left"), "4px");
    assert_eq!(prop(h, "d", "margin-right"), "auto");
}

#[test]
fn border_shorthand_and_currentcolor() {
    let h = "<style>#a{color:green; border:2px dashed} #b{border-left:thick solid #f00; border-color:blue}
             #c{border-bottom:1px solid currentColor; color:red}</style>
             <p id=a></p><p id=b></p><p id=c></p>";
    assert_eq!(prop(h, "a", "border-top-style"), "dashed");
    assert_eq!(prop(h, "a", "border-top-color"), "rgb(0, 128, 0)");
    assert_eq!(prop(h, "b", "border-left-width"), "5px");
    assert_eq!(prop(h, "b", "border-left-color"), "rgb(0, 0, 255)");
    assert_eq!(prop(h, "b", "border-top-width"), "0px");
    assert_eq!(prop(h, "c", "border-bottom-color"), "rgb(255, 0, 0)");
}

#[test]
fn background_shorthand() {
    let h = "<style>#a{background:#eee url(x.png) no-repeat center / cover} #b{background: linear-gradient(to right, red, blue 80%)}
             #c{background-color:red; background:none}</style><p id=a></p><p id=b></p><p id=c></p>";
    assert_eq!(prop(h, "a", "background-color"), "rgb(238, 238, 238)");
    assert_eq!(prop(h, "a", "background-image"), "url(x.png)");
    assert_eq!(prop(h, "a", "background-repeat"), "no-repeat");
    assert_eq!(prop(h, "a", "background-position"), "50% 50%");
    assert_eq!(prop(h, "a", "background-size"), "cover");
    assert_eq!(
        prop(h, "b", "background-image"),
        "linear-gradient(90deg, rgb(255, 0, 0), rgb(0, 0, 255) 80%)"
    );
    assert_eq!(prop(h, "c", "background-color"), "rgba(0, 0, 0, 0)");
}

#[test]
fn font_shorthand() {
    let h = "<style>p{font: italic bold 12px/30px Georgia, \"Times New Roman\", serif}
             div{font: 20px sans-serif; line-height: 2}</style><p id=p></p><div id=d></div>";
    assert_eq!(prop(h, "p", "font-style"), "italic");
    assert_eq!(prop(h, "p", "font-weight"), "700");
    assert_eq!(prop(h, "p", "font-size"), "12px");
    assert_eq!(prop(h, "p", "line-height"), "30px");
    assert_eq!(
        prop(h, "p", "font-family"),
        "Georgia, Times New Roman, serif"
    );
    assert_eq!(prop(h, "d", "line-height"), "2");
}

#[test]
fn flex_shorthand() {
    let h = "<style>#a{flex:1} #b{flex:none} #c{flex:2 0 100px} #d{flex:auto} #e{flex: 1 1 0%}
             #f{display:flex; flex-flow: column wrap; gap: 4px 8px}</style>
             <p id=a></p><p id=b></p><p id=c></p><p id=d></p><p id=e></p><p id=f></p>";
    assert_eq!(prop(h, "a", "flex-grow"), "1");
    assert_eq!(prop(h, "a", "flex-basis"), "0px");
    assert_eq!(prop(h, "b", "flex-shrink"), "0");
    assert_eq!(prop(h, "b", "flex-basis"), "auto");
    assert_eq!(prop(h, "c", "flex-grow"), "2");
    assert_eq!(prop(h, "c", "flex-shrink"), "0");
    assert_eq!(prop(h, "c", "flex-basis"), "100px");
    assert_eq!(prop(h, "d", "flex-basis"), "auto");
    assert_eq!(prop(h, "e", "flex-basis"), "0px");
    assert_eq!(prop(h, "f", "flex-direction"), "column");
    assert_eq!(prop(h, "f", "flex-wrap"), "wrap");
    assert_eq!(prop(h, "f", "row-gap"), "4px");
    assert_eq!(prop(h, "f", "column-gap"), "8px");
}

#[test]
fn invalid_declarations_are_ignored() {
    let h = "<style>p{color:red; color:notacolor; width:-5px; padding:-1px; margin: 1px 2px 3px 4px 5px}</style><p id=p></p>";
    assert_eq!(prop(h, "p", "color"), "rgb(255, 0, 0)");
    assert_eq!(prop(h, "p", "width"), "auto");
    assert_eq!(prop(h, "p", "padding-top"), "0px");
    assert_eq!(prop(h, "p", "margin-top"), "16px");
}

#[test]
fn blockification() {
    let h = "<style>.f{display:flex} span{float:left} i{position:absolute; float:right}</style>
             <div class=f><span id=a>x</span><b id=b>y</b></div><span id=c>z</span><i id=i>q</i>";
    assert_eq!(prop(h, "a", "display"), "block");
    assert_eq!(prop(h, "b", "display"), "block");
    assert_eq!(prop(h, "c", "display"), "block");
    assert_eq!(prop(h, "i", "float"), "none");
}

#[test]
fn colors_hsl_rgba() {
    let h = "<style>#a{color:hsl(120,100%,25%)} #b{background-color:rgba(0,0,0,.5)} #c{color:#ABCDEF80}</style>
             <p id=a></p><p id=b></p><p id=c></p>";
    assert_eq!(prop(h, "a", "color"), "rgb(0, 128, 0)");
    assert_eq!(prop(h, "b", "background-color"), "rgba(0, 0, 0, 0.5)");
    assert_eq!(prop(h, "c", "color"), "rgba(171, 205, 239, 0.5)");
}

#[test]
fn media_queries_apply_to_viewport() {
    let h = "<style>p{color:red} @media (max-width: 900px){ p{color:blue} } @media (min-width: 1000px){ p{color:green} }</style><p id=p></p>";
    assert_eq!(prop(h, "p", "color"), "rgb(0, 0, 255)");
}

#[test]
fn pseudo_elements_get_styles() {
    let h = "<style>p::before{content:'> '; color:red} p::after{color:blue}</style><p id=p>x</p>";
    let (doc, s) = styles(h);
    let p = doc.find_element("p").unwrap();
    let b = s.before.get(&p).expect("before style");
    assert_eq!(b.get("content").unwrap(), "\"> \"");
    assert_eq!(b.get("color").unwrap(), "rgb(255, 0, 0)");
    // ::after without content generates nothing
    assert!(!s.after.contains_key(&p));
}

#[test]
fn presentational_attributes() {
    let h = "<table id=t width=300 bgcolor=#eee><tr><td id=c align=right>x</td></tr></table><img id=i width=40 height=30>";
    assert_eq!(prop(h, "t", "width"), "300px");
    assert_eq!(prop(h, "t", "background-color"), "rgb(238, 238, 238)");
    assert_eq!(prop(h, "c", "text-align"), "right");
    assert_eq!(prop(h, "i", "height"), "30px");
}

#[test]
fn box_shadow_and_radius() {
    let h = "<style>p{box-shadow: 0 2px 4px rgba(0,0,0,.2), inset 1px 1px red; border-radius: 4px 8px; color: blue}
             div{box-shadow: 1px 1px 2px}</style><p id=p></p><div id=d></div>";
    assert_eq!(
        prop(h, "p", "box-shadow"),
        "0px 2px 4px 0px rgba(0, 0, 0, 0.2), inset 1px 1px 0px 0px rgb(255, 0, 0)"
    );
    assert_eq!(prop(h, "p", "border-top-right-radius"), "8px");
    assert_eq!(prop(h, "p", "border-bottom-right-radius"), "4px");
    assert_eq!(prop(h, "d", "box-shadow"), "1px 1px 2px 0px rgb(0, 0, 0)");
}

#[test]
fn dump_lists_non_initial_values() {
    let (doc, s) = styles("<p style='color:red'>x</p>");
    let d = corbel_style::dump_styles(&doc, &s);
    assert!(d.contains("p\n"), "{d}");
    assert!(d.contains("color: rgb(255, 0, 0)"), "{d}");
}
