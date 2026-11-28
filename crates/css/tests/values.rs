//! Color and length parsing.

use corbel_css::values::{parse_color, parse_length};
use corbel_css::{parse_value, Color, ColorValue, Length};

fn color(s: &str) -> Option<Color> {
    let v = parse_value(s);
    match parse_color(&v[0])? {
        ColorValue::Rgba(c) => Some(c),
        ColorValue::CurrentColor => None,
    }
}

#[test]
fn named_and_hex() {
    assert_eq!(color("red"), Some(Color::rgb(255, 0, 0)));
    assert_eq!(color("RebeccaPurple"), Some(Color::rgb(0x66, 0x33, 0x99)));
    assert_eq!(color("#abc"), Some(Color::rgb(0xaa, 0xbb, 0xcc)));
    assert_eq!(
        color("#11223380"),
        Some(Color::rgba(0x11, 0x22, 0x33, 0x80))
    );
    assert_eq!(color("transparent"), Some(Color::TRANSPARENT));
    assert_eq!(color("#12345"), None);
    assert_eq!(color("nosuchcolor"), None);
}

#[test]
fn rgb_and_hsl_functions() {
    assert_eq!(color("rgb(1, 2, 3)"), Some(Color::rgb(1, 2, 3)));
    assert_eq!(
        color("rgba(255,0,0,0.5)"),
        Some(Color::rgba(255, 0, 0, 128))
    );
    assert_eq!(
        color("rgb(100% 0% 0% / 25%)"),
        Some(Color::rgba(255, 0, 0, 64))
    );
    assert_eq!(color("hsl(120, 100%, 50%)"), Some(Color::rgb(0, 255, 0)));
    assert_eq!(color("hsl(0deg 100% 50%)"), Some(Color::rgb(255, 0, 0)));
    assert_eq!(
        color("hsla(240, 100%, 50%, 0.5)"),
        Some(Color::rgba(0, 0, 255, 128))
    );
    assert_eq!(
        color("hsl(0.5turn, 100%, 50%)"),
        Some(Color::rgb(0, 255, 255))
    );
    assert_eq!(color("rgb(1, 2)"), None);
}

#[test]
fn current_color() {
    let v = parse_value("currentColor");
    assert_eq!(parse_color(&v[0]), Some(ColorValue::CurrentColor));
}

#[test]
fn lengths_and_units() {
    let l = |s: &str| parse_length(&parse_value(s)[0]);
    assert_eq!(l("10px"), Some(Length::px(10.0)));
    assert_eq!(l("12pt"), Some(Length::px(16.0)));
    assert_eq!(l("1in"), Some(Length::px(96.0)));
    assert_eq!(l("50%"), Some(Length::percent(50.0)));
    assert_eq!(l("0"), Some(Length::px(0.0)));
    assert_eq!(l("5"), None);
    assert_eq!(l("2em").unwrap().em, 2.0);
    assert_eq!(l("3rem").unwrap().rem, 3.0);
    assert_eq!(l("10vw").unwrap().vw, 10.0);
    assert_eq!(l("10vh").unwrap().vh, 10.0);
    assert_eq!(l("3furlongs"), None);
}

#[test]
fn calc_expressions() {
    let l = |s: &str| parse_length(&parse_value(s)[0]);
    let c = l("calc(100% - 20px)").unwrap();
    assert_eq!((c.pct, c.px), (100.0, -20.0));
    let c = l("calc(2 * (1em + 4px) / 2)").unwrap();
    assert_eq!((c.em, c.px), (1.0, 4.0));
    let c = l("calc(50% + 1rem - 2px)").unwrap();
    assert_eq!((c.pct, c.rem, c.px), (50.0, 1.0, -2.0));
    assert!(l("calc(10px * 2px)").is_none());
    assert!(l("calc(10px + 2)").is_none());
}
