use pikko_syscore::xkb::*;

#[test]
fn xkb_lists_tamil_variant() {
    let xml = include_str!("fixtures/evdev.xml");
    let l = layouts(xml);
    assert_eq!(l.len(), 3);
    let india = l.iter().find(|l| l.name == "in").unwrap();
    assert_eq!(india.description, "Indian");
    assert!(
        india
            .variants
            .iter()
            .any(|v| v.name == "tam" && v.description == "Tamil (Unicode)")
    );
    assert!(
        l.iter()
            .find(|l| l.name == "fr")
            .unwrap()
            .variants
            .is_empty()
    );
    assert!(layouts("not xml").is_empty());
}

#[test]
fn sources_round_trip_with_sp1_parser_example() {
    let s = [
        Source::Xkb("us".into()),
        Source::Xkb("in+tam".into()),
        Source::Ibus("m17n:ta:phonetic".into()),
    ];
    assert_eq!(
        sources_to_gvariant(&s),
        "[('xkb', 'us'), ('xkb', 'in+tam'), ('ibus', 'm17n:ta:phonetic')]"
    );
    assert_eq!(
        sources_to_gvariant(&s[..2]),
        "[('xkb', 'us'), ('xkb', 'in+tam')]"
    );
    assert_eq!(sources_to_gvariant(&[]), "@a(ss) []");
}
