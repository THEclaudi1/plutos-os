//! The sign-in conversation with greetd, on one worker thread (the client is
//! blocking). The page and the native password field never see this: main
//! sends [`Cmd`]s in and gets [`Out`]s back.
//!
//! pick a person -> `create_session(name)` -> a secret question -> the typed
//! secret -> `Authenticated` -> `start(["/usr/bin/pikko-session"], [])`.
//! A wrong password begins a new session for the same person. Back, or five
//! minutes with no answer, cancels the half-open session.

use std::io;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::Duration;

use pikko_auth::{GreetdClient, GreetdStep, MAX_SECRET_BYTES};
use secrecy::{ExposeSecret, SecretString};

/// The only session the greeter ever starts (R10): a constant, never taken
/// from a page, a file or the environment.
pub const SESSION_CMD: [&str; 1] = ["/usr/bin/pikko-session"];

/// How long a half-open sign-in waits for the password.
pub const TIMEOUT: Duration = Duration::from_secs(300);

/// An information message is answered with nothing; this many in a row is a
/// greetd that will not stop talking.
const MAX_INFOS: u32 = 8;

/// The part of greetd the flow uses (so tests can stand in for it).
pub trait Greetd {
    fn create_session(&mut self, user: &str) -> io::Result<GreetdStep>;
    fn answer(&mut self, secret: Option<SecretString>) -> io::Result<GreetdStep>;
    fn cancel(&mut self) -> io::Result<()>;
    fn start(&mut self, cmd: &[&str], env: &[&str]) -> io::Result<()>;
}

impl Greetd for GreetdClient {
    fn create_session(&mut self, user: &str) -> io::Result<GreetdStep> {
        GreetdClient::create_session(self, user)
    }
    fn answer(&mut self, secret: Option<SecretString>) -> io::Result<GreetdStep> {
        GreetdClient::answer(self, secret)
    }
    fn cancel(&mut self) -> io::Result<()> {
        GreetdClient::cancel(self)
    }
    fn start(&mut self, cmd: &[&str], env: &[&str]) -> io::Result<()> {
        GreetdClient::start(self, cmd, env)
    }
}

/// What main asks of the worker. Closing the channel ends it.
pub enum Cmd {
    /// Begin a sign-in for this login name (any half-open one is cancelled).
    Select(String),
    /// The typed secret, for the question greetd asked last.
    Answer(SecretString),
    /// Back: forget the half-open sign-in.
    Cancel,
}

/// What the worker reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Out {
    /// greetd is waiting for the password.
    Ready,
    /// The password was wrong (or too long to send). After a wrong one a new
    /// session has been begun, and `Ready` follows.
    Wrong,
    /// Five minutes passed with no answer; the sign-in was cancelled.
    Expired,
    /// greetd started the session. The greeter's work is done.
    Started,
    /// greetd refused or said something unexpected; the sign-in is over.
    Unavailable,
    /// The connection to greetd is gone.
    Lost,
}

/// What a submit does (empty is never sent; too long is wrong and never sent).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Submit {
    Ignore,
    Wrong,
    Run,
}

pub fn decide(busy: bool, bytes: usize) -> Submit {
    if busy || bytes == 0 {
        Submit::Ignore
    } else if bytes > MAX_SECRET_BYTES {
        Submit::Wrong
    } else {
        Submit::Run
    }
}

#[derive(PartialEq)]
enum Next {
    /// A session is open and waiting for the password.
    Open,
    /// No session is open.
    Closed,
    /// Finished (started or lost).
    End,
}

/// Follows greetd's steps until it wants the password, the sign-in ends or
/// the session starts. `retry_for` begins a new session for that person once
/// after an error (a wrong password).
fn drive<G: Greetd>(
    g: &mut G,
    mut step: GreetdStep,
    retry_for: Option<&str>,
    out: &dyn Fn(Out),
) -> Next {
    let mut infos = 0;
    let mut retried = false;
    loop {
        match step {
            GreetdStep::Secret { .. } => {
                out(Out::Ready);
                return Next::Open;
            }
            GreetdStep::Info(_) => {
                infos += 1;
                if infos > MAX_INFOS {
                    let _ = g.cancel();
                    out(Out::Unavailable);
                    return Next::Closed;
                }
                match g.answer(None) {
                    Ok(s) => step = s,
                    Err(_) => {
                        out(Out::Lost);
                        return Next::End;
                    }
                }
            }
            GreetdStep::Error(_) => {
                // greetd ended the session itself.
                let Some(user) = retry_for.filter(|_| !retried) else {
                    out(Out::Unavailable);
                    return Next::Closed;
                };
                retried = true;
                out(Out::Wrong);
                match g.create_session(user) {
                    Ok(s) => step = s,
                    Err(_) => {
                        out(Out::Lost);
                        return Next::End;
                    }
                }
            }
            GreetdStep::Authenticated => {
                return match g.start(&SESSION_CMD, &[]) {
                    Ok(()) => {
                        out(Out::Started);
                        Next::End
                    }
                    Err(_) => {
                        let _ = g.cancel();
                        out(Out::Unavailable);
                        Next::Closed
                    }
                };
            }
        }
    }
}

