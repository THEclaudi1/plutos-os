//! Build-time only: applies the image profile of the conversion steps to a
//! directory tree (the image root), as root, inside the build container.
//! In no package and no polkit action; it refuses `/`.
//!   pikko-image-steps apply --root DIR

use pikko_os_core::{ImageStepsError, SystemRunner, image_steps};

fn main() {
    let args: Vec<String> = match std::env::args_os()
        .skip(1)
        .map(|a| a.into_string())
        .collect::<Result<_, _>>()
    {
        Ok(a) => a,
        Err(_) => {
            eprintln!("{}", ImageStepsError::Usage);
            std::process::exit(2);
        }
    };
    match image_steps(&args, &SystemRunner) {
        Ok(()) => {}
        Err(e @ (ImageStepsError::Usage | ImageStepsError::Refused(_))) => {
            eprintln!("pikko-image-steps: {e}");
            std::process::exit(2);
        }
        Err(e) => {
            eprintln!("pikko-image-steps: {e}");
            std::process::exit(1);
        }
    }
}
