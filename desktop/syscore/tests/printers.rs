use pikko_syscore::printers::*;

fn st(p: &str) -> Vec<(String, PrinterState, bool)> {
    parse_lpstat(p, "system default destination: B\n")
        .into_iter()
        .map(|x| (x.name, x.state, x.is_default))
        .collect()
}

#[test]
fn lpstat_states_and_default() {
    let v: Vec<Printer> = parse_lpstat(
        include_str!("fixtures/lpstat-p.txt"),
        include_str!("fixtures/lpstat-d.txt"),
    );
    assert_eq!(v.len(), 2);
    assert_eq!(v[0].name, "Gone_Inkjet");
    assert_eq!(v[0].state, PrinterState::Disabled);
    assert!(!v[0].is_default);
    assert_eq!(v[1].name, "Virt_Laser");
    assert_eq!(v[1].state, PrinterState::Idle);
    assert!(v[1].is_default);

    let p = "printer A now printing A-12.  enabled since Wed Dec  2 18:30:15 2026\n\
             printer B disabled since Wed Dec  2 18:30:16 2026 -\n\
             \tWaiting for printer to become available.\n";
    assert_eq!(
        st(p),
        vec![
            ("A".into(), PrinterState::Printing, false),
            ("B".into(), PrinterState::Offline, true),
        ]
    );
    // no default line, hostile name text is cleaned
    let v = parse_lpstat(
        "printer C\u{202E}x is idle.  enabled since now\n",
        "No system default destination\n",
    );
    assert_eq!(v[0].name, "Cx");
    assert!(!v[0].is_default);
}

#[test]
fn ink_levels_parse_and_unknown_dropped() {
    let ink = parse_ink(include_str!("fixtures/ipptool-attrs.txt"));
    let got: Vec<(&str, u8)> = ink.iter().map(|i| (i.name.as_str(), i.percent)).collect();
    assert_eq!(
        got,
        vec![("Black Ink", 80), ("Magenta Ink", 12), ("Yellow Ink", 15)]
    );
    // a virtual queue has no markers
    let none = "        printer-state (enum) = idle\n";
    assert!(parse_ink(none).is_empty());
    // levels above 100 are clamped
    let o = "marker-names (1setOf nameWithoutLanguage) = A\nmarker-levels (1setOf integer) = 250\n";
    assert_eq!(parse_ink(o)[0].percent, 100);
}

#[test]
fn low_ink_threshold_15() {
    let i = |p| Ink {
        name: "x".into(),
        percent: p,
    };
    assert!(is_low(&i(15)));
    assert!(is_low(&i(0)));
    assert!(!is_low(&i(16)));
}

#[test]
fn a4_args_exact() {
    assert_eq!(
        lpadmin_args_default_a4("Hall-1_x").unwrap(),
        vec!["-p", "Hall-1_x", "-o", "media=iso_a4_210x297mm"]
    );
    assert_eq!(
        lpadmin_args_everywhere("Hall", "ipps://h.local:631/ipp/print").unwrap(),
        vec![
            "-p",
            "Hall",
            "-E",
            "-v",
            "ipps://h.local:631/ipp/print",
            "-m",
            "everywhere"
        ]
    );
}

#[test]
fn everywhere_refuses_file_uri_and_bad_name() {
    for u in [
        "file:///etc/passwd",
        "usb://HP/x",
        "dnssd://x._ipp._tcp.local/",
        "socket://1.2.3.4",
        "",
        "IPP://x/",
    ] {
        assert!(lpadmin_args_everywhere("Hall", u).is_err(), "{u}");
    }
    for n in ["", "a b", "a/b", "-x", "a;b", "é", &"a".repeat(128)] {
        if n.starts_with('-') {
            // a leading dash is allowed by the character set but must not read as a flag
            assert!(lpadmin_args_default_a4(n).is_err(), "{n}");
            continue;
        }
        assert!(lpadmin_args_default_a4(n).is_err(), "{n}");
        assert!(lpadmin_args_everywhere(n, "ipp://h/").is_err(), "{n}");
    }
    assert!(lpadmin_args_default_a4(&"a".repeat(127)).is_ok());
}

#[test]
fn ippfind_output_keeps_only_ipp_uris_and_cleans_names() {
    let f = parse_ippfind(include_str!("fixtures/ippfind-out.txt"));
    assert_eq!(f.len(), 2);
    assert_eq!(f[0].name, "Hall Printer");
    assert!(f[0].uri.starts_with("ipp://"));
    assert!(f[1].uri.starts_with("ipps://"));

    let out =
        "Evil\u{202E}Name\nfile:///etc/shadow\nOk\nhttp://x/\nGood\nipp://g.local/ipp/print\n";
    let f = parse_ippfind(out);
    assert_eq!(f.len(), 1);
    assert_eq!(f[0].name, "Good");

    let long = format!("{}\nipp://l.local/\n", "n".repeat(100));
    assert_eq!(parse_ippfind(&long)[0].name.chars().count(), 60);

    let mut many = String::new();
    for i in 0..80 {
        many.push_str(&format!("P{i}\nipp://h{i}.local/\n"));
    }
    assert_eq!(parse_ippfind(&many).len(), 50);
}
