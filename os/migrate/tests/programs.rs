use pikko_migrate::*;

fn prog(name: &str) -> Program {
    Program {
        name: name.into(),
        publisher: None,
    }
}

#[test]
fn unmapped_program_is_listed_not_dropped() {
    let input = vec![
        prog("Acme Payroll 2019"),
        prog("VLC media player"),
        prog("Another Odd Tool"),
    ];
    let out = map_programs(&input);
    for p in &input {
        assert!(out.iter().any(|(q, _)| q == p), "{} dropped", p.name);
    }
    let (_, m) = out
        .iter()
        .find(|(p, _)| p.name == "Acme Payroll 2019")
        .unwrap();
    match m {
        Mapping::KeepWindows { reason } => assert!(reason.contains("keep Windows beside it")),
        other => panic!("expected KeepWindows, got {other:?}"),
    }
}

#[test]
fn office_maps_to_onlyoffice_and_office_for_the_web() {
    let out = map_programs(&[prog("Microsoft Office Professional Plus 2019")]);
    assert!(out.iter().any(
        |(_, m)| matches!(m, Mapping::Flatpak { id, .. } if id == "org.onlyoffice.desktopeditors")
    ));
    assert!(
        out.iter().any(
            |(_, m)| matches!(m, Mapping::Web { url_name } if url_name == "Office for the web")
        )
    );
}

#[test]
fn matching_ignores_case_and_version_text() {
    let out = map_programs(&[prog("vlc MEDIA PLAYER 3.0.20")]);
    assert!(
        out.iter()
            .any(|(_, m)| matches!(m, Mapping::Flatpak { id, .. } if id == "org.videolan.VLC"))
    );
}

#[test]
fn mapping_table_has_no_empty_ids() {
    let problems = table_problems();
    assert!(problems.is_empty(), "{problems:?}");
}
