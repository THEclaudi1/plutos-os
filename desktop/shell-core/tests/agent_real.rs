//! The client against the real agentd (debug build, `--fake-system
//! --fake-cloud`). Ignored by default; in the rig:
//!   cargo build --manifest-path core/Cargo.toml -p agentd
//!   PIKKO_AGENTD_BIN="$PWD/core/target/debug/agentd" \
//!     cargo test --manifest-path desktop/Cargo.toml -p pikko-shell-core \
//!     --test agent_real -- --ignored

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use pikko_ipc::{Request, Response, Where};
use pikko_shell_core::agent::{AgentClient, AgentDown, AgentSignal, AskEvent};
use pikko_shell_core::indicator::{IndicatorKind, IndicatorModel};
use tokio::sync::mpsc;
use tokio::time::timeout;

struct Daemon(Child);

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn agentd(socket: &Path) -> Daemon {
    let bin = std::env::var_os("PIKKO_AGENTD_BIN").expect("PIKKO_AGENTD_BIN names a debug agentd");
    Daemon(
        Command::new(bin)
            .arg("--socket")
            .arg(socket)
            .args(["--fake-system", "--fake-cloud"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    )
}

fn socket_path() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("pkreal-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.join("run/agentd.sock")
}

async fn next(s: &mut mpsc::UnboundedReceiver<AgentSignal>, within: Duration) -> AgentSignal {
    timeout(within, s.recv())
        .await
        .expect("a signal in time")
        .unwrap()
}

#[tokio::test]
#[ignore = "needs PIKKO_AGENTD_BIN (run in the rig)"]
async fn real_agentd_ask_crash_and_recovery() {
    let socket = socket_path();
    let mut daemon = agentd(&socket);
    let (atx, mut activity) = mpsc::unbounded_channel();
    let client = AgentClient::new(&socket).with_activity(atx);

    let (tx, mut sig) = mpsc::unbounded_channel();
    let stream = client.signals();
    tokio::spawn(async move {
        use futures_util::StreamExt;
        let mut stream = std::pin::pin!(stream);
        while let Some(s) = stream.next().await {
            let _ = tx.send(s);
        }
    });

    let mut model = IndicatorModel::new();
    // agentd may take a moment to bind: Down first, then Up.
    let up = loop {
        match next(&mut sig, Duration::from_secs(15)).await {
            AgentSignal::Down => continue,
            s @ AgentSignal::Up(_) => break s,
            other => panic!("{other:?}"),
        }
    };
    let AgentSignal::Up(info) = &up else {
        unreachable!()
    };
    assert!(info.protocol >= 2, "{info:?}");
    model.on_signal(&up, Instant::now());

    // A streamed ask that goes to the (pretend) cloud.
    let mut seen = Vec::new();
    let reply = client
        .ask("make 3 slides about my bakery", |w| seen.push(w))
        .await
        .unwrap();
    assert_eq!(seen, vec![None, Some(Where::Cloud)]);
    assert!(
        matches!(
            reply,
            Response::Done {
                place: Some(Where::Cloud),
                ..
            }
        ),
        "{reply:?}"
    );
    // The cloud use was broadcast to the event connection too.
    let mut cloud = Vec::new();
    while cloud.len() < 2 {
        if let AgentSignal::Event(Response::CloudUse { active }) =
            next(&mut sig, Duration::from_secs(5)).await
        {
            cloud.push(active);
        }
    }
    assert_eq!(cloud, vec![true, false]);
    // The same ask, as the indicator heard it: ends however it ends.
    let mut events = Vec::new();
    while events.last() != Some(&AskEvent::Ended) {
        let a = timeout(Duration::from_secs(5), activity.recv())
            .await
            .unwrap()
            .unwrap();
        events.push(a.event);
    }
    assert_eq!(
        events,
        vec![
            AskEvent::Working(None),
            AskEvent::Working(Some(Where::Cloud)),
            AskEvent::Ended
        ]
    );

    // A plain call on its own connection.
    assert!(matches!(
        client.call(Request::Tiers).await,
        Ok(Response::Tiers(_))
    ));

    // agentd crashes with the event connection open.
    model.on_signal(
        &AgentSignal::Event(Response::CloudUse { active: true }),
        Instant::now(),
    );
    daemon.0.kill().unwrap();
    daemon.0.wait().unwrap();
    let down = next(&mut sig, Duration::from_secs(5)).await;
    assert_eq!(down, AgentSignal::Down);
    model.on_signal(&down, Instant::now());
    assert_eq!(
        model.state(Instant::now()),
        IndicatorKind::Off,
        "never stuck on coral"
    );
    assert_eq!(client.ask("hi", |_| {}).await, Err(AgentDown));

    // It comes back (systemd's restart); the indicator follows by itself.
    let back = Instant::now();
    let _daemon = agentd(&socket);
    let up = next(&mut sig, Duration::from_secs(15)).await;
    assert!(matches!(up, AgentSignal::Up(_)), "{up:?}");
    assert!(back.elapsed() < Duration::from_secs(10));
    model.on_signal(&up, Instant::now());
    assert_ne!(model.state(Instant::now()), IndicatorKind::Off);
    assert_ne!(model.state(Instant::now()), IndicatorKind::UsingCloud);
    println!("REAL AGENTD OK");
}
