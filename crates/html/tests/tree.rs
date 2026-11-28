//! Tree construction cases written in the html5lib `#document` format.

fn check(input: &str, expected: &str) {
    let doc = corbel_html::parse(input);
    let got = doc.dump();
    let want: String = expected
        .lines()
        .map(|l| l.trim_start())
        .filter(|l| !l.is_empty())
        .map(|l| format!("{l}\n"))
        .collect();
    // The expected text is written with "|" followed by the real indentation.
    assert_eq!(got, want, "input: {input:?}\n--- got ---\n{got}");
}

#[test]
fn implied_html_head_body() {
    check(
        "Hello",
        r#"
        | <html>
        |   <head>
        |   <body>
        |     "Hello"
        "#,
    );
}

#[test]
fn doctype_and_comments() {
    check(
        "<!DOCTYPE html><!--a--><html><head></head><body></body></html><!--b-->",
        r#"
        | <!DOCTYPE html>
        | <!-- a -->
        | <html>
        |   <head>
        |   <body>
        | <!-- b -->
        "#,
    );
}

#[test]
fn head_elements_and_whitespace() {
    check(
        "<!doctype html><title>T &amp; U</title><meta charset=utf-8>\n<p>x",
        r#"
        | <!DOCTYPE html>
        | <html>
        |   <head>
        |     <title>
        |       "T & U"
        |     <meta>
        |       charset="utf-8"
        |     "
"
        |   <body>
        |     <p>
        |       "x"
        "#,
    );
}

#[test]
fn implied_p_end() {
    check(
        "<p>One<p>Two<div>Three</div>",
        r#"
        | <html>
        |   <head>
        |   <body>
        |     <p>
        |       "One"
        |     <p>
        |       "Two"
        |     <div>
        |       "Three"
        "#,
    );
}

#[test]
fn stray_end_p_creates_empty_p() {
    check(
        "<body></p>x",
        r#"
        | <html>
        |   <head>
        |   <body>
        |     <p>
        |     "x"
        "#,
    );
}

#[test]
fn implied_li_and_dd() {
    check(
        "<ul><li>a<li>b</ul><dl><dt>t<dd>d</dl>",
        r#"
        | <html>
        |   <head>
        |   <body>
        |     <ul>
        |       <li>
        |         "a"
        |       <li>
        |         "b"
        |     <dl>
        |       <dt>
        |         "t"
        |       <dd>
        |         "d"
        "#,
    );
}

#[test]
fn nested_list_li_does_not_close_outer() {
    check(
        "<ul><li>a<ul><li>b</ul>c</ul>",
        r#"
        | <html>
        |   <head>
        |   <body>
        |     <ul>
        |       <li>
        |         "a"
        |         <ul>
        |           <li>
        |             "b"
        |         "c"
        "#,
    );
}

#[test]
fn headings_close_each_other() {
    check(
        "<h1>a<h2>b",
        r#"
        | <html>
        |   <head>
        |   <body>
        |     <h1>
        |       "a"
        |     <h2>
        |       "b"
        "#,
    );
}

#[test]
fn void_elements() {
    check(
        "<p>a<br>b<img src=x>c<hr>d",
        r#"
        | <html>
        |   <head>
        |   <body>
        |     <p>
        |       "a"
        |       <br>
        |       "b"
        |       <img>
        |         src="x"
        |       "c"
        |     <hr>
        |     "d"
        "#,
    );
}

#[test]
fn misnested_formatting_adoption_agency() {
    check(
        "<b>1<i>2</b>3</i>",
        r#"
        | <html>
        |   <head>
        |   <body>
        |     <b>
        |       "1"
        |       <i>
        |         "2"
        |     <i>
        |       "3"
        "#,
    );
}

#[test]
fn adoption_agency_with_block() {
    check(
        "<a>1<p>2</a>3</p>",
        r#"
        | <html>
        |   <head>
        |   <body>
        |     <a>
        |       "1"
        |     <p>
        |       <a>
        |         "2"
        |       "3"
        "#,
    );
}

#[test]
fn formatting_reconstructed_in_new_paragraph() {
    check(
        "<p><b>x<p>y",
        r#"
        | <html>
        |   <head>
        |   <body>
        |     <p>
        |       <b>
        |         "x"
        |     <p>
        |       <b>
        |         "y"
        "#,
    );
}

#[test]
fn nested_a_closes_previous() {
    check(
        "<a href=1>x<a href=2>y",
        r#"
        | <html>
        |   <head>
        |   <body>
        |     <a>
        |       href="1"
        |       "x"
        |     <a>
        |       href="2"
        |       "y"
        "#,
    );
}

#[test]
fn table_implied_tbody_and_tr() {
    check(
        "<table><td>a<td>b<tr><td>c</table>",
        r#"
        | <html>
        |   <head>
        |   <body>
        |     <table>
        |       <tbody>
        |         <tr>
        |           <td>
        |             "a"
        |           <td>
        |             "b"
        |         <tr>
        |           <td>
        |             "c"
        "#,
    );
}

