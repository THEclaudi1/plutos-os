//! Bus names shared by the engine host, Pikko Music and the tests.

/// The MPRIS name. `mpris-server` prefixes `org.mpris.MediaPlayer2.` to the
/// suffix, so the suffix alone is [`MPRIS_SUFFIX`].
pub const MPRIS_NAME: &str = "org.mpris.MediaPlayer2.pikko-music";
pub const MPRIS_SUFFIX: &str = "pikko-music";
pub const MUSIC1_NAME: &str = "org.pikkoos.Music1";
pub const MUSIC1_PATH: &str = "/org/pikkoos/Music1";
