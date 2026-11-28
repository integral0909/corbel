//! Golden image tests: each `tests/golden/*.html` page is rendered at
//! 320x240 and compared with the checked-in `*.png` next to it.
//!
//! A pixel counts as different when any channel differs by more than
//! `CHANNEL_TOLERANCE`; a test fails when more than `MAX_DIFF_RATIO` of the
//! pixels differ. Set `CORBEL_UPDATE_GOLDEN=1` to rewrite the references.

use corbel::paint::png;
use corbel::{Options, Page};
use std::path::{Path, PathBuf};

const CHANNEL_TOLERANCE: i32 = 24;
const MAX_DIFF_RATIO: f64 = 0.005;

fn golden_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden")
}

fn check(name: &str) {
    let dir = golden_dir();
    let html_path = dir.join(format!("{name}.html"));
    let png_path = dir.join(format!("{name}.png"));
    let page = Page::from_file(
        &html_path,
        Options {
            width: 320,
            height: Some(240),
            base_dir: None,
        },
    )
    .expect("read golden html");
    let img = page.render();
    if std::env::var("CORBEL_UPDATE_GOLDEN").is_ok_and(|v| v == "1") {
        std::fs::write(&png_path, png::encode(&img)).expect("write reference");
        return;
    }
    let reference = std::fs::read(&png_path).unwrap_or_else(|_| {
        panic!(
            "missing {}; run with CORBEL_UPDATE_GOLDEN=1 to create it",
            png_path.display()
        )
    });
    let want = png::decode(&reference).expect("decode reference");
    assert_eq!(
        (img.width, img.height),
        (want.width, want.height),
        "{name}: size"
    );
    let mut differing = 0usize;
    let mut worst = 0;
    for (a, b) in img.rgba.chunks_exact(4).zip(want.rgba.chunks_exact(4)) {
        let d = (0..4)
            .map(|k| (a[k] as i32 - b[k] as i32).abs())
            .max()
            .unwrap_or(0);
        worst = worst.max(d);
        if d > CHANNEL_TOLERANCE {
            differing += 1;
        }
    }
    let total = (img.width * img.height) as f64;
    let ratio = differing as f64 / total;
    if ratio > MAX_DIFF_RATIO {
        let out = std::env::temp_dir().join(format!("corbel-golden-{name}.png"));
        let _ = std::fs::write(&out, png::encode(&img));
        panic!(
            "{name}: {differing} pixels differ ({:.3}%, worst channel diff {worst}); actual image written to {}",
            ratio * 100.0,
            out.display()
        );
    }
}

#[test]
fn golden_text() {
    check("text");
}

#[test]
fn golden_boxes() {
    check("boxes");
}

#[test]
fn golden_backgrounds() {
    check("backgrounds");
}

#[test]
fn golden_flex() {
    check("flex");
}

#[test]
fn golden_table() {
    check("table");
}

#[test]
fn golden_position() {
    check("position");
}

#[test]
fn golden_flow() {
    check("flow");
}

#[test]
fn golden_check_detects_changes() {
    // A different page must not match a reference.
    let page = Page::from_html(
        "<body style='background:black'>",
        Options {
            width: 320,
            height: Some(240),
            base_dir: None,
        },
    );
    let img = page.render();
    let want = png::decode(&std::fs::read(golden_dir().join("text.png")).unwrap()).unwrap();
    let differing = img
        .rgba
        .chunks_exact(4)
        .zip(want.rgba.chunks_exact(4))
        .filter(|(a, b)| (0..3).any(|k| (a[k] as i32 - b[k] as i32).abs() > CHANNEL_TOLERANCE))
        .count();
    assert!(differing as f64 / (320.0 * 240.0) > MAX_DIFF_RATIO);
}
