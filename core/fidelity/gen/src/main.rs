//! `pikko-fidelity-gen <dir>` writes the corpus and manifest.json into <dir>.
//! `pikko-fidelity-gen --check <dir>` exits 1 if <dir> differs from what the code builds.

use std::path::Path;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (check, dir) = match args.as_slice() {
        [d] => (false, d.clone()),
        [f, d] if f == "--check" => (true, d.clone()),
        _ => {
            eprintln!("usage: pikko-fidelity-gen [--check] <dir>");
            return ExitCode::from(2);
        }
    };
    let dir = Path::new(&dir);
    let samples = pikko_fidelity_gen::build();
    let mut files: Vec<(String, Vec<u8>)> = samples
        .iter()
        .map(|s| (s.file.clone(), s.bytes.clone()))
        .collect();
    files.push((
        "manifest.json".to_string(),
        pikko_fidelity_gen::manifest(&samples).into_bytes(),
    ));
    let mut bad = 0;
    for (name, bytes) in &files {
        let path = dir.join(name);
        if check {
            if std::fs::read(&path).ok().as_deref() != Some(bytes.as_slice()) {
                eprintln!("differs: {name}");
                bad += 1;
            }
        } else if let Err(e) =
            std::fs::create_dir_all(dir).and_then(|_| std::fs::write(&path, bytes))
        {
            eprintln!("cannot write {name}: {e}");
            return ExitCode::from(1);
        }
    }
    if bad > 0 {
        return ExitCode::from(1);
    }
    println!("{} files", files.len());
    ExitCode::SUCCESS
}
