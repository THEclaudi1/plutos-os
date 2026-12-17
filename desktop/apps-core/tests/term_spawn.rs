use pikko_apps_core::term::spawn::plan;
use std::path::Path;

fn get<'a>(p: &'a pikko_apps_core::term::spawn::SpawnPlan, k: &str) -> Option<&'a str> {
    p.env.iter().find(|(a, _)| a == k).map(|(_, v)| v.as_str())
}

#[test]
fn bash_plan_is_rcfile_interactive_not_login() {
    let p = plan("/bin/bash", Path::new("/d"), Path::new("/h"), &[]);
    assert_eq!(p.argv, ["/bin/bash", "--rcfile", "/d/bashrc", "-i"]);
    assert!(p.integration);
    assert_eq!(get(&p, "TERM"), Some("xterm-256color"));
    assert_eq!(get(&p, "COLORTERM"), Some("truecolor"));
    assert_eq!(get(&p, "PIKKO_TERMINAL"), Some("1"));
}

#[test]
fn zsh_plan_redirects_zdotdir_and_remembers_the_old_one() {
    let p = plan("/usr/bin/zsh", Path::new("/d"), Path::new("/h"), &[]);
    assert_eq!(p.argv, ["/usr/bin/zsh", "-i"]);
    assert_eq!(get(&p, "ZDOTDIR"), Some("/d/zdotdir"));
    assert_eq!(get(&p, "PIKKO_USER_ZDOTDIR"), Some("/h"));
    assert!(p.integration);
    let env = vec![("ZDOTDIR".to_string(), "/custom".to_string())];
    let p = plan("zsh", Path::new("/d"), Path::new("/h"), &env);
    assert_eq!(get(&p, "PIKKO_USER_ZDOTDIR"), Some("/custom"));
}

#[test]
fn other_shell_gets_bare_argv_and_no_integration() {
    let p = plan("/usr/bin/fish", Path::new("/d"), Path::new("/h"), &[]);
    assert_eq!(p.argv, ["/usr/bin/fish"]);
    assert!(!p.integration);
    assert_eq!(get(&p, "PIKKO_TERMINAL"), Some("1"));
    assert_eq!(get(&p, "ZDOTDIR"), None);
}

#[test]
fn no_plan_has_dash_c_or_login_flags() {
    for sh in [
        "/bin/bash",
        "bash",
        "/usr/bin/zsh",
        "/usr/bin/fish",
        "/bin/sh",
        "/usr/bin/nu",
        "-c",
        "/bin/bash -c x",
        "",
    ] {
        let p = plan(sh, Path::new("/d"), Path::new("/h"), &[]);
        for a in p.argv.iter().skip(1) {
            assert!(a != "-c" && a != "-l" && a != "--login", "{sh}: {a}");
        }
    }
}
