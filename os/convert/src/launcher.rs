//! Starting the helper on the person's behalf. The CLI waits for it with the
//! terminal attached (so `pkexec` can ask for the password there); the app starts
//! it in the background and watches the status.

use std::io;
use std::process::{Command, Stdio};
use std::sync::Mutex;

pub trait Launcher {
    /// Run to the end with stdin, stdout and stderr inherited; the exit code.
    fn run_inherit(&self, argv: &[&str]) -> io::Result<i32>;
    /// Start and let go: no stdin, output discarded.
    fn spawn(&self, argv: &[&str]) -> io::Result<()>;
}

pub struct SystemLauncher;

impl Launcher for SystemLauncher {
    fn run_inherit(&self, argv: &[&str]) -> io::Result<i32> {
        let (prog, args) = argv
            .split_first()
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "empty argv"))?;
        let st = Command::new(prog).args(args).status()?;
        Ok(st.code().unwrap_or(1))
    }

    fn spawn(&self, argv: &[&str]) -> io::Result<()> {
        let (prog, args) = argv
            .split_first()
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "empty argv"))?;
        let mut child = Command::new(prog)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        // Reap it in the background so it never lingers as a zombie.
        std::thread::spawn(move || {
            let _ = child.wait();
        });
        Ok(())
    }
}

/// Test launcher: records every argv; `run_inherit` answers with `exit`.
pub struct RecordingLauncher {
    exit: i32,
    ran: Mutex<Vec<Vec<String>>>,
    spawned: Mutex<Vec<Vec<String>>>,
}

impl RecordingLauncher {
    pub fn new(exit: i32) -> Self {
        RecordingLauncher {
            exit,
            ran: Mutex::new(Vec::new()),
            spawned: Mutex::new(Vec::new()),
        }
    }
    /// Commands run to the end.
    pub fn calls(&self) -> Vec<Vec<String>> {
        self.ran.lock().unwrap().clone()
    }
    /// Commands started in the background.
    pub fn spawned(&self) -> Vec<Vec<String>> {
        self.spawned.lock().unwrap().clone()
    }
}

fn own(argv: &[&str]) -> Vec<String> {
    argv.iter().map(|s| s.to_string()).collect()
}

impl Launcher for RecordingLauncher {
    fn run_inherit(&self, argv: &[&str]) -> io::Result<i32> {
        self.ran.lock().unwrap().push(own(argv));
        Ok(self.exit)
    }
    fn spawn(&self, argv: &[&str]) -> io::Result<()> {
        self.spawned.lock().unwrap().push(own(argv));
        Ok(())
    }
}
