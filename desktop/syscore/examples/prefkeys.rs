//! Prints `schema key` for every PrefKey (used by t_schemas.sh);
//! with `--owned-elsewhere`, only the keys another sub-project owns.
use pikko_syscore::prefs::{KEYS_OWNED_ELSEWHERE, PrefKey};

fn main() {
    let owned_only = std::env::args().any(|a| a == "--owned-elsewhere");
    for k in PrefKey::ALL {
        if owned_only && !KEYS_OWNED_ELSEWHERE.contains(&k) {
            continue;
        }
        let s = k.spec();
        println!("{} {}", s.schema, s.key);
    }
}
