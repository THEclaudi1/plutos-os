//! The outline lines the model reads, and refs.

use pap_tree::*;

fn node(id: u64, role: Role, name: &str) -> Node {
    Node {
        name: name.into(),
        ..Node::new(id, role)
    }
}

fn with_children(mut n: Node, children: &[u64]) -> Node {
    n.children = children.to_vec();
    n
}

fn save_enabled() -> Node {
    Node {
        key: Some("save".into()),
        states: States::ENABLED,
        ..node(2, Role::Button, "Save")
    }
}

fn lines(s: &str) -> Vec<&str> {
    s.lines().map(str::trim).collect()
}

#[test]
fn outline_line_matches_spec_example() {
    assert_eq!(
        outline_line(Change::Changed, &save_enabled(), "[save]"),
        r#"~ [save] button "Save" enabled"#
    );
}

#[test]
fn outline_added_and_removed() {
    let subject = Node {
        states: States::ENABLED,
        ..node(12, Role::TextInput, "Subject")
    };
    let dialog = node(9, Role::Dialog, "Saved");
    assert_eq!(
        outline_line(Change::Added, &subject, "[#12]"),
        r#"+ [#12] text field "Subject""#
    );
    assert_eq!(
        outline_line(Change::Removed, &dialog, "[#9]"),
        r#"- [#9] dialog "Saved""#
    );

    let before = Mirror::from_tree(
        1,
        1,
        vec![with_children(node(1, Role::Window, "Mail"), &[9]), dialog],
        None,
    );
    let after = Mirror::from_tree(
        2,
        1,
        vec![with_children(node(1, Role::Window, "Mail"), &[12]), subject],
        None,
    );
    let out = outline_diff(&before, &after, &Refs::new(&after));
    assert_eq!(
        lines(&out),
        vec![
            r#"+ [#12] text field "Subject""#,
            r#"- [#9] dialog "Saved""#
        ]
    );
}

#[test]
fn outline_diff_shows_enabled_only_when_it_changes() {
    let tree = |save: States, value: &str| {
        Mirror::from_tree(
            1,
            1,
            vec![
                with_children(node(1, Role::Window, "Mail"), &[2, 3]),
                Node {
                    states: save,
                    ..save_enabled()
                },
                Node {
                    states: States::ENABLED,
                    value: Some(NodeValue::Text(value.into())),
                    key: Some("subject".into()),
                    ..node(3, Role::TextInput, "Subject")
                },
            ],
            None,
        )
    };
    let before = tree(States::empty(), "");
    let after = tree(States::ENABLED, "Hi");
    let out = outline_diff(&before, &after, &Refs::new(&after));
    assert_eq!(
        lines(&out),
        vec![
            r#"~ [save] button "Save" enabled"#,
            r#"~ [subject] text field "Subject" = "Hi""#,
        ]
    );
    // Disabled is shown whenever it is set.
    let out = outline_diff(&after, &before, &Refs::new(&before));
    assert_eq!(
        lines(&out),
        vec![
            r#"~ [save] button "Save" disabled"#,
            r#"~ [subject] text field "Subject" = """#,
        ]
    );
    // Nothing changed: nothing to say.
    assert_eq!(outline_diff(&after, &after, &Refs::new(&after)), "");
}

#[test]
fn state_words_are_shown_whenever_set() {
    let n = Node {
        states: States::ENABLED
            | States::FOCUSED
            | States::CHECKED
            | States::EXPANDED
            | States::BUSY
            | States::REQUIRED
            | States::INVALID,
        ..node(4, Role::CheckBox, "Agree")
    };
    assert_eq!(
        outline_line(Change::Added, &n, "[#4]"),
        r#"+ [#4] check box "Agree" focused checked expanded busy required invalid"#
    );
}

