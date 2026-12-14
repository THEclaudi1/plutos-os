//! The one fixed table for starting a shell. No caller text ever reaches argv.

use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpawnPlan {
    pub argv: Vec<String>,
    /// Variables the plan sets on top of the caller's environment.
    pub env: Vec<(String, String)>,
    pub integration: bool,
}

pub fn plan(shell: &str, data_dir: &Path, home: &Path, env: &[(String, String)]) -> SpawnPlan {
    let mut out_env = vec![
        ("TERM".to_string(), "xterm-256color".to_string()),
        ("COLORTERM".to_string(), "truecolor".to_string()),
        ("PIKKO_TERMINAL".to_string(), "1".to_string()),
    ];
    let base = shell.rsplit('/').next().unwrap_or(shell);
    match base {
        "bash" => SpawnPlan {
            argv: vec![
                shell.to_string(),
                "--rcfile".into(),
                data_dir.join("bashrc").to_string_lossy().into_owned(),
                "-i".into(),
            ],
            env: out_env,
            integration: true,
        },
        "zsh" => {
            let old = env
                .iter()
                .rev()
                .find(|(k, v)| k == "ZDOTDIR" && !v.is_empty())
                .map(|(_, v)| v.clone())
                .unwrap_or_else(|| home.to_string_lossy().into_owned());
            out_env.push(("PIKKO_USER_ZDOTDIR".into(), old));
            out_env.push((
                "ZDOTDIR".into(),
                data_dir.join("zdotdir").to_string_lossy().into_owned(),
            ));
            SpawnPlan {
                argv: vec![shell.to_string(), "-i".into()],
                env: out_env,
                integration: true,
            }
        }
        _ => SpawnPlan {
            argv: vec![shell.to_string()],
            env: out_env,
            integration: false,
        },
    }
}
