//! The shell's one web process dying: each death reloads every page once;
//! a second death within the window makes the shell exit (non-zero), so
//! systemd restarts it and, after that, the safe desktop takes over.

use std::time::{Duration, Instant};

use pikko_shell_core::webproc::{Death, WEB_DEATH_WINDOW, WebDeaths};

#[test]
fn one_death_reloads_every_view_and_counts_once() {
    let mut d = WebDeaths::default();
    let t0 = Instant::now();
    let loaded = d.generation();
    // Three views on the one process: one death, told three times.
    assert_eq!(d.died(loaded, t0), Death::Reload);
    assert_eq!(d.died(loaded, t0), Death::Reload);
    assert_eq!(
        d.died(loaded, t0 + Duration::from_millis(30)),
        Death::Reload
    );
    assert_ne!(d.generation(), loaded, "the views reload on a new process");
}

#[test]
fn a_second_death_soon_after_exits() {
    let mut d = WebDeaths::default();
    let t0 = Instant::now();
    let first = d.generation();
    assert_eq!(d.died(first, t0), Death::Reload);
    assert_eq!(d.died(first, t0), Death::Reload);
    // The reloaded pages die again, a few seconds later.
    let second = d.generation();
    assert_eq!(d.died(second, t0 + Duration::from_secs(3)), Death::Exit);
}

#[test]
fn deaths_far_apart_each_reload() {
    let mut d = WebDeaths::default();
    let t0 = Instant::now();
    assert_eq!(d.died(d.generation(), t0), Death::Reload);
    let later = t0 + WEB_DEATH_WINDOW + Duration::from_millis(1);
    assert_eq!(d.died(d.generation(), later), Death::Reload);
    let much_later = later + WEB_DEATH_WINDOW + Duration::from_secs(5);
    assert_eq!(d.died(d.generation(), much_later), Death::Reload);
    // But two close together still exit.
    assert_eq!(
        d.died(d.generation(), much_later + Duration::from_secs(9)),
        Death::Exit
    );
}

#[test]
fn the_window_is_ten_seconds() {
    assert_eq!(WEB_DEATH_WINDOW, Duration::from_secs(10));
}
