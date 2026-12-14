use pikko_syscore::fcitx::*;

#[test]
fn fcitx_profile_round_trip() {
    let ims = vec!["m17n_ta_phonetic".to_string(), "m17n_hi_itrans".to_string()];
    let p = profile(&ims, "us");
    assert!(p.contains("[Groups/0]\nName=Default\n"));
    let kb = p.find("Name=keyboard-us").unwrap();
    let first = p.find("Name=m17n_ta_phonetic").unwrap();
    let second = p.find("Name=m17n_hi_itrans").unwrap();
    assert!(kb < first && first < second);
    assert_eq!(parse_profile(&p), ims);
    assert_eq!(parse_profile(&profile(&[], "us")), Vec::<String>::new());
}
