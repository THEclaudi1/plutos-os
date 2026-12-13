//! `pikko-recovery`: the plain console menu behind the boot entry "Plutos recovery".
use pikko_recovery::*;
use std::io::{self, BufRead, Write};
use std::process::Command;

fn ask(prompt: &str) -> Option<String> {
    print!("{prompt}");
    io::stdout().flush().ok();
    let mut line = String::new();
    match io::stdin().lock().read_line(&mut line) {
        Ok(0) | Err(_) => None,
        Ok(_) => Some(line.trim().to_string()),
    }
}

fn yes(question: &str) -> bool {
    ask(&format!(
        "{question}\nType y to go ahead, anything else to cancel: "
    ))
    .is_some_and(|a| a == "y" || a == "Y")
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn pick_user(users: &[User], what: &str) -> Option<Vec<User>> {
    if users.is_empty() {
        println!("There are no people on this computer to {what}.");
        return None;
    }
    for (i, u) in users.iter().enumerate() {
        println!("  {}  {}", i + 1, u.name);
    }
    let a = ask(&format!("Number to {what} (or all, or Enter to cancel): "))?;
    if a == "all" {
        return Some(users.to_vec());
    }
    let n: usize = a.parse().ok()?;
    users.get(n.checked_sub(1)?).map(|u| vec![u.clone()])
}

fn go_back_to_yesterday(r: &SystemRunner) {
    let json = Command::new("pikko-snapup")
        .args(["list", "--json"])
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok());
    let rows = saved_versions(json.as_deref());
    if rows.is_empty() {
        println!("There are no saved versions to go back to.");
        return;
    }
    for (i, row) in rows.iter().enumerate() {
        println!("  {}  {}", i + 1, friendly_date(row.created_unix));
    }
    let Some(n) =
        ask("Which one? Number (or Enter to cancel): ").and_then(|a| a.parse::<usize>().ok())
    else {
        return;
    };
    let Some(row) = n.checked_sub(1).and_then(|i| rows.get(i)) else {
        println!("That is not on the list.");
        return;
    };
    if !yes(&format!(
        "Start from the version saved on {}?",
        friendly_date(row.created_unix)
    )) {
        return;
    }
    match r.run(&rollback_argv(&row.id)) {
        Ok(true) => {
            println!("Done. The next start uses that version.");
            if yes("Restart now?") {
                let _ = r.run(&reboot_argv());
            }
        }
        _ => println!("That did not work. Nothing was changed."),
    }
}

fn main() {
    let r = SystemRunner;
    println!("\nPlutos recovery\n");
    loop {
        let list = Command::new("pikko-snapup")
            .args(["list", "--json"])
            .output()
            .ok()
            .and_then(|o| String::from_utf8(o.stdout).ok());
        let facts = gather_facts(list.as_deref());
        let choices = menu(&facts);
        for c in &choices {
            println!("  {}  {}", c.number, c.title);
        }
        println!("  0  Restart the computer\n");
        let Some(a) = ask("Type a number: ") else {
            // Console closed: stop; systemd starts the menu again.
            return;
        };
        if a == "0" {
            if yes("Restart the computer?") {
                let _ = r.run(&reboot_argv());
            }
            continue;
        }
        let Some(c) = a
            .parse::<u8>()
            .ok()
            .and_then(|n| choices.iter().find(|c| c.number == n))
        else {
            println!("That is not on the list.\n");
            continue;
        };
        let passwd = std::fs::read_to_string("/etc/passwd").unwrap_or_default();
        let users = users_from_passwd(&passwd);
        match c.action {
            Action::GoBackToYesterday => go_back_to_yesterday(&r),
            Action::RepairPackages => {
                if yes(c.asks) {
                    match repair_packages(&r) {
                        Ok(true) => println!("Packages repaired."),
                        _ => println!("Some packages could not be repaired. Nothing was removed."),
                    }
                }
            }
            Action::ResetSettings => {
                if let Some(chosen) = pick_user(&users, "reset")
                    && yes(c.asks)
                {
                    let date = plain_date(now());
                    for u in &chosen {
                        println!("{}", reset_user(u, &date, &r));
                    }
                }
            }
            Action::BackToUbuntu => {
                if yes(c.asks) {
                    match r.run(&undo_argv()) {
                        Ok(true) => {
                            println!("Done. The Ubuntu desktop is back.");
                            if yes("Restart now?") {
                                let _ = r.run(&reboot_argv());
                            }
                        }
                        _ => println!("That did not work. Nothing was removed."),
                    }
                }
            }
            Action::OpenTerminal => {
                if let Some(chosen) = pick_user(&users, "open a terminal for") {
                    if let [u] = chosen.as_slice() {
                        if yes(c.asks)
                            && let Some(argv) = terminal_argv(&users, &u.name)
                        {
                            // The console asks for the password; type exit to come back.
                            let _ = r.run(&argv);
                        }
                    } else {
                        println!("Choose one person.");
                    }
                }
            }
        }
        println!();
    }
}
