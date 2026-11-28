//! Tokenizer cases in the spirit of the html5lib tokenizer tests.

use corbel_html::{Attribute, State, Tag, Token, Tokenizer};

fn tokens(input: &str) -> Vec<Token> {
    let mut t = Tokenizer::new(input);
    t.auto_switch = false;
    let mut v = t.run();
    v.pop(); // Eof
    v
}

fn start(name: &str, attrs: &[(&str, &str)], self_closing: bool) -> Token {
    Token::StartTag(Tag {
        name: name.into(),
        attrs: attrs
            .iter()
            .map(|(n, v)| Attribute {
                name: (*n).into(),
                value: (*v).into(),
            })
            .collect(),
        self_closing,
    })
}

fn end(name: &str) -> Token {
    Token::EndTag(Tag {
        name: name.into(),
        ..Default::default()
    })
}

fn chars(s: &str) -> Token {
    Token::Characters(s.into())
}

#[test]
fn simple_tags_and_text() {
    assert_eq!(
        tokens("<p>Hi</p>"),
        vec![start("p", &[], false), chars("Hi"), end("p")]
    );
}

#[test]
fn tag_names_are_lowercased() {
    assert_eq!(tokens("<DiV>"), vec![start("div", &[], false)]);
}

#[test]
fn attributes_all_quote_styles() {
    assert_eq!(
        tokens("<a href=\"x\" title='y' data-z=w checked>"),
        vec![start(
            "a",
            &[
                ("href", "x"),
                ("title", "y"),
                ("data-z", "w"),
                ("checked", "")
            ],
            false
        )]
    );
}

#[test]
fn duplicate_attribute_keeps_first() {
    let mut t = Tokenizer::new("<a x=1 x=2>");
    let tok = t.next_token();
    assert_eq!(tok, start("a", &[("x", "1")], false));
    assert!(t.errors.contains(&"duplicate-attribute"));
}

#[test]
fn self_closing_flag() {
    assert_eq!(tokens("<br/>"), vec![start("br", &[], true)]);
    assert_eq!(
        tokens("<img src=a />"),
        vec![start("img", &[("src", "a")], true)]
    );
}

#[test]
fn comments() {
    assert_eq!(tokens("<!-- hi -->"), vec![Token::Comment(" hi ".into())]);
    assert_eq!(tokens("<!---->"), vec![Token::Comment("".into())]);
    assert_eq!(tokens("<!-->"), vec![Token::Comment("".into())]);
    assert_eq!(tokens("<!--a--b-->"), vec![Token::Comment("a--b".into())]);
    assert_eq!(tokens("<!--a--!>"), vec![Token::Comment("a".into())]);
    assert_eq!(tokens("<!--x"), vec![Token::Comment("x".into())]);
}

#[test]
fn bogus_comments() {
    assert_eq!(tokens("<?xml x?>"), vec![Token::Comment("?xml x?".into())]);
    assert_eq!(tokens("</ x>"), vec![Token::Comment(" x".into())]);
    assert_eq!(tokens("<!x>"), vec![Token::Comment("x".into())]);
}

#[test]
fn doctype_variants() {
    let t = tokens("<!DOCTYPE html>");
    match &t[0] {
        Token::Doctype(d) => {
            assert_eq!(d.name.as_deref(), Some("html"));
            assert!(!d.force_quirks);
        }
        _ => panic!("{t:?}"),
    }
    let t = tokens(
        "<!DOCTYPE HTML PUBLIC \"-//W3C//DTD HTML 4.01//EN\" \"http://www.w3.org/TR/html4/strict.dtd\">",
    );
    match &t[0] {
        Token::Doctype(d) => {
            assert_eq!(d.public_id.as_deref(), Some("-//W3C//DTD HTML 4.01//EN"));
            assert_eq!(
                d.system_id.as_deref(),
                Some("http://www.w3.org/TR/html4/strict.dtd")
            );
        }
        _ => panic!(),
    }
    match &tokens("<!DOCTYPE>")[0] {
        Token::Doctype(d) => assert!(d.force_quirks && d.name.is_none()),
        _ => panic!(),
    }
    match &tokens("<!doctype html bogus>")[0] {
        Token::Doctype(d) => assert!(d.force_quirks),
        _ => panic!(),
    }
}

