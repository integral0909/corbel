//! The `corbel` command line tool.

use corbel::{Options, Page};
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;

const USAGE: &str = "corbel - render HTML and CSS to PNG

USAGE:
    corbel render <page.html> -o <out.png> [--width N] [--height N] [--time]
    corbel dump-dom <page.html>
    corbel dump-style <page.html> [--width N]
    corbel dump-layout <page.html> [--width N] [--height N]

OPTIONS:
    -o, --output <file>   Output PNG path (render only)
    -w, --width <px>      Viewport width (default 800)
    -h, --height <px>     Viewport height; crops the output (default: full page)
        --time            Print timings for each stage to stderr
        --help            Show this help
        --version         Show the version
";

struct Args {
    command: String,
    input: PathBuf,
    output: Option<PathBuf>,
    width: u32,
    height: Option<u32>,
    time: bool,
}

fn parse_args() -> Result<Args, String> {
    let mut it = std::env::args().skip(1);
    let command = it.next().ok_or("missing command")?;
    if command == "--help" || command == "help" {
        print!("{USAGE}");
        std::process::exit(0);
    }
    if command == "--version" {
        println!("corbel {}", env!("CARGO_PKG_VERSION"));
        std::process::exit(0);
    }
    let mut input = None;
    let mut output = None;
    let mut width = 800;
    let mut height = None;
    let mut time = false;
    while let Some(a) = it.next() {
        match a.as_str() {
            "-o" | "--output" => output = Some(PathBuf::from(it.next().ok_or("-o needs a path")?)),
            "-w" | "--width" => {
                width = it
                    .next()
                    .and_then(|v| v.parse().ok())
                    .filter(|&v: &u32| (1..=16384).contains(&v))
                    .ok_or("--width needs a number between 1 and 16384")?
            }
            "-h" | "--height" => {
                height = Some(
                    it.next()
                        .and_then(|v| v.parse().ok())
                        .filter(|&v: &u32| (1..=corbel::MAX_HEIGHT).contains(&v))
                        .ok_or("--height needs a number between 1 and 16384")?,
                )
            }
            "--time" => time = true,
            "--help" => {
                print!("{USAGE}");
                std::process::exit(0);
            }
            s if s.starts_with('-') => return Err(format!("unknown option {s}")),
            s => {
                if input.is_some() {
                    return Err(format!("unexpected argument {s}"));
                }
                input = Some(PathBuf::from(s));
            }
        }
    }
    Ok(Args {
        command,
        input: input.ok_or("missing input file")?,
        output,
        width,
        height,
        time,
    })
}

fn run() -> Result<(), String> {
    let args = parse_args()?;
    let opts = Options {
        width: args.width,
        height: args.height,
        base_dir: None,
    };
    let t0 = Instant::now();
    let page = Page::from_file(&args.input, opts)
        .map_err(|e| format!("cannot read {}: {e}", args.input.display()))?;
    let t_layout = t0.elapsed();
    match args.command.as_str() {
        "render" => {
            let out = args.output.ok_or("render needs -o <out.png>")?;
            let t1 = Instant::now();
            let img = page.render();
            let t_paint = t1.elapsed();
            let t2 = Instant::now();
            let png = corbel::paint::png::encode(&img);
            let t_encode = t2.elapsed();
            std::fs::write(&out, png)
                .map_err(|e| format!("cannot write {}: {e}", out.display()))?;
            if args.time {
                eprintln!(
                    "parse+style+layout {:.1} ms, paint {:.1} ms, png {:.1} ms, {}x{}",
                    t_layout.as_secs_f64() * 1e3,
                    t_paint.as_secs_f64() * 1e3,
                    t_encode.as_secs_f64() * 1e3,
                    img.width,
                    img.height
                );
            }
        }
        "dump-dom" => print!("{}", page.dump_dom()),
        "dump-style" => print!("{}", page.dump_style()),
        "dump-layout" => print!("{}", page.dump_layout()),
        other => return Err(format!("unknown command {other}")),
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("corbel: {e}\n\n{USAGE}");
            ExitCode::from(2)
        }
    }
}
