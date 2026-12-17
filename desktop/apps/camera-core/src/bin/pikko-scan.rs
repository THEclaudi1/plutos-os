//! pikko-scan <in.jpg>... --out <file.pdf> [--mode colour|grey|bw]
use pikko_camera_core::{Enhance, pages_to_pdf, scan_images};
use std::path::PathBuf;
use std::process::ExitCode;

fn run() -> Result<(), String> {
    let mut inputs: Vec<PathBuf> = Vec::new();
    let mut out: Option<PathBuf> = None;
    let mut mode = Enhance::Colour;
    let mut args = std::env::args_os().skip(1);
    while let Some(a) = args.next() {
        match a.to_str() {
            Some("--out") => out = Some(args.next().ok_or("--out needs a file")?.into()),
            Some("--mode") => {
                mode = match args.next().as_deref().and_then(|s| s.to_str()) {
                    Some("colour") => Enhance::Colour,
                    Some("grey") => Enhance::Greyscale,
                    Some("bw") => Enhance::BlackWhite,
                    _ => return Err("--mode must be colour, grey or bw".into()),
                }
            }
            Some(s) if s.starts_with("--") => return Err(format!("unknown option {s}")),
            _ => inputs.push(a.into()),
        }
    }
    let out =
        out.ok_or("usage: pikko-scan <in.jpg>... --out <file.pdf> [--mode colour|grey|bw]")?;
    if inputs.is_empty() {
        return Err("no input photos".into());
    }
    let photos = inputs
        .iter()
        .map(|p| {
            image::open(p)
                .map(|i| i.to_rgb8())
                .map_err(|e| format!("{}: {e}", p.display()))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let pages = scan_images(&photos, mode).map_err(|e| e.to_string())?;
    pages_to_pdf(&pages, &out).map_err(|e| e.to_string())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("pikko-scan: {e}");
            ExitCode::FAILURE
        }
    }
}
