//! Process running and the root a step acts on.

use std::io;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Output};
use std::sync::Mutex;

/// Starts an external program from a fixed argv. Callers never build a shell
/// string; `argv[0]` is the program.
pub trait Runner {
    fn run(&self, argv: &[&str]) -> io::Result<Output>;

    /// Like `run`, with `stdin` piped to the program. For secrets and scripts
    /// that must never appear in argv, the environment or a file. A runner that
    /// cannot do it says so; nothing is started.
    fn run_with_stdin(&self, argv: &[&str], stdin: &[u8]) -> io::Result<Output> {
        let _ = (argv, stdin);
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "this runner cannot pipe stdin",
        ))
    }
}

/// The real runner: no shell, argv passed as is.
pub struct SystemRunner;

impl Runner for SystemRunner {
    fn run(&self, argv: &[&str]) -> io::Result<Output> {
        let (prog, args) = argv
            .split_first()
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "empty argv"))?;
        Command::new(prog).args(args).output()
    }

    fn run_with_stdin(&self, argv: &[&str], stdin: &[u8]) -> io::Result<Output> {
        use std::io::Write;
        use std::process::Stdio;
        let (prog, args) = argv
            .split_first()
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "empty argv"))?;
        let mut child = Command::new(prog)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        // Feed from a thread so a program that fills its output pipe before it
        // has read all its input cannot deadlock us.
        let mut pipe = child.stdin.take().expect("piped stdin");
        let data = stdin.to_vec();
        let writer = std::thread::spawn(move || {
            let _ = pipe.write_all(&data);
        });
        let out = child.wait_with_output();
        let _ = writer.join();
        out
    }
}

/// Test runner: records every argv and answers with success and empty output.
#[derive(Default)]
pub struct Recorder {
    calls: Mutex<Vec<Vec<String>>>,
    stdins: Mutex<Vec<Vec<u8>>>,
}

impl Recorder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn calls(&self) -> Vec<Vec<String>> {
        self.calls.lock().unwrap().clone()
    }

    /// What was piped to `run_with_stdin`, in order. Not part of `calls()`.
    pub fn stdins(&self) -> Vec<Vec<u8>> {
        self.stdins.lock().unwrap().clone()
    }
}

impl Runner for Recorder {
    fn run(&self, argv: &[&str]) -> io::Result<Output> {
        self.calls
            .lock()
            .unwrap()
            .push(argv.iter().map(|s| s.to_string()).collect());
        Ok(success_output())
    }

    fn run_with_stdin(&self, argv: &[&str], stdin: &[u8]) -> io::Result<Output> {
        self.stdins.lock().unwrap().push(stdin.to_vec());
        self.run(argv)
    }
}

#[cfg(unix)]
fn success_output() -> Output {
    use std::os::unix::process::ExitStatusExt;
    Output {
        status: std::process::ExitStatus::from_raw(0),
        stdout: Vec::new(),
        stderr: Vec::new(),
    }
}

#[cfg(not(unix))]
fn success_output() -> Output {
    unreachable!("pikko-os-core targets unix only")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TargetError {
    NotAbsolute,
    NotUtf8,
    ParentComponent,
    ShellMetacharacter(char),
    DoesNotExist,
    NotADirectory,
    /// `/` was given through a binary's command line.
    RootRefusedOnCommandLine,
}

impl std::fmt::Display for TargetError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotAbsolute => write!(f, "the target path must be absolute"),
            Self::NotUtf8 => write!(f, "the target path must be plain text"),
            Self::ParentComponent => write!(f, "the target path must not contain \"..\""),
            Self::ShellMetacharacter(c) => {
                write!(f, "the target path contains a forbidden character {c:?}")
            }
            Self::DoesNotExist => write!(f, "the target directory does not exist"),
            Self::NotADirectory => write!(f, "the target is not a directory"),
            Self::RootRefusedOnCommandLine => {
                write!(f, "the real root \"/\" is not accepted on a command line")
            }
        }
    }
}

impl std::error::Error for TargetError {}

/// What a step acts on. `Host` is the running system (online `systemctl`);
/// `Root(r)` is an offline root: a chroot directory, or `/` in Docker tests
/// where systemd is not PID 1.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Host,
    Root(PathBuf),
}

/// Anything the shell, a glob or a quoting layer could treat specially.
const FORBIDDEN: &[char] = &[
    ' ', '\t', '\n', '\r', '\0', ';', '&', '|', '$', '`', '(', ')', '<', '>', '*', '?', '[', ']',
    '{', '}', '!', '~', '\\', '"', '\'', '#', '^', '=', '%', ',', ':', '@',
];

impl Target {
    /// Library entry point: absolute, exists, a directory, no `..`, no shell
    /// metacharacters. `/` is allowed here.
    pub fn root(path: impl AsRef<Path>) -> Result<Target, TargetError> {
        let path = path.as_ref();
        let s = path.to_str().ok_or(TargetError::NotUtf8)?;
        if let Some(c) = s.chars().find(|c| FORBIDDEN.contains(c) || c.is_control()) {
            return Err(TargetError::ShellMetacharacter(c));
        }
        if !path.is_absolute() {
            return Err(TargetError::NotAbsolute);
        }
        if path.components().any(|c| c == Component::ParentDir) {
            return Err(TargetError::ParentComponent);
        }
        let meta = std::fs::metadata(path).map_err(|_| TargetError::DoesNotExist)?;
        if !meta.is_dir() {
            return Err(TargetError::NotADirectory);
        }
        Ok(Target::Root(path.to_path_buf()))
    }

    /// Entry point for a binary's command line: same checks, and `/` is refused.
    pub fn root_from_command_line(path: impl AsRef<Path>) -> Result<Target, TargetError> {
        let t = Target::root(path)?;
        if let Target::Root(p) = &t
            && p.components().all(|c| matches!(c, Component::RootDir))
        {
            return Err(TargetError::RootRefusedOnCommandLine);
        }
        Ok(t)
    }

    /// The root directory path for offline targets.
    pub fn path(&self) -> Option<&Path> {
        match self {
            Target::Host => None,
            Target::Root(p) => Some(p),
        }
    }
}
