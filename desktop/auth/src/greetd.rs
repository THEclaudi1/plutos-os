//! A blocking client for greetd's IPC socket (`greetd_ipc` 0.10.3).

use std::fmt;
use std::io::{self, ErrorKind};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

use greetd_ipc::codec::{Error as CodecError, SyncCodec};
use greetd_ipc::{AuthMessageType, Request, Response};
use secrecy::{ExposeSecret, SecretString};

use crate::MAX_SECRET_BYTES;

/// What greetd wants next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GreetdStep {
    /// A question to answer; `echo` is true when the answer may be shown.
    Secret {
        prompt: String,
        echo: bool,
    },
    Info(String),
    /// Authentication failed (greetd ends the session itself on this).
    Error(String),
    Authenticated,
}

pub struct GreetdClient {
    stream: UnixStream,
    /// A session was created and has not ended, been cancelled or started.
    in_session: bool,
}

impl fmt::Debug for GreetdClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GreetdClient")
            .field("in_session", &self.in_session)
            .finish_non_exhaustive()
    }
}

fn io_err(e: CodecError) -> io::Error {
    match e {
        CodecError::Eof => io::Error::new(ErrorKind::UnexpectedEof, "greetd closed the connection"),
        CodecError::Io(e) => io::Error::other(e),
        _ => io::Error::new(ErrorKind::InvalidData, "greetd sent something unreadable"),
    }
}

impl GreetdClient {
    /// Connect to the socket named by `GREETD_SOCK`.
    pub fn connect_from_env() -> io::Result<Self> {
        let path = std::env::var_os("GREETD_SOCK")
            .ok_or_else(|| io::Error::new(ErrorKind::NotFound, "GREETD_SOCK is not set"))?;
        Self::connect(Path::new(&path))
    }

    pub fn connect(path: &Path) -> io::Result<Self> {
        Ok(GreetdClient {
            stream: UnixStream::connect(path)?,
            in_session: false,
        })
    }

    fn round_trip(&mut self, req: &Request) -> io::Result<Response> {
        req.write_to(&mut self.stream).map_err(io_err)?;
        Response::read_from(&mut self.stream).map_err(io_err)
    }

    fn step(&mut self, resp: Response) -> GreetdStep {
        match resp {
            Response::Success => GreetdStep::Authenticated,
            Response::Error { description, .. } => {
                self.in_session = false; // greetd cancels the session on error
                GreetdStep::Error(description)
            }
            Response::AuthMessage {
                auth_message_type,
                auth_message,
            } => match auth_message_type {
                AuthMessageType::Visible => GreetdStep::Secret {
                    prompt: auth_message,
                    echo: true,
                },
                AuthMessageType::Secret => GreetdStep::Secret {
                    prompt: auth_message,
                    echo: false,
                },
                AuthMessageType::Info => GreetdStep::Info(auth_message),
                AuthMessageType::Error => GreetdStep::Error(auth_message),
            },
        }
    }

    pub fn create_session(&mut self, user: &str) -> io::Result<GreetdStep> {
        let resp = self.round_trip(&Request::CreateSession {
            username: user.to_owned(),
        })?;
        self.in_session = true;
        Ok(self.step(resp))
    }

    /// Answer the last prompt. `None` acknowledges an info or error message.
    /// A secret over `MAX_SECRET_BYTES` is `InvalidInput` and nothing is sent.
    pub fn answer(&mut self, secret: Option<SecretString>) -> io::Result<GreetdStep> {
        if secret
            .as_ref()
            .is_some_and(|s| s.expose_secret().len() > MAX_SECRET_BYTES)
        {
            return Err(io::Error::new(ErrorKind::InvalidInput, "secret too long"));
        }
        let response = secret.as_ref().map(|s| s.expose_secret().to_owned());
        let resp = self.round_trip(&Request::PostAuthMessageResponse { response })?;
        Ok(self.step(resp))
    }

    pub fn cancel(&mut self) -> io::Result<()> {
        if !self.in_session {
            return Ok(());
        }
        let resp = self.round_trip(&Request::CancelSession)?;
        self.in_session = false;
        match resp {
            Response::Error { description, .. } => Err(io::Error::other(description)),
            _ => Ok(()),
        }
    }

    /// Start the signed-in session with a fixed command and environment.
    pub fn start(&mut self, cmd: &[&str], env: &[&str]) -> io::Result<()> {
        let req = Request::StartSession {
            cmd: cmd.iter().map(|s| (*s).to_owned()).collect(),
            env: env.iter().map(|s| (*s).to_owned()).collect(),
        };
        match self.round_trip(&req)? {
            Response::Success => {
                self.in_session = false;
                Ok(())
            }
            Response::Error { description, .. } => Err(io::Error::other(description)),
            _ => Err(io::Error::new(
                ErrorKind::InvalidData,
                "unexpected greetd reply",
            )),
        }
    }
}

impl Drop for GreetdClient {
    /// Dropped mid-authentication: tell greetd to forget the half-open session.
    fn drop(&mut self) {
        if self.in_session {
            let _ = self.stream.set_write_timeout(Some(Duration::from_secs(1)));
            let _ = Request::CancelSession.write_to(&mut self.stream);
        }
    }
}