/// The worker loop. Returns when the channel closes, greetd is lost or the
/// session started.
pub fn run<G: Greetd>(mut g: G, rx: Receiver<Cmd>, timeout: Duration, out: impl Fn(Out)) {
    let mut user: Option<String> = None;
    loop {
        let cmd = if user.is_some() {
            match rx.recv_timeout(timeout) {
                Ok(c) => c,
                Err(RecvTimeoutError::Timeout) => {
                    let _ = g.cancel();
                    user = None;
                    out(Out::Expired);
                    continue;
                }
                Err(RecvTimeoutError::Disconnected) => return,
            }
        } else {
            match rx.recv() {
                Ok(c) => c,
                Err(_) => return,
            }
        };
        match cmd {
            Cmd::Select(name) => {
                if user.take().is_some() {
                    let _ = g.cancel();
                }
                match g.create_session(&name) {
                    Ok(step) => match drive(&mut g, step, Some(&name), &out) {
                        Next::Open => user = Some(name),
                        Next::Closed => {}
                        Next::End => return,
                    },
                    Err(_) => {
                        out(Out::Lost);
                        return;
                    }
                }
            }
            Cmd::Cancel => {
                if user.take().is_some() {
                    let _ = g.cancel();
                }
            }
            Cmd::Answer(secret) => {
                let Some(name) = user.clone() else { continue };
                match decide(false, secret.expose_secret().len()) {
                    Submit::Ignore => continue,
                    Submit::Wrong => {
                        out(Out::Wrong);
                        continue;
                    }
                    Submit::Run => {}
                }
                match g.answer(Some(secret)) {
                    Ok(step) => match drive(&mut g, step, Some(&name), &out) {
                        Next::Open => {}
                        Next::Closed => user = None,
                        Next::End => return,
                    },
                    Err(_) => {
                        out(Out::Lost);
                        return;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::mpsc;

    /// A scripted greetd: `Err` as a reply means the connection is gone.
    #[derive(Default)]
    struct Fake {
        creates: Vec<String>,
        answers: Vec<Option<String>>,
        cancels: u32,
        started: Vec<(Vec<String>, Vec<String>)>,
        steps: Vec<io::Result<GreetdStep>>,
    }

    fn ask() -> GreetdStep {
        GreetdStep::Secret {
            prompt: "Password:".into(),
            echo: false,
        }
    }

    struct Handle(Rc<RefCell<Fake>>);

    impl Greetd for Handle {
        fn create_session(&mut self, user: &str) -> io::Result<GreetdStep> {
            let mut f = self.0.borrow_mut();
            f.creates.push(user.to_owned());
            f.steps.remove(0)
        }
        fn answer(&mut self, secret: Option<SecretString>) -> io::Result<GreetdStep> {
            let mut f = self.0.borrow_mut();
            f.answers.push(secret.map(|s| s.expose_secret().to_owned()));
            f.steps.remove(0)
        }
        fn cancel(&mut self) -> io::Result<()> {
            self.0.borrow_mut().cancels += 1;
            Ok(())
        }
        fn start(&mut self, cmd: &[&str], env: &[&str]) -> io::Result<()> {
            self.0.borrow_mut().started.push((
                cmd.iter().map(|s| (*s).to_owned()).collect(),
                env.iter().map(|s| (*s).to_owned()).collect(),
            ));
            Ok(())
        }
    }

    fn run_script(
        steps: Vec<io::Result<GreetdStep>>,
        cmds: Vec<Cmd>,
        timeout: Duration,
    ) -> (Rc<RefCell<Fake>>, Vec<Out>) {
        let fake = Rc::new(RefCell::new(Fake {
            steps,
            ..Fake::default()
        }));
        let (tx, rx) = mpsc::channel();
        for c in cmds {
            tx.send(c).unwrap();
        }
        drop(tx);
        let outs = RefCell::new(Vec::new());
        run(Handle(fake.clone()), rx, timeout, |o| {
            outs.borrow_mut().push(o)
        });
        (fake, outs.into_inner())
    }

    fn secret(s: &str) -> Cmd {
        Cmd::Answer(SecretString::from(s.to_owned()))
    }

    #[test]
    fn right_password_starts_the_exact_session() {
        let (fake, outs) = run_script(
            vec![Ok(ask()), Ok(GreetdStep::Authenticated)],
            vec![Cmd::Select("asha".into()), secret("pw")],
            TIMEOUT,
        );
        assert_eq!(outs, [Out::Ready, Out::Started]);
        let f = fake.borrow();
        assert_eq!(
            f.started,
            [(
                vec!["/usr/bin/pikko-session".to_owned()],
                Vec::<String>::new()
            )]
        );
        assert_eq!(f.answers, [Some("pw".to_owned())]);
    }

    #[test]
    fn wrong_password_begins_a_new_session_for_the_same_person() {
        let (fake, outs) = run_script(
            vec![Ok(ask()), Ok(GreetdStep::Error("no".into())), Ok(ask())],
            vec![Cmd::Select("asha".into()), secret("bad")],
            TIMEOUT,
        );
        assert_eq!(outs, [Out::Ready, Out::Wrong, Out::Ready]);
        assert_eq!(fake.borrow().creates, ["asha", "asha"]);
    }

    #[test]
    fn oversized_secret_is_wrong_and_not_sent() {
        let big = "a".repeat(MAX_SECRET_BYTES + 1);
        let (fake, outs) = run_script(
            vec![Ok(ask())],
            vec![Cmd::Select("asha".into()), secret(&big)],
            TIMEOUT,
        );
        assert_eq!(outs, [Out::Ready, Out::Wrong]);
        assert!(fake.borrow().answers.is_empty());
    }

    #[test]
    fn empty_secret_is_not_sent() {
        let (fake, outs) = run_script(
            vec![Ok(ask())],
            vec![Cmd::Select("asha".into()), secret("")],
            TIMEOUT,
        );
        assert_eq!(outs, [Out::Ready]);
        assert!(fake.borrow().answers.is_empty());
    }

    #[test]
    fn exactly_the_limit_is_sent() {
        let max = "a".repeat(MAX_SECRET_BYTES);
        let (fake, _) = run_script(
            vec![Ok(ask()), Ok(GreetdStep::Authenticated)],
            vec![Cmd::Select("asha".into()), secret(&max)],
            TIMEOUT,
        );
        assert_eq!(fake.borrow().answers.len(), 1);
    }

    #[test]
    fn back_cancels_the_half_open_session() {
        let (fake, outs) = run_script(
            vec![Ok(ask())],
            vec![Cmd::Select("asha".into()), Cmd::Cancel, Cmd::Cancel],
            TIMEOUT,
        );
        assert_eq!(outs, [Out::Ready]);
        assert_eq!(
            fake.borrow().cancels,
            1,
            "only the open session is cancelled"
        );
    }

    #[test]
    fn picking_another_person_cancels_the_first() {
        let (fake, _) = run_script(
            vec![Ok(ask()), Ok(ask())],
            vec![Cmd::Select("asha".into()), Cmd::Select("ravi".into())],
            TIMEOUT,
        );
        let f = fake.borrow();
        assert_eq!(f.creates, ["asha", "ravi"]);
        assert_eq!(f.cancels, 1);
    }

    #[test]
    fn a_timeout_cancels() {
        let fake = Rc::new(RefCell::new(Fake {
            steps: vec![Ok(ask())],
            ..Fake::default()
        }));
        let (tx, rx) = mpsc::channel();
        tx.send(Cmd::Select("asha".into())).unwrap();
        let outs = RefCell::new(Vec::new());
        // The sender stays alive, so the wait ends by the timeout; the next
        // report ends the run by closing the channel.
        let keep = RefCell::new(Some(tx));
        run(Handle(fake.clone()), rx, Duration::from_millis(50), |o| {
            outs.borrow_mut().push(o);
            if o == Out::Expired {
                keep.borrow_mut().take();
            }
        });
        assert_eq!(outs.into_inner(), [Out::Ready, Out::Expired]);
        assert_eq!(fake.borrow().cancels, 1);
    }

    #[test]
    fn info_messages_are_acknowledged_with_nothing() {
        let (fake, outs) = run_script(
            vec![Ok(GreetdStep::Info("hello".into())), Ok(ask())],
            vec![Cmd::Select("asha".into())],
            TIMEOUT,
        );
        assert_eq!(outs, [Out::Ready]);
        assert_eq!(fake.borrow().answers, [None]);
    }

    #[test]
    fn a_dead_connection_is_lost() {
        let (_, outs) = run_script(
            vec![Err(io::Error::other("gone"))],
            vec![Cmd::Select("asha".into())],
            TIMEOUT,
        );
        assert_eq!(outs, [Out::Lost]);
    }

    #[test]
    fn decide_rules() {
        assert_eq!(decide(false, 0), Submit::Ignore);
        assert_eq!(decide(true, 5), Submit::Ignore);
        assert_eq!(decide(false, 1), Submit::Run);
        assert_eq!(decide(false, MAX_SECRET_BYTES), Submit::Run);
        assert_eq!(decide(false, MAX_SECRET_BYTES + 1), Submit::Wrong);
    }
}