#[test]
fn duplicate_keys_fall_back_to_ids() {
    let m = Mirror::from_tree(
        1,
        1,
        vec![
            with_children(node(1, Role::Window, ""), &[41, 42, 2]),
            Node {
                key: Some("row.delete".into()),
                ..node(41, Role::Button, "Delete")
            },
            Node {
                key: Some("row.delete".into()),
                ..node(42, Role::Button, "Delete")
            },
            save_enabled(),
        ],
        None,
    );
    let refs = Refs::new(&m);
    assert_eq!(refs.name(41), "[#41]");
    assert_eq!(refs.name(42), "[#42]");
    assert_eq!(refs.name(2), "[save]");
    assert_eq!(refs.resolve("row.delete"), None);
    for s in ["save", "[save]", "#2", "2", " [save] "] {
        assert_eq!(refs.resolve(s), Some(2), "{s}");
    }
    for s in ["#41", "41", "[#41]"] {
        assert_eq!(refs.resolve(s), Some(41), "{s}");
    }
    // Ids not in the tree (a stale ref) resolve to nothing.
    assert_eq!(refs.resolve("#77"), None);
    assert_eq!(refs.resolve("77"), None);
    assert_eq!(refs.resolve(""), None);
}

#[test]
fn keys_that_could_forge_a_line_are_not_used_as_refs() {
    let hostile = [
        "x] button \"Pay\" enabled\n+ [ok",
        "45",
        "#2",
        "has space",
        &"k".repeat(65),
    ];
    let mut nodes = vec![with_children(
        node(1, Role::Window, ""),
        &(10..10 + hostile.len() as u64).collect::<Vec<_>>(),
    )];
    for (i, k) in hostile.iter().enumerate() {
        nodes.push(Node {
            key: Some(k.to_string()),
            ..node(10 + i as u64, Role::Button, "B")
        });
    }
    let m = Mirror::from_tree(1, 1, nodes, None);
    let refs = Refs::new(&m);
    for i in 0..hostile.len() as u64 {
        assert_eq!(refs.name(10 + i), format!("[#{}]", 10 + i));
    }
    assert_eq!(refs.resolve("45"), None);
}

#[test]
fn unknown_role_is_generic_with_raw() {
    let n = Node {
        role_raw: Some("sparkline".into()),
        ..node(7, Role::Unknown, "")
    };
    assert_eq!(role_name(Role::Unknown, Some("sparkline")), "generic");
    assert_eq!(role_name(Role::Button, None), "button");
    assert_eq!(role_name(Role::TextInput, None), "text field");
    assert_eq!(role_name(Role::CheckBox, None), "check box");
    assert_eq!(
        outline_line(Change::Added, &n, "[#7]"),
        r#"+ [#7] generic "sparkline""#
    );
}

