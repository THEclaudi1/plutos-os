//! Narrow helper run through polkit action org.pikkoos.snapup.tonight (no password for the active
//! session). It only records the "restart tonight" choice; it cannot prepare, restart or roll back.
use pikko_snapup::modes;
use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
    let var = std::env::var_os("PIKKO_VAR")
        .map(PathBuf::from)
        .unwrap_or_else(|| "/var/lib/pikko".into());
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    match modes::record_tonight(&var, now) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("pikko-snapup-tonight: {e}");
            ExitCode::FAILURE
        }
    }
}
