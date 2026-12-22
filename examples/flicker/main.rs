//! Looks for flicker and for pages that stay black. It starts an isolated
//! Nea, changes tabs as a person does, records the frames that the screen
//! really showed (DXGI desktop duplication, not PrintWindow, which asks the
//! window to draw again and hides these errors) and says what each frame was.
//!
//!   cargo run --release --example flicker -- --exe path\to\nea.exe --out result.json
//!
//! `tools/flicker.ps1` does the same with one command.
//!
//! The pages are served on 127.0.0.1. Each one shows bar codes at its top,
//! middle and bottom with its number and a counter that goes up in each
//! animation frame. A picture of a page has a counter that stands still. So
//! one frame tells which page is on screen, and two tell whether it is alive.

mod capture;
mod judge;
mod nea;
mod pages;
mod scenes;

use std::process::ExitCode;

const USAGE: &str = "usage: flicker --exe <nea.exe> [--out result.json] [--cases a,b] [--changes N]
               [--keep DIR] [--long] [--real-input] [--sites URL,URL]
  --changes   changes in each of the large cases (default 40)
  --keep      saves the first bad frames of each case there, as BMP
  --long      also the return after 5 minutes
  --real-input  real keys and clicks. It takes the keyboard, the mouse and the
              foreground: only when nobody uses the computer
  --sites     real pages, two or more, in place of the pages of the tool";

pub struct Options {
    pub exe: String,
    pub out: Option<String>,
    pub cases: Vec<String>,
    pub changes: usize,
    pub keep: Option<std::path::PathBuf>,
    pub long: bool,
    pub real_input: bool,
    pub sites: Vec<String>,
}

fn options() -> Option<Options> {
    let mut o = Options {
        exe: String::new(),
        out: None,
        cases: Vec::new(),
        changes: 40,
        keep: None,
        long: false,
        real_input: false,
        sites: Vec::new(),
    };
    let list = |text: String| text.split(',').filter(|t| !t.is_empty()).map(str::to_string).collect::<Vec<_>>();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--exe" => o.exe = args.next()?,
            "--out" => o.out = args.next(),
            "--cases" => o.cases = list(args.next()?),
            "--changes" => o.changes = args.next()?.parse().ok()?,
            "--keep" => o.keep = args.next().map(Into::into),
            "--long" => o.long = true,
            "--real-input" => o.real_input = true,
            "--sites" => o.sites = list(args.next()?),
            _ => return None,
        }
    }
    (!o.exe.is_empty()).then_some(o)
}

/// 0: no bad frame and every page alive. 1: something flickered or stayed
/// empty. 2: wrong arguments. 3: the test could not see the screen or the
/// window, so it says nothing about Nea.
fn main() -> ExitCode {
    let Some(options) = options() else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    match scenes::run(&options) {
        Ok(report) => {
            let text = serde_json::to_string_pretty(&report.json).unwrap_or_default();
            if let Some(out) = &options.out
                && let Err(e) = std::fs::write(out, &text)
            {
                eprintln!("cannot write {out}: {e}");
            }
            println!("{}", report.table);
            ExitCode::from(u8::from(report.failed))
        }
        Err(e) => {
            eprintln!("flicker: {e}");
            ExitCode::from(3)
        }
    }
}
