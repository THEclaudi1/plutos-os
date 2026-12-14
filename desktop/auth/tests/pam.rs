//! PAM tests against the rig's `pikko-test` service (see rig.Dockerfile): it
//! succeeds only when the typed text equals /etc/pikko-test/passphrase, which
//! each test writes fresh and random. Nothing here is a real password.
#![cfg(target_os = "linux")]

use std::fs::{self, File, FileTimes};
use std::io::Read;
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};

use pikko_auth::{AuthOutcome, Authenticator, MAX_SECRET_BYTES, PamAuth, PamCode, map_pam};
use secrecy::SecretString;

const PASSFILE: &str = "/etc/pikko-test/passphrase";
const USER: &str = "ubuntu";

/// The passphrase file is one shared file, so tests take turns.
static LOCK: Mutex<()> = Mutex::new(());

fn random_hex() -> String {
    let mut b = [0u8; 12];
    File::open("/dev/urandom")
        .unwrap()
        .read_exact(&mut b)
        .unwrap();
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn set_passphrase(p: &str) {
    fs::write(PASSFILE, p.as_bytes()).unwrap();
}

fn secret(s: &str) -> SecretString {
    SecretString::from(s.to_owned())
}

fn pam() -> PamAuth {
    PamAuth::new("pikko-test")
}

fn with_fresh<T>(f: impl FnOnce(&str) -> T) -> T {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let pass = format!("fx-{}", random_hex());
    set_passphrase(&pass);
    let out = f(&pass);
    let _ = fs::remove_file(PASSFILE);
    out
}

#[test]
fn right_passphrase_succeeds() {
    with_fresh(|p| assert_eq!(pam().authenticate(USER, secret(p)), AuthOutcome::Success));
}

#[test]
fn wrong_passphrase_is_wrong() {
    with_fresh(|p| {
        assert_eq!(
            pam().authenticate(USER, secret(&format!("{p}x"))),
            AuthOutcome::Wrong
        );
        assert_eq!(pam().authenticate(USER, secret("nope")), AuthOutcome::Wrong);
    });
}

#[test]
fn empty_passphrase_is_wrong_not_panic() {
    with_fresh(|_| assert_eq!(pam().authenticate(USER, secret("")), AuthOutcome::Wrong));
    // An empty file must authenticate nobody either.
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    set_passphrase("");
    assert_eq!(pam().authenticate(USER, secret("")), AuthOutcome::Wrong);
    let _ = fs::remove_file(PASSFILE);
}

#[test]
fn tamil_passphrase_round_trips() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let pass = format!("தமிழ் கடவுச்சொல் {}", random_hex());
    set_passphrase(&pass);
    assert_eq!(
        pam().authenticate(USER, secret(&pass)),
        AuthOutcome::Success
    );
    assert_eq!(pam().authenticate(USER, secret("தமிழ்")), AuthOutcome::Wrong);
    let _ = fs::remove_file(PASSFILE);
}

#[test]
fn oversized_secret_is_wrong_and_never_truncated() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    // 511 bytes is the longest passphrase PAM may see.
    let head = format!("p{}", random_hex());
    let pass = format!("{head}{}", "a".repeat(MAX_SECRET_BYTES - head.len()));
    assert_eq!(pass.len(), MAX_SECRET_BYTES);
    set_passphrase(&pass);

    // The PAM script reads the passphrase file whenever it runs; an access
    // time of 1970 shows whether it ran (relatime refreshes it on a read).
    let ran = || {
        fs::metadata(PASSFILE).unwrap().accessed().unwrap()
            > SystemTime::UNIX_EPOCH + Duration::from_secs(3600)
    };
    let reset = || {
        let f = File::options().write(true).open(PASSFILE).unwrap();
        f.set_times(FileTimes::new().set_accessed(SystemTime::UNIX_EPOCH))
            .unwrap();
        assert!(!ran(), "could not reset the access time on this filesystem");
    };

    // Control: a right secret does run the script, so the check can see it.
    reset();
    assert_eq!(
        pam().authenticate(USER, secret(&pass)),
        AuthOutcome::Success
    );
    assert!(
        ran(),
        "access time did not move: this filesystem cannot show the script ran"
    );

    reset();
    let start = Instant::now();
    let huge = "x".repeat(10_000);
    assert_eq!(pam().authenticate(USER, secret(&huge)), AuthOutcome::Wrong);
    // 600 bytes whose first 511 are the right passphrase: truncation would succeed.
    let long = format!("{pass}{}", "z".repeat(600 - MAX_SECRET_BYTES));
    assert_eq!(long.len(), 600);
    assert_eq!(pam().authenticate(USER, secret(&long)), AuthOutcome::Wrong);
    assert!(start.elapsed() < Duration::from_secs(5));
    assert!(!ran(), "the PAM script ran for an oversized secret");
    let _ = fs::remove_file(PASSFILE);
}

#[test]
fn unknown_service_is_unavailable() {
    with_fresh(|p| {
        let a = PamAuth::new("pikko-no-such-service");
        assert_eq!(a.authenticate(USER, secret(p)), AuthOutcome::Unavailable);
        assert_eq!(
            PamAuth::new("../pam.d/pikko-test").authenticate(USER, secret(p)),
            AuthOutcome::Unavailable
        );
    });
}

#[test]
fn maps_pam_codes() {
    let rows = [
        (PamCode::Success, AuthOutcome::Success),
        (PamCode::AuthErr, AuthOutcome::Wrong),
        (PamCode::MaxTries, AuthOutcome::TooManyTries),
        (PamCode::AcctExpired, AuthOutcome::Unavailable),
        (PamCode::NewAuthtokReqd, AuthOutcome::NeedsNewPassword),
        (PamCode::UserUnknown, AuthOutcome::Wrong),
        (PamCode::Other(7), AuthOutcome::Unavailable),
    ];
    for (code, want) in rows {
        assert_eq!(map_pam(code), want, "{code:?}");
    }
}
