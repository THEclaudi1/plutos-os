//! `pikko-hwcheck [--json] [--sleep]`: prints what will work on this computer.
//! Prints to standard output only; nothing is sent anywhere.

use pikko_hwcheck::{check, check_with_sleep, results_text, tools::RealSys};

fn main() {
    let mut json = false;
    let mut sleep = false;
    for a in std::env::args().skip(1) {
        match a.as_str() {
            "--json" => json = true,
            "--sleep" => sleep = true,
            _ => {
                eprintln!("usage: pikko-hwcheck [--json] [--sleep]");
                std::process::exit(2);
            }
        }
    }
    let r = if sleep {
        check_with_sleep(&RealSys)
    } else {
        check(&RealSys)
    };
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&r).expect("results serialise")
        );
    } else {
        print!("{}", results_text(&r));
    }
}
