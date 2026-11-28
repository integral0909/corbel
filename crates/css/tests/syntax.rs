//! Tokenizer and parser tests.

use corbel_css::parser::Rule;
use corbel_css::{parse_declaration_list, to_css, tokenize, Stylesheet, Token};

#[test]
fn tokenizes_basic_rule() {
    let t = tokenize("a{color:red}");
    assert_eq!(
        t,
        vec![
            Token::Ident("a".into()),
            Token::LeftBrace,
            Token::Ident("color".into()),
            Token::Colon,
            Token::Ident("red".into()),
            Token::RightBrace,
            Token::Eof
        ]
    );
}

#[test]
fn numbers_dimensions_percentages() {
    let t = tokenize("12 -3.5px 50% +.5e1em 1e3");
    assert_eq!(
        t[0],
        Token::Number {
            value: 12.0,
            is_int: true
        }
    );
    assert_eq!(
        t[2],
        Token::Dimension {
            value: -3.5,
            unit: "px".into()
        }
    );
    assert_eq!(t[4], Token::Percentage(50.0));
    assert_eq!(
        t[6],
        Token::Dimension {
            value: 5.0,
            unit: "em".into()
        }
    );
    assert_eq!(
        t[8],
        Token::Number {
            value: 1000.0,
            is_int: false
        }
    );
}

#[test]
fn hashes_strings_urls() {
    let t = tokenize("#fff #1a 'it\\'s' url( a.png ) url(\"b.png\") url(a b)");
    assert_eq!(
        t[0],
        Token::Hash {
            value: "fff".into(),
            is_id: true
        }
    );
    assert_eq!(
        t[2],
        Token::Hash {
            value: "1a".into(),
            is_id: false
        }
    );
    assert_eq!(t[4], Token::String("it's".into()));
    assert_eq!(t[6], Token::Url("a.png".into()));
    assert_eq!(t[8], Token::Function("url".into()));
    assert_eq!(t[9], Token::String("b.png".into()));
    assert_eq!(t[12], Token::BadUrl);
}

#[test]
fn comments_cdo_cdc_and_escapes() {
    let t = tokenize("/* x */<!-- a\\62 c -->");
    assert_eq!(t[0], Token::Cdo);
    assert_eq!(t[2], Token::Ident("abc".into()));
    assert_eq!(t[4], Token::Cdc);
}

#[test]
fn bad_string_on_newline() {
    let t = tokenize("'abc\ndef'");
    assert_eq!(t[0], Token::BadString);
}

#[test]
fn at_keyword_and_delims() {
    let t = tokenize("@media > + ~ *");
    assert_eq!(t[0], Token::AtKeyword("media".into()));
    assert_eq!(t[2], Token::Delim('>'));
    assert_eq!(t[8], Token::Delim('*'));
}

#[test]
fn parses_declarations_with_important() {
    let d = parse_declaration_list("color: red ; MARGIN:0 auto!important; bogus; :x; width: 10px");
    assert_eq!(d.len(), 3);
    assert_eq!(d[0].name, "color");
    assert!(!d[0].important);
    assert_eq!(d[1].name, "margin");
    assert!(d[1].important);
    assert_eq!(to_css(&d[1].value), "0 auto");
    assert_eq!(d[2].name, "width");
}

#[test]
fn stylesheet_rules_and_recovery() {
    let s = Stylesheet::parse(
        "h1, h2 { color: blue } 
         p:unknown-pseudo { color: red }
         @import url(x.css);
         div { margin: 0 }
         } stray { a: b }",
    );
    let styles: Vec<_> = s
        .rules
        .iter()
        .filter_map(|r| match r {
            Rule::Style(s) => Some(s),
            _ => None,
        })
        .collect();
    assert_eq!(styles.len(), 2, "{:?}", s.rules);
    assert_eq!(styles[0].selectors.len(), 2);
    assert!(s
        .rules
        .iter()
        .any(|r| matches!(r, Rule::At(n) if n == "import")));
}

#[test]
fn nested_blocks_in_values() {
    let d = parse_declaration_list("width: calc(100% - (2 * 10px)); font-family: \"A B\", serif");
    assert_eq!(to_css(&d[0].value), "calc(100% - (2 * 10px))");
    assert_eq!(d.len(), 2);
}

#[test]
fn media_rules_are_evaluated() {
    let s = Stylesheet::parse(
        "@media (max-width: 600px) { a { color: red } }
         @media screen and (min-width: 601px) { b { color: blue } }
         @media print { i { color: green } }
         @media not print { u { color: green } }",
    );
    let mut narrow = Vec::new();
    s.for_each_style_rule(500.0, 800.0, &mut |r| narrow.push(r.selectors[0].to_css()));
    assert_eq!(narrow, vec!["a", "u"]);
    let mut wide = Vec::new();
    s.for_each_style_rule(900.0, 800.0, &mut |r| wide.push(r.selectors[0].to_css()));
    assert_eq!(wide, vec!["b", "u"]);
}

#[test]
fn unclosed_block_at_eof_is_kept() {
    let s = Stylesheet::parse("p { color: red");
    assert_eq!(s.rules.len(), 1);
}
