//! PowerShell, for reading the PC and for Windows' own storage commands.
//! Every script is a fixed string in this program. The only values ever put
//! into one are whole numbers (`u32` / `u64`), never text from outside.

use std::process::Command;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

/// Runs a fixed script and returns what it printed. Errors stop the script.
pub fn run(script: &str) -> Result<String, String> {
    let full = format!(
        "$ErrorActionPreference='Stop';[Console]::OutputEncoding=[Text.Encoding]::UTF8;{script}"
    );
    let mut cmd = Command::new("powershell.exe");
    cmd.args(["-NoProfile", "-NonInteractive", "-Command", &full]);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000); // no console window
    let out = cmd.output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(format!("PowerShell stopped ({})", out.status.code().unwrap_or(-1)));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// Runs a fixed script that prints JSON.
pub fn json(script: &str) -> Result<serde_json::Value, String> {
    let text = run(script)?;
    if text.is_empty() {
        return Ok(serde_json::Value::Null);
    }
    serde_json::from_str(&text).map_err(|_| "Windows gave an answer that could not be read.".to_string())
}

/// Always a list, even when PowerShell printed one object or nothing.
pub fn list(v: serde_json::Value) -> Vec<serde_json::Value> {
    match v {
        serde_json::Value::Array(a) => a,
        serde_json::Value::Null => vec![],
        other => vec![other],
    }
}
