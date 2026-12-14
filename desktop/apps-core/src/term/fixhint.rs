//! What the fix card can say about a failed command without asking anyone.
//!
//! `local_hint` reads the command's output on this device and never sends it
//! anywhere. `fix_question` builds the one sentence an "ask the assistant"
//! would send: the command line and the exit code, never any output. The card
//! shows that exact sentence before anything is sent.

use super::ask::validate_suggestion;

const MAX_QUESTION_COMMAND_CHARS: usize = 300;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hint {
    /// One plain sentence about what went wrong.
    pub text: String,
    /// A command that would help, to be put at the prompt, never run for the person.
    pub command: Option<String>,
    /// A longer plain explanation, shown on "Explain".
    pub explain: String,
}

/// A hint from the command, its exit code and its output (read locally), or `None`.
pub fn local_hint(command: &str, exit: i32, output: &str) -> Option<Hint> {
    if let Some(port) = port_in_use(output) {
        // The command must be one the card may put at the prompt.
        let cmd = validate_suggestion(&format!("lsof -i :{port}")).ok();
        return Some(Hint {
            text: format!("Port {port} is already in use by another program."),
            command: cmd,
            explain: format!(
                "Only one program can listen on port {port} at a time. Something you started earlier is probably still running. \
                 The command shows which program holds the port, so you can stop it and start again."
            ),
        });
    }
    if exit == 127 || output.contains("command not found") {
        let name = missing_command(output)
            .or_else(|| command.split_whitespace().next().map(str::to_string))?;
        let name: String = name.chars().filter(|c| !c.is_control()).take(60).collect();
        if name.is_empty() {
            return None;
        }
        return Some(Hint {
            text: format!("\u{201c}{name}\u{201d} was not found."),
            command: None,
            explain: format!(
                "The shell looked for a program called {name} and could not find it. It may not be installed on this computer, \
                 or the name may be spelled differently."
            ),
        });
    }
    None
}

fn port_after(s: &str) -> Option<u16> {
    let digits: String = s.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse::<u16>().ok().filter(|p| *p > 0)
}

/// The port in an "address already in use" failure, from node, python, go and friends.
pub fn port_in_use(output: &str) -> Option<u16> {
    for line in output.lines() {
        let l = line.to_ascii_lowercase();
        if !(l.contains("eaddrinuse")
            || l.contains("address already in use")
            || l.contains("address in use"))
        {
            continue;
        }
        // `port 3000`
        if let Some(i) = l.find("port ")
            && let Some(p) = port_after(&l[i + 5..])
        {
            return Some(p);
        }
        // `:::3000`, `0.0.0.0:8080`: the last `:digits` on the line.
        let mut best = None;
        for (i, c) in l.char_indices() {
            if c == ':'
                && let Some(p) = port_after(&l[i + 1..])
            {
                best = Some(p);
            }
        }
        if best.is_some() {
            return best;
        }
        // python: ('127.0.0.1', 5000)
        if let Some(i) = l.find("', ")
            && let Some(p) = port_after(&l[i + 3..])
        {
            return Some(p);
        }
    }
    None
}

/// The program name in "bash: foo: command not found" or "zsh: command not found: foo".
fn missing_command(output: &str) -> Option<String> {
    for line in output.lines() {
        if let Some(i) = line.find("command not found: ") {
            let name = line[i + "command not found: ".len()..].trim();
            if !name.is_empty() {
                return Some(name.to_string());
            }
        }
        if let Some(i) = line.find(": command not found") {
            let head = &line[..i];
            let name = head.rsplit(": ").next().unwrap_or(head).trim();
            if !name.is_empty() {
                return Some(name.to_string());
            }
        }
    }
    None
}

/// The question an ask would send: the command line and its exit code, nothing else.
/// `None` when the line is not one plain line (nothing is sent for it).
pub fn fix_question(command: &str, exit: i32) -> Option<String> {
    let command = command.trim();
    if command.is_empty() || command.chars().any(|c| c.is_control()) {
        return None;
    }
    let shown: String = command.chars().take(MAX_QUESTION_COMMAND_CHARS).collect();
    let cut = if command.chars().count() > MAX_QUESTION_COMMAND_CHARS {
        "\u{2026}"
    } else {
        ""
    };
    Some(format!(
        "The command `{shown}{cut}` failed with exit code {exit}. What single command would fix it?"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn node_port_in_use() {
        let out = "Error: listen EADDRINUSE: address already in use :::3000\n    at Server.setupListenHandle (node:net:1908:16)";
        assert_eq!(port_in_use(out), Some(3000));
        let h = local_hint("node server.js", 1, out).unwrap();
        assert_eq!(h.text, "Port 3000 is already in use by another program.");
        assert_eq!(h.command.as_deref(), Some("lsof -i :3000"));
        assert!(h.explain.contains("3000"));
    }

    #[test]
    fn other_programs_say_it_differently() {
        assert_eq!(
            port_in_use("OSError: [Errno 98] Address already in use ('127.0.0.1', 5000)"),
            Some(5000)
        );
        assert_eq!(
            port_in_use("listen tcp 0.0.0.0:8080: bind: address already in use"),
            Some(8080)
        );
        assert_eq!(
            port_in_use("address already in use on port 4000"),
            Some(4000)
        );
        assert_eq!(port_in_use("address already in use"), None);
        assert_eq!(port_in_use("all fine on :3000"), None);
        assert_eq!(port_in_use("EADDRINUSE :::99999"), None);
    }

    #[test]
    fn command_not_found_names_the_program() {
        let h = local_hint("nod server.js", 127, "bash: nod: command not found").unwrap();
        assert_eq!(h.text, "\u{201c}nod\u{201d} was not found.");
        assert!(h.command.is_none());
        let z = local_hint("nod", 127, "zsh: command not found: nod").unwrap();
        assert!(z.text.contains("nod"));
        // Output scrolled away: the first word typed still names it.
        let q = local_hint("nod x", 127, "").unwrap();
        assert!(q.text.contains("nod"));
    }

    #[test]
    fn an_ordinary_failure_has_no_local_hint() {
        assert_eq!(local_hint("make", 2, "make: *** [all] Error 1"), None);
        assert_eq!(local_hint("true", 1, ""), None);
    }

    #[test]
    fn the_question_has_the_command_and_exit_code_only() {
        let q = fix_question("npm test", 1).unwrap();
        assert_eq!(
            q,
            "The command `npm test` failed with exit code 1. What single command would fix it?"
        );
        assert_eq!(fix_question("", 1), None);
        assert_eq!(fix_question("a\nb", 1), None);
        assert_eq!(fix_question("a\u{1b}[0m", 1), None);
        let long = fix_question(&"x".repeat(1000), 2).unwrap();
        assert!(long.chars().count() < 400 && long.contains('\u{2026}'));
    }
}
