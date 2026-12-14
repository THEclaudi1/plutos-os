//! Starting a program as a transient systemd service of its own, on the
//! session's user manager: the shell's apps (`services::apps`) and the
//! safe desktop's terminal (`terminal.rs`). systemd forks it inside the
//! unit's own cgroup, so the program and every process it forks are never
//! in the caller's unit, even a child forked straight away (a scope made
//! after the start came too late for that). Each binary includes this file
//! (`#[path]`), as it does `terminal.rs`.

use zbus::Variant;

/// The program's absolute path: as written when it has a `/`, else the
/// first match in `PATH` from `env`.
pub fn program_path(program: &str, env: &[(String, String)]) -> Option<String> {
    if program.contains('/') {
        return std::path::Path::new(program)
            .is_absolute()
            .then(|| program.to_owned());
    }
    let path = env
        .iter()
        .find(|(k, _)| k == "PATH")
        .map(|(_, v)| v.as_str())?;
    path.split(':')
        .filter(|d| d.starts_with('/'))
        .map(|d| std::path::Path::new(d).join(program))
        .find(|p| p.is_file())
        .and_then(|p| p.to_str().map(str::to_owned))
}

/// The service's properties: `program` with `argv` (its first word
/// included) as `ExecStart`, exactly `env` as `Environment`, `cwd` as the
/// working directory when given. The unit is collected when it stops or
/// fails, and `ExitType=cgroup` keeps it (and its processes) while any
/// process in its cgroup runs: a launcher that forks the app and exits at
/// once (a wrapper script, a single-instance helper) doesn't take the app
/// down with it.
pub fn service_props(
    desktop_id: &str,
    program: &str,
    argv: &[String],
    env: &[(String, String)],
    cwd: Option<&str>,
) -> Vec<(&'static str, Variant<'static>)> {
    let exec: Vec<(String, Vec<String>, bool)> = vec![(program.to_owned(), argv.to_vec(), false)];
    let environment: Vec<String> = env.iter().map(|(k, v)| format!("{k}={v}")).collect();
    let mut props: Vec<(&'static str, Variant<'static>)> = vec![
        (
            "Description",
            Variant::from(format!("Plutos app: {desktop_id}")),
        ),
        ("ExecStart", Variant::from(exec)),
        ("Environment", Variant::from(environment)),
        ("CollectMode", Variant::from("inactive-or-failed")),
        ("ExitType", Variant::from("cgroup")),
    ];
    if let Some(dir) = cwd {
        props.push(("WorkingDirectory", Variant::from(dir.to_owned())));
    }
    props
}

/// `StartTransientUnit(unit, "fail", …)` with [`service_props`].
pub async fn start_service(
    unit: &str,
    desktop_id: &str,
    program: &str,
    argv: &[String],
    env: &[(String, String)],
    cwd: Option<&str>,
) -> zbus::Result<()> {
    let conn = zbus::Connection::session().await?;
    let props = service_props(desktop_id, program, argv, env, cwd);
    let aux: Vec<(&str, Vec<(&str, Variant)>)> = Vec::new();
    conn.call_method(
        Some("org.freedesktop.systemd1"),
        "/org/freedesktop/systemd1",
        Some("org.freedesktop.systemd1.Manager"),
        "StartTransientUnit",
        &(unit, "fail", props, aux),
    )
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_app_service_lives_as_long_as_its_processes() {
        let env = vec![("HOME".to_owned(), "/home/u".to_owned())];
        let argv = vec!["gedit".to_owned(), "--new".to_owned()];
        let props = service_props(
            "org.gnome.TextEditor.desktop",
            "/usr/bin/gedit",
            &argv,
            &env,
            Some("/tmp"),
        );
        let names: Vec<&str> = props.iter().map(|(k, _)| *k).collect();
        assert_eq!(
            names,
            [
                "Description",
                "ExecStart",
                "Environment",
                "CollectMode",
                "ExitType",
                "WorkingDirectory"
            ]
        );
        let get = |k: &str| props.iter().find(|(n, _)| *n == k).map(|(_, v)| v);
        // A launcher that exits at once (it forked the app) doesn't stop the
        // unit: the service lasts while any process in its cgroup does.
        assert_eq!(get("ExitType"), Some(&Variant::from("cgroup")));
        assert_eq!(
            get("CollectMode"),
            Some(&Variant::from("inactive-or-failed"))
        );
        assert_eq!(
            get("ExecStart"),
            Some(&Variant::from(vec![(
                "/usr/bin/gedit".to_owned(),
                argv.clone(),
                false
            )]))
        );
        assert_eq!(
            get("Environment"),
            Some(&Variant::from(vec!["HOME=/home/u".to_owned()]))
        );
        let none = service_props("x.desktop", "/usr/bin/x", &argv, &env, None);
        assert!(none.iter().all(|(k, _)| *k != "WorkingDirectory"));
    }
}