#[test]
fn named_character_references() {
    assert_eq!(tokens("a &amp; b"), vec![chars("a & b")]);
    assert_eq!(tokens("&lt;&gt;&quot;"), vec![chars("<>\"")]);
    assert_eq!(tokens("&copy 2026"), vec![chars("\u{A9} 2026")]);
    assert_eq!(tokens("&hellip;"), vec![chars("\u{2026}")]);
    assert_eq!(tokens("&hellip"), vec![chars("&hellip")]);
    assert_eq!(tokens("&notin;&notit;"), vec![chars("\u{2209}\u{AC}it;")]);
    assert_eq!(tokens("&unknown;"), vec![chars("&unknown;")]);
    assert_eq!(tokens("& x"), vec![chars("& x")]);
}

#[test]
fn numeric_character_references() {
    assert_eq!(tokens("&#65;&#x42;&#X43"), vec![chars("ABC")]);
    assert_eq!(tokens("&#0;"), vec![chars("\u{FFFD}")]);
    assert_eq!(tokens("&#x110000;"), vec![chars("\u{FFFD}")]);
    assert_eq!(tokens("&#xD800;"), vec![chars("\u{FFFD}")]);
    assert_eq!(tokens("&#128;"), vec![chars("\u{20AC}")]);
    assert_eq!(tokens("&#;"), vec![chars("&#;")]);
    assert_eq!(tokens("&#x;"), vec![chars("&#x;")]);
}

#[test]
fn references_in_attributes() {
    assert_eq!(
        tokens("<a href='?a=1&amp;b=2&copy=3&lt'>"),
        vec![start("a", &[("href", "?a=1&b=2&copy=3<")], false)]
    );
}

#[test]
fn rcdata_state() {
    let mut t = Tokenizer::new("a<b>&amp;</title></x>");
    t.auto_switch = false;
    t.set_state(State::Rcdata);
    t.set_last_start_tag("title");
    let v = t.run();
    assert_eq!(v[0], chars("a<b>&"));
    assert_eq!(v[1], end("title"));
    assert_eq!(v[2], end("x"));
}

#[test]
fn rawtext_state_ignores_references_and_tags() {
    let mut t = Tokenizer::new("p { } &amp; <b></styles></style>");
    t.set_state(State::Rawtext);
    t.set_last_start_tag("style");
    let v = t.run();
    assert_eq!(v[0], chars("p { } &amp; <b></styles>"));
    assert_eq!(v[1], end("style"));
}

#[test]
fn script_data_escapes() {
    let src = "<script>if (a<b) x='</div>'; <!-- <script> </script> --> y</script>";
    let v = Tokenizer::new(src).run();
    assert_eq!(v[0], start("script", &[], false));
    assert_eq!(
        v[1],
        chars("if (a<b) x='</div>'; <!-- <script> </script> --> y")
    );
    assert_eq!(v[2], end("script"));
}

#[test]
fn auto_switch_for_raw_elements() {
    let v = Tokenizer::new("<style>a>b{}</style><title>&lt;x</title>").run();
    assert_eq!(
        v,
        vec![
            start("style", &[], false),
            chars("a>b{}"),
            end("style"),
            start("title", &[], false),
            chars("<x"),
            end("title"),
            Token::Eof
        ]
    );
}

#[test]
fn eof_inside_tag_drops_it() {
    assert_eq!(tokens("x<div class="), vec![chars("x")]);
    assert_eq!(tokens("x<"), vec![chars("x<")]);
    assert_eq!(tokens("x</"), vec![chars("x</")]);
}

#[test]
fn less_than_followed_by_space_is_text() {
    assert_eq!(tokens("a < b"), vec![chars("a < b")]);
}

#[test]
fn crlf_is_normalized() {
    assert_eq!(tokens("a\r\nb\rc"), vec![chars("a\nb\nc")]);
}

#[test]
fn plaintext_state() {
    let v = Tokenizer::new("<plaintext></plaintext><b>").run();
    assert_eq!(v[1], chars("</plaintext><b>"));
}

#[test]
fn cdata_is_bogus_comment_in_html() {
    assert_eq!(
        tokens("<![CDATA[x]]>"),
        vec![Token::Comment("[CDATA[x]]".into())]
    );
}