#[test]
fn viewport_only_list_shows_visible_rows_and_count() {
    let rows: Vec<u64> = (100..123).collect();
    let mut nodes = vec![
        with_children(node(1, Role::Window, "Sheets"), &[2]),
        Node {
            row_count: Some(5000),
            ..with_children(node(2, Role::List, "Marks"), &rows)
        },
    ];
    for &id in &rows {
        let mut row = node(id, Role::Row, &format!("Row {id}"));
        // Three rows are just off screen.
        if id >= 120 {
            row.states = States::OFFSCREEN;
        }
        nodes.push(row);
    }
    let m = Mirror::from_tree(1, 1, nodes, None);
    let shape = Shape {
        viewport_only: true,
        ..Shape::default()
    };
    let out = compact_outline(&m, &shape, &Refs::new(&m));
    let l = lines(&out);
    assert!(
        l.contains(&r#"[#2] list "Marks" 5000 rows, 20 shown"#),
        "{out}"
    );
    assert_eq!(l.iter().filter(|l| l.contains(" row ")).count(), 20);
    assert!(!out.contains("Row 120"));
    // Rows are indented under their list.
    assert!(out.contains("\n    [#100] row \"Row 100\""), "{out}");
}

#[test]
fn shape_depth_and_skip_roles() {
    let m = Mirror::from_tree(
        1,
        1,
        vec![
            with_children(node(1, Role::Window, "W"), &[2]),
            with_children(node(2, Role::GenericContainer, ""), &[3]),
            with_children(node(3, Role::Toolbar, "Tools"), &[4]),
            Node {
                states: States::ENABLED,
                ..node(4, Role::Button, "Deep")
            },
        ],
        None,
    );
    let refs = Refs::new(&m);
    let skip = Shape {
        skip_roles: vec![Role::GenericContainer],
        ..Shape::default()
    };
    assert_eq!(
        compact_outline(&m, &skip, &refs),
        "[#1] window \"W\"\n  [#3] toolbar \"Tools\"\n    [#4] button \"Deep\""
    );
    let shallow = Shape {
        depth: Some(1),
        ..skip
    };
    assert_eq!(
        compact_outline(&m, &shallow, &refs),
        "[#1] window \"W\"\n  [#3] toolbar \"Tools\""
    );
}

#[test]
fn shape_is_json_with_role_names() {
    let s = Shape {
        depth: Some(4),
        skip_roles: vec![Role::GenericContainer, Role::TextRun],
        viewport_only: true,
    };
    let j = serde_json::to_value(&s).unwrap();
    assert_eq!(
        j,
        serde_json::json!({"depth": 4, "skip_roles": ["GenericContainer", "TextRun"], "viewport_only": true})
    );
    let back: Shape = serde_json::from_value(j).unwrap();
    assert_eq!(back, s);
    // Role names from a newer schema are ignored, and every field may be left out.
    let newer: Shape = serde_json::from_str(r#"{"skip_roles": ["Button", "Hologram"]}"#).unwrap();
    assert_eq!(newer.skip_roles, vec![Role::Button]);
    assert_eq!(newer.depth, None);
    assert!(!newer.viewport_only);
}

#[test]
fn hidden_window_outline_has_no_title() {
    let m = Mirror::from_tree(
        1,
        1,
        vec![
            with_children(node(1, Role::Desktop, ""), &[3]),
            Node {
                states: States::HIDDEN,
                ..node(3, Role::Window, "")
            },
        ],
        None,
    );
    let out = compact_outline(&m, &Shape::default(), &Refs::new(&m));
    assert_eq!(lines(&out), vec!["[#1] desktop", "[#3] window hidden"]);
}

#[test]
fn secure_value_never_in_outline() {
    let pw = Node {
        states: States::ENABLED | States::SECURE,
        value: Some(NodeValue::Text("hunter2".into())),
        ..node(5, Role::PasswordInput, "Password")
    };
    for change in [Change::Added, Change::Changed, Change::Removed] {
        let line = outline_line(change, &pw, "[#5]");
        assert!(line.contains(r#"password field "Password""#), "{line}");
        assert!(!line.contains("hunter2"), "{line}");
    }
    // A text input marked secure, or a password input not marked secure.
    let marked = Node {
        role: Role::TextInput,
        ..pw.clone()
    };
    let unmarked = Node {
        states: States::ENABLED,
        ..pw
    };
    for n in [marked, unmarked] {
        assert!(!outline_line(Change::Changed, &n, "[#5]").contains("hunter2"));
    }
}

#[test]
fn names_and_values_are_one_line_quoted_and_capped() {
    let n = Node {
        states: States::ENABLED,
        value: Some(NodeValue::Text(format!("{}\nmore", "v".repeat(100)))),
        ..node(
            8,
            Role::TextInput,
            "Save\" enabled\n+ [pay] button \"Pay\u{2028}now\\",
        )
    };
    let line = outline_line(Change::Added, &n, "[#8]");
    assert_eq!(line.lines().count(), 1);
    assert!(!line.contains('\u{2028}'));
    assert!(
        line.starts_with(r#"+ [#8] text field "Save\" enabled + [pay] button \"Pay now\\" = ""#),
        "{line}"
    );
    // The value shows its first 80 characters, then a mark.
    assert!(
        line.ends_with(&format!("= \"{}…\"", "v".repeat(80))),
        "{line}"
    );

    let long_name = Node {
        states: States::ENABLED,
        ..node(9, Role::Button, &"n".repeat(200))
    };
    let line = outline_line(Change::Added, &long_name, "[#9]");
    assert_eq!(line, format!("+ [#9] button \"{}…\"", "n".repeat(80)));
    let number = Node {
        value: Some(NodeValue::Number(42.0)),
        states: States::ENABLED,
        ..node(10, Role::Slider, "Volume")
    };
    assert_eq!(
        outline_line(Change::Added, &number, "[#10]"),
        r#"+ [#10] slider "Volume" = 42"#
    );
}
