//! End-to-end tests of the `corbel` binary.

use std::path::PathBuf;
use std::process::Command;

fn bin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_corbel"))
}

fn tmp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("corbel-cli-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir.join(name)
}

#[test]
fn render_writes_a_png_of_the_requested_size() {
    let html = tmp("page.html");
    std::fs::write(&html, "<p style='color:blue'>Hello</p>").unwrap();
    let out = tmp("page.png");
    let st = bin()
        .args([
            "render",
            html.to_str().unwrap(),
            "-o",
            out.to_str().unwrap(),
            "--width",
            "300",
            "--height",
            "200",
        ])
        .status()
        .unwrap();
    assert!(st.success());
    let img = corbel::paint::png::decode(&std::fs::read(&out).unwrap()).unwrap();
    assert_eq!((img.width, img.height), (300, 200));
    // Some pixel is blue-ish text.
    assert!(img.rgba.chunks_exact(4).any(|p| p[2] > 150 && p[0] < 100));
}

#[test]
fn dump_commands_print_trees() {
    let html = tmp("dump.html");
    std::fs::write(&html, "<div id=a style='width:50px'>x</div>").unwrap();
    let run = |cmd: &str| {
        let o = bin().args([cmd, html.to_str().unwrap()]).output().unwrap();
        assert!(o.status.success());
        String::from_utf8(o.stdout).unwrap()
    };
    assert!(run("dump-dom").contains("|     <div>"));
    assert!(run("dump-style").contains("width: 50px"));
    assert!(run("dump-layout").contains("block <div> 8,8 50x"));
}

#[test]
fn bad_arguments_fail_with_usage() {
    let o = bin().args(["render"]).output().unwrap();
    assert_eq!(o.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&o.stderr).contains("USAGE"));
    let o = bin()
        .args(["dump-dom", "/no/such/file.html"])
        .output()
        .unwrap();
    assert!(!o.status.success());
    let o = bin().args(["frobnicate", "x.html"]).output().unwrap();
    assert!(!o.status.success());
}
