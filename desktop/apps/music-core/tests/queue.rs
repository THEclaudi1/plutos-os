mod common;
use common::track;
use pikko_music_core::{Queue, Repeat};

fn q(n: usize) -> Queue {
    Queue::new(
        (0..n)
            .map(|i| track(&format!("{i}.mp3"), &format!("t{i}")))
            .collect(),
    )
}
fn titles(q: &Queue) -> Vec<String> {
    q.tracks().iter().map(|t| t.title.clone()).collect()
}

#[test]
fn queue_shuffle_keeps_current_first() {
    let mut a = q(20);
    a.jump(7);
    a.shuffle(42);
    assert_eq!(a.current().unwrap().title, "t7");
    assert_eq!(a.tracks()[0].title, "t7");
    let mut sorted = titles(&a);
    sorted.sort();
    let mut orig = titles(&q(20));
    orig.sort();
    assert_eq!(sorted, orig, "same tracks");
    let mut b = q(20);
    b.jump(7);
    b.shuffle(42);
    assert_eq!(titles(&a), titles(&b), "deterministic per seed");
    let mut c = q(20);
    c.jump(7);
    c.shuffle(43);
    assert_ne!(titles(&a), titles(&c));
}

#[test]
fn repeat_all_wraps_and_repeat_one_stays() {
    let mut a = q(3);
    assert_eq!(a.next().unwrap().title, "t1");
    assert_eq!(a.next().unwrap().title, "t2");
    assert!(a.next().is_none(), "Off stops at the end");
    assert_eq!(a.current().unwrap().title, "t2");
    a.repeat = Repeat::All;
    assert_eq!(a.next().unwrap().title, "t0");
    assert_eq!(a.previous().unwrap().title, "t2");
    a.repeat = Repeat::One;
    assert_eq!(a.next().unwrap().title, "t2");
    assert_eq!(a.next().unwrap().title, "t2");
    assert!(a.jump(9).is_none());
    assert_eq!(a.jump(0).unwrap().title, "t0");
}

#[test]
fn empty_queue_is_safe() {
    let mut e = q(0);
    assert!(e.current().is_none() && e.next().is_none() && e.previous().is_none());
    e.shuffle(1);
}
