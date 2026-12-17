use pikko_apps_core::term::profiles::{Config, ConfigError, Scheme, available_shells};

#[test]
fn etc_shells_filters_comments_and_missing() {
    let etc = "# valid login shells\n/bin/sh\n/bin/bash\n\n  /usr/bin/zsh  \n/usr/bin/fish\n/bin/bash\nnologin\n";
    let got = available_shells(etc, &|p| p != "/usr/bin/fish");
    assert_eq!(got, ["/bin/sh", "/bin/bash", "/usr/bin/zsh"]);
}

fn profile(i: usize) -> String {
    format!(
        r#"{{"id":"p{i}","name":"P","shell":"/bin/bash","font":"Monospace","size":12,"scheme":"follow_system","start_dir":null,"copy_on_select":false}}"#
    )
}

#[test]
fn config_parses_and_rejects_unknown_fields() {
    let ok = format!(r#"{{"profiles":[{}]}}"#, profile(0));
    let c = Config::parse(&ok).unwrap();
    assert_eq!(c.profiles[0].scheme, Scheme::FollowSystem);
    assert!(matches!(
        Config::parse(r#"{"profiles":[],"extra":1}"#),
        Err(ConfigError::Invalid(_))
    ));
    let bad = ok.replace(r#""size":12"#, r#""size":12,"rogue":true"#);
    assert!(matches!(Config::parse(&bad), Err(ConfigError::Invalid(_))));
    assert_eq!(Config::parse(&c.to_json()).unwrap(), c);
}

#[test]
fn config_caps_16_profiles() {
    let many = |n: usize| {
        format!(
            r#"{{"profiles":[{}]}}"#,
            (0..n).map(profile).collect::<Vec<_>>().join(",")
        )
    };
    assert!(Config::parse(&many(16)).is_ok());
    assert_eq!(Config::parse(&many(17)), Err(ConfigError::TooManyProfiles));
    let mut c = Config::parse(&many(16)).unwrap();
    let extra = Config::parse(&many(1)).unwrap().profiles.remove(0);
    assert_eq!(c.add_profile(extra), Err(ConfigError::TooManyProfiles));
}
