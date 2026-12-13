use pikko_syscore::crash::*;
use std::time::{Duration, Instant};

const COREDUMP: &str = include_str!("fixtures/coredump.json");
const OOMD: &str = include_str!("fixtures/oomd.json");

fn crash(comm: &str, signal: &str, unit: Option<&str>) -> Crash {
    Crash {
        pid: 1,
        comm: comm.into(),
        exe: format!("/usr/bin/{comm}"),
        signal: signal.into(),
        user_unit: unit.map(Into::into),
        at_unix: 1,
        trace: String::new(),
    }
}

#[test]
fn coredump_line_parses() {
    assert_eq!(COREDUMP_MESSAGE_ID, "fc2e22bc6ee647b6b90729ab34a250b1");
    match parse_journal_line(COREDUMP) {
        Some(SystemEvent::Crash(c)) => {
            assert_eq!(c.pid, 4242);
            assert_eq!(c.comm, "gimp");
            assert_eq!(c.exe, "/usr/bin/gimp");
            assert_eq!(c.signal, "SIGSEGV");
            assert_eq!(
                c.user_unit.as_deref(),
                Some("app-pikko-org.gimp.GIMP-a1b2c3.scope")
            );
            assert_eq!(c.at_unix, 1764500000);
            assert!(c.trace.contains("Stack trace of thread 4242"));
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn oomd_line_parses() {
    match parse_journal_line(OOMD) {
        Some(SystemEvent::OomKill(o)) => {
            assert_eq!(o.unit, "app-pikko-org.gimp.GIMP-a1b2c3.scope");
            assert_eq!(o.at_unix, 1764500123);
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn unrelated_line_is_none() {
    assert!(parse_journal_line("not json").is_none());
    assert!(parse_journal_line(r#"{"MESSAGE":"hello","SYSLOG_IDENTIFIER":"sshd"}"#).is_none());
    assert!(
        parse_journal_line(r#"{"SYSLOG_IDENTIFIER":"systemd-oomd","MESSAGE":"Swap is low"}"#)
            .is_none()
    );
    // control characters where they must not be
    let bad = COREDUMP.replace(
        "\"gimp\",\"COREDUMP_EXE\"",
        "\"gi\\u0007mp\",\"COREDUMP_EXE\"",
    );
    assert_ne!(bad, COREDUMP);
    assert!(parse_journal_line(&bad).is_none());
    let bad_pid = COREDUMP.replace("\"4242\",\"COREDUMP_UID\"", "\"x\",\"COREDUMP_UID\"");
    assert!(parse_journal_line(&bad_pid).is_none());
}

#[test]
fn shell_and_agentd_crashes_not_reportable() {
    for n in [
        "pikko-shell",
        "pikko-safe",
        "agentd",
        "labwc",
        "pikko-labwc",
        "WebKitWebProcess",
        "WebKitNetworkProcess",
        "WebKitGPUProcess",
    ] {
        assert!(!is_reportable(&crash(n, "SIGSEGV", None)), "{n}");
    }
    assert!(is_reportable(&crash("gimp", "SIGSEGV", None)));
    for s in ["SIGABRT", "SIGBUS", "SIGILL", "SIGFPE"] {
        assert!(is_reportable(&crash("gimp", s, None)), "{s}");
    }
}

#[test]
fn sigkill_not_reportable() {
    for s in ["SIGKILL", "SIGTERM", "SIGINT", ""] {
        assert!(!is_reportable(&crash("gimp", s, None)), "{s}");
    }
}

#[test]
fn app_from_scope_name() {
    assert_eq!(
        app_from_unit("app-pikko-org.gimp.GIMP-a1b2c3.scope").as_deref(),
        Some("org.gimp.GIMP")
    );
    assert_eq!(
        app_from_unit("app-pikko-firefox-12345.scope").as_deref(),
        Some("firefox")
    );
    assert_eq!(app_from_unit("app-gnome-firefox-12345.scope"), None);
    assert_eq!(app_from_unit("session-3.scope"), None);
    assert_eq!(app_from_unit("app-pikko-.scope"), None);
    assert_eq!(app_from_unit("app-pikko-x-1.service"), None);
}

#[test]
fn display_name_uses_desktop_name_then_comm_then_none() {
    let lookup = |id: &str| (id == "org.gimp.GIMP").then(|| "GIMP".to_string());
    let c = crash("gimp", "SIGSEGV", Some("app-pikko-org.gimp.GIMP-a1.scope"));
    assert_eq!(
        display_name(&c, lookup),
        Some(("GIMP".into(), Some("org.gimp.GIMP".into())))
    );
    // no user unit: comm, no Reopen
    let c = crash("mytool", "SIGSEGV", None);
    assert_eq!(display_name(&c, lookup), Some(("mytool".into(), None)));
    // unit not started by Pikko's launcher: comm, no Reopen
    let c = crash("mytool", "SIGSEGV", Some("app-gnome-x-1.scope"));
    assert_eq!(display_name(&c, lookup), Some(("mytool".into(), None)));
    // Pikko unit the lookup does not know: comm, no Reopen
    let c = crash("mytool", "SIGSEGV", Some("app-pikko-unknown-1.scope"));
    assert_eq!(display_name(&c, lookup), Some(("mytool".into(), None)));
    // control characters in comm: None
    let c = crash("my\u{7}tool", "SIGSEGV", None);
    assert_eq!(display_name(&c, lookup), None);
    // too long
    let c = crash(&"a".repeat(33), "SIGSEGV", None);
    assert_eq!(display_name(&c, lookup), None);
}

#[test]
fn crash_loop_coalesces_to_one_notice() {
    let mut co = Coalescer::default();
    let t0 = Instant::now();
    assert_eq!(co.record("gimp", t0), Coalesced::First);
    for i in 1..10u32 {
        let t = t0 + Duration::from_secs(u64::from(i) * 50 / 9);
        assert_eq!(co.record("gimp", t), Coalesced::Repeat { count: i + 1 });
    }
    // a different app is its own notice
    assert_eq!(
        co.record("other", t0 + Duration::from_secs(50)),
        Coalesced::First
    );
    assert_eq!(
        co.record("gimp", t0 + Duration::from_secs(111)),
        Coalesced::First
    );
}

#[test]
fn report_text_has_no_home_path_or_username() {
    let trace = "#0 /home/kavin/Documents/tax.pdf opened by kavin on kavin-laptop\n\
                 #1 /run/user/1000/x and (/var/lib/foo) and /usr/lib/libc.so.6 and /opt/app/bin\n\
                 #2 ~ stays";
    let out = scrub(trace, "/home/kavin", "kavin", "kavin-laptop");
    for bad in [
        "/home/kavin",
        "kavin",
        "laptop",
        "tax.pdf",
        "/run/user",
        "/var/lib",
    ] {
        assert!(!out.contains(bad), "{bad} in {out}");
    }
    assert!(out.contains("<path>"));
    assert!(out.contains("/usr/lib/libc.so.6"));
    assert!(out.contains("/opt/app/bin"));
}

#[test]
fn report_url_under_6000_chars_with_huge_trace() {
    let mut c = crash("gimp", "SIGSEGV", None);
    c.trace = "#0 0x7f00 ünï (libgimp.so + 0x1234) é\n".repeat(5000);
    let ctx = ScrubCtx {
        home: "/home/kavin".into(),
        user: "kavin".into(),
        host: "pikko".into(),
    };
    let url = report_url(&c, "GIMP & Co", "0.1.0", "0.1.0-os", &ctx);
    assert!(
        url.starts_with("https://github.com/plutos-operating-system/plutos-os/issues/new?title=")
    );
    assert!(url.chars().count() <= 6000);
    assert!(url.contains("&body="));
    assert!(url.is_ascii());
    assert!(!url.contains(' '));
}

#[test]
fn report_url_holds_app_versions_signal_and_12_lines() {
    let mut c = crash("gimp", "SIGSEGV", None);
    c.trace = (0..30).map(|i| format!("line{i:02}\n")).collect();
    let ctx = ScrubCtx::default();
    let url = report_url(&c, "GIMP", "1.2.3", "9.9", &ctx);
    assert!(url.contains("GIMP") && url.contains("1.2.3") && url.contains("9.9"));
    assert!(url.contains("SIGSEGV"));
    assert!(url.contains("line11"));
    assert!(!url.contains("line12"));
}
