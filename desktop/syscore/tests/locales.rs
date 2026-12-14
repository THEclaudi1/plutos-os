use pikko_syscore::locales::*;

#[test]
fn locale_a_keeps_utf8_only_and_names_endonyms() {
    let l = parse_locale_a(include_str!("fixtures/locale-a.txt"));
    let got: Vec<(&str, &str, &str)> = l
        .iter()
        .map(|x| (x.code.as_str(), x.language.as_str(), x.endonym.as_str()))
        .collect();
    assert_eq!(
        got,
        vec![
            ("en_IN.UTF-8", "en", "English"),
            ("ta_IN.UTF-8", "ta", "தமிழ்"),
            ("hi_IN.UTF-8", "hi", "हिन्दी"),
        ]
    );
}

#[test]
fn unknown_language_shows_its_code() {
    let l = parse_locale_a("zz_ZZ.utf8\n");
    assert_eq!(l[0].endonym, "zz");
}