#[test]
fn table_with_thead_caption() {
    check(
        "<table><caption>C</caption><thead><tr><th>H<tbody><tr><td>D</table>",
        r#"
        | <html>
        |   <head>
        |   <body>
        |     <table>
        |       <caption>
        |         "C"
        |       <thead>
        |         <tr>
        |           <th>
        |             "H"
        |       <tbody>
        |         <tr>
        |           <td>
        |             "D"
        "#,
    );
}

#[test]
fn foster_parenting_text_and_elements() {
    check(
        "<table>x<tr><td>y</td></tr><b>z</b></table>",
        r#"
        | <html>
        |   <head>
        |   <body>
        |     "x"
        |     <b>
        |       "z"
        |     <table>
        |       <tbody>
        |         <tr>
        |           <td>
        |             "y"
        "#,
    );
}

#[test]
fn table_whitespace_stays_in_table() {
    check(
        "<table> <tr> <td>a</td> </tr> </table>",
        r#"
        | <html>
        |   <head>
        |   <body>
        |     <table>
        |       " "
        |       <tbody>
        |         <tr>
        |           " "
        |           <td>
        |             "a"
        |           " "
        |         " "
        "#,
    );
}

#[test]
fn colgroup_implied() {
    check(
        "<table><col><tr><td>a</table>",
        r#"
        | <html>
        |   <head>
        |   <body>
        |     <table>
        |       <colgroup>
        |         <col>
        |       <tbody>
        |         <tr>
        |           <td>
        |             "a"
        "#,
    );
}

#[test]
fn p_is_closed_by_table() {
    check(
        "<!doctype html><p>a<table></table>",
        r#"
        | <!DOCTYPE html>
        | <html>
        |   <head>
        |   <body>
        |     <p>
        |       "a"
        |     <table>
        "#,
    );
}

#[test]
fn script_and_style_content_is_raw() {
    check(
        "<style>a<b{}</style><script>x</p></script>",
        r#"
        | <html>
        |   <head>
        |     <style>
        |       "a<b{}"
        |     <script>
        |       "x</p>"
        |   <body>
        "#,
    );
}

#[test]
fn textarea_and_pre_drop_leading_newline() {
    check(
        "<pre>\nx</pre><textarea>\n<b></textarea>",
        r#"
        | <html>
        |   <head>
        |   <body>
        |     <pre>
        |       "x"
        |     <textarea>
        |       "<b>"
        "#,
    );
}

#[test]
fn select_options() {
    check(
        "<select><option>a<option>b<optgroup><option>c</select>d",
        r#"
        | <html>
        |   <head>
        |   <body>
        |     <select>
        |       <option>
        |         "a"
        |       <option>
        |         "b"
        |       <optgroup>
        |         <option>
        |           "c"
        |     "d"
        "#,
    );
}

#[test]
fn content_after_body_goes_back_into_body() {
    check(
        "<body>a</body>b</html>c",
        r#"
        | <html>
        |   <head>
        |   <body>
        |     "abc"
        "#,
    );
}

#[test]
fn second_body_merges_attributes() {
    check(
        "<body a=1><body a=2 b=3>",
        r#"
        | <html>
        |   <head>
        |   <body>
        |     a="1"
        |     b="3"
        "#,
    );
}

#[test]
fn unknown_end_tag_ignored_and_any_other_end_tag() {
    check(
        "<div><span>a</div></span>b",
        r#"
        | <html>
        |   <head>
        |   <body>
        |     <div>
        |       <span>
        |         "a"
        |     "b"
        "#,
    );
}

#[test]
fn self_closing_div_is_not_void() {
    check(
        "<div/>x",
        r#"
        | <html>
        |   <head>
        |   <body>
        |     <div>
        |       "x"
        "#,
    );
}

#[test]
fn quirks_mode_detection() {
    use corbel_html::QuirksMode;
    assert_eq!(
        corbel_html::parse("<!DOCTYPE html>").quirks,
        QuirksMode::NoQuirks
    );
    assert_eq!(corbel_html::parse("<p>").quirks, QuirksMode::Quirks);
    assert_eq!(
        corbel_html::parse("<!DOCTYPE html PUBLIC \"-//W3C//DTD HTML 4.01 Transitional//EN\">")
            .quirks,
        QuirksMode::Quirks
    );
}

#[test]
fn many_unclosed_formatting_elements_noahs_ark() {
    let doc = corbel_html::parse("<p><b><b><b><b>x</p><p>y");
    let dump = doc.dump();
    // Only three <b> get reconstructed in the second paragraph.
    let second = dump.split("\"x\"").nth(1).unwrap();
    assert_eq!(second.matches("<b>").count(), 3, "{dump}");
}

#[test]
fn text_content_helper() {
    let doc = corbel_html::parse("<p>a<b>b</b>c</p>");
    let p = doc.find_element("p").unwrap();
    assert_eq!(doc.text_content(p), "abc");
}
