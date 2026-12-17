//! Test-only process, never packaged. `music-probe <music-dir>` scans a folder
//! and runs the engine, MPRIS and `org.pikkoos.Music1` in one process on the
//! session bus, exactly as the Music host will (Task 41 reuses the same parts).
//! `PIKKO_MUSIC_SINK=fake` swaps the sound card for a silent clocked sink.
//! It plays the whole folder at start, then prints `READY` on stdout.

use pikko_music_core::engine::{Deck, Engine, Sink};
use pikko_music_core::music1::{self, MixSink};
use pikko_music_core::{Library, Mix, build_mix, mpris};
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

struct Mixer {
    lib: Mutex<Library>,
    deck: Arc<Deck>,
}

impl MixSink for Mixer {
    fn play_mix(&self, m: Mix) -> Result<(), String> {
        let tracks = build_mix(&self.lib.lock().unwrap(), m, 50);
        if tracks.is_empty() {
            return Err("There is nothing to play in that mix yet.".into());
        }
        self.deck.play_tracks(tracks);
        Ok(())
    }
}

fn main() {
    let Some(dir) = std::env::args_os().nth(1).map(PathBuf::from) else {
        eprintln!("usage: music-probe <music-dir>");
        std::process::exit(2);
    };
    let sink = if std::env::var("PIKKO_MUSIC_SINK").as_deref() == Ok("fake") {
        Sink::Fake
    } else {
        Sink::Auto
    };
    let lib = Library::open_in_memory().expect("in-memory library");
    lib.scan(&dir, &AtomicBool::new(false), &mut |_| {});
    let all = lib.tracks("", 0, 10_000);
    let deck = Deck::start(Engine::new(sink), dir);
    let mixer = Arc::new(Mixer {
        lib: Mutex::new(lib),
        deck: deck.clone(),
    });

    futures_lite::future::block_on(async {
        let handle = mpris::serve(deck.clone()).await.expect("MPRIS name");
        deck.set_on_change(move || handle.changed());
        let _music1 = music1::serve(mixer).await.expect("Music1 name");
        deck.play_tracks(all);
        println!("READY");
        let _ = std::io::stdout().flush();
        std::future::pending::<()>().await;
    });
}
