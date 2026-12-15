//! Field numbers of `docs/design/pap/pap-v1.proto` never change.
//!
//! `frozen-fields.txt` lists every `Message.field = number`,
//! `Enum.VALUE = number` and `Message reserved number` the schema has ever
//! frozen. Adding new pairs to the schema is allowed (add them to the list
//! when they ship); renumbering, renaming or removing a frozen pair fails, and
//! so does a field that uses a reserved number.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

#[derive(Default, Debug)]
struct Schema {
    /// (scope, name) -> number, for message fields and enum values.
    numbers: BTreeMap<(String, String), i64>,
    /// (scope, number) for every `reserved` number.
    reserved: BTreeSet<(String, i64)>,
    /// Problems found while parsing (duplicate numbers in one scope).
    errors: Vec<String>,
}

fn strip_comment(line: &str) -> &str {
    match line.find("//") {
        Some(i) => &line[..i],
        None => line,
    }
    .trim()
}

/// A small parser for the subset of proto3 the schema uses: top-level or
/// nested `message` and `enum` blocks, `oneof` blocks (whose fields belong to
/// the enclosing message), field and enum value lines, and `reserved` lines
/// with single numbers.
fn parse(proto: &str) -> Schema {
    let mut s = Schema::default();
    // (kind, name): kind is "message", "enum" or "oneof".
    let mut stack: Vec<(&str, String)> = Vec::new();
    let mut seen: BTreeMap<(String, i64), String> = BTreeMap::new();
    for raw in proto.lines() {
        let line = strip_comment(raw);
        if line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_suffix('{') {
            let mut words = rest.split_whitespace();
            let kind = words.next().unwrap_or_default();
            let name = words.next().unwrap_or_default().to_string();
            let kind = match kind {
                "message" => "message",
                "enum" => "enum",
                "oneof" => "oneof",
                other => panic!("unexpected block `{other}` in: {raw}"),
            };
            stack.push((kind, name));
            continue;
        }
        if line == "}" {
            stack.pop().expect("unbalanced braces");
            continue;
        }
        let Some(scope) = stack
            .iter()
            .rev()
            .find(|(k, _)| *k != "oneof")
            .map(|(_, n)| n.clone())
        else {
            continue; // syntax, package
        };
        let line = line.strip_suffix(';').expect("statement without ;");
        if let Some(nums) = line.strip_prefix("reserved ") {
            for n in nums.split(',') {
                let n: i64 = n.trim().parse().expect("reserved takes numbers only");
                s.reserved.insert((scope.clone(), n));
            }
            continue;
        }
        let (lhs, num) = line.split_once('=').expect("field without =");
        let num: i64 = num.trim().parse().expect("field number");
        let name = lhs
            .split_whitespace()
            .last()
            .expect("field name")
            .to_string();
        if let Some(other) = seen.insert((scope.clone(), num), name.clone()) {
            s.errors
                .push(format!("{scope}: {other} and {name} both use {num}"));
        }
        s.numbers.insert((scope, name), num);
    }
    assert!(stack.is_empty(), "unbalanced braces");
    s
}

/// Checks `proto` against the frozen list; returns every problem.
fn check(proto: &str, frozen: &str) -> Vec<String> {
    let s = parse(proto);
    let mut errors = s.errors.clone();
    let mut reserved = s.reserved.clone();
    for raw in frozen.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((scope, n)) = line.split_once(" reserved ") {
            let key = (scope.to_string(), n.trim().parse::<i64>().unwrap());
            if !s.reserved.contains(&key) {
                errors.push(format!("{line}: no longer reserved"));
            }
            reserved.insert(key);
            continue;
        }
        let (path, num) = line.split_once(" = ").expect("frozen line");
        let num: i64 = num.trim().parse().expect("frozen number");
        let (scope, name) = path.split_once('.').expect("Scope.name");
        match s.numbers.get(&(scope.to_string(), name.to_string())) {
            Some(n) if *n == num => {}
            Some(n) => errors.push(format!("{line}: changed to {n}")),
            None => errors.push(format!("{line}: removed or renamed")),
        }
    }
    for ((scope, name), n) in &s.numbers {
        if reserved.contains(&(scope.clone(), *n)) {
            errors.push(format!("{scope}.{name} uses reserved number {n}"));
        }
    }
    errors
}

fn repo_file(rel: &str) -> String {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join(rel);
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

#[test]
fn field_numbers_never_change() {
    let proto = repo_file("../../docs/design/pap/pap-v1.proto");
    let frozen = repo_file("tests/frozen-fields.txt");
    let errors = check(&proto, &frozen);
    assert!(
        errors.is_empty(),
        "frozen field numbers broken:\n{}",
        errors.join("\n")
    );
}

#[test]
fn every_schema_number_is_frozen() {
    // Not a compatibility rule, a reminder: a field that ships is listed.
    let proto = repo_file("../../docs/design/pap/pap-v1.proto");
    let frozen = repo_file("tests/frozen-fields.txt");
    let listed: BTreeSet<&str> = frozen.lines().map(str::trim).collect();
    let s = parse(&proto);
    let missing: Vec<String> = s
        .numbers
        .iter()
        .map(|((scope, name), n)| format!("{scope}.{name} = {n}"))
        .chain(
            s.reserved
                .iter()
                .map(|(scope, n)| format!("{scope} reserved {n}")),
        )
        .filter(|l| !listed.contains(l.as_str()))
        .collect();
    assert!(
        missing.is_empty(),
        "add to frozen-fields.txt:\n{}",
        missing.join("\n")
    );
}

#[test]
fn the_check_catches_changes() {
    let frozen = "M.a = 1\nM.b = 2\nM reserved 6\nE.E_X = 0\n";
    let ok = "message M {\n  uint64 a = 1;\n  optional string b = 2; // note\n  reserved 6;\n  uint32 c = 7;\n}\nenum E {\n  E_X = 0;\n  E_Y = 1;\n}\n";
    assert!(check(ok, frozen).is_empty(), "{:?}", check(ok, frozen));

    let renumbered = ok.replace("b = 2", "b = 3");
    assert!(check(&renumbered, frozen)[0].contains("changed to 3"));

    let renamed = ok.replace("uint64 a = 1", "uint64 aa = 1");
    assert!(check(&renamed, frozen)[0].contains("removed or renamed"));

    let reuses = ok.replace("uint32 c = 7", "uint32 c = 6");
    assert!(
        check(&reuses, frozen)
            .iter()
            .any(|e| e.contains("reserved number 6"))
    );

    let unreserved = ok
        .replace("  reserved 6;\n", "")
        .replace("uint32 c = 7", "uint32 c = 6");
    let errs = check(&unreserved, frozen);
    assert!(
        errs.iter().any(|e| e.contains("no longer reserved")),
        "{errs:?}"
    );
    assert!(
        errs.iter().any(|e| e.contains("reserved number 6")),
        "{errs:?}"
    );

    let dup = ok.replace("uint32 c = 7", "uint32 c = 1");
    assert!(check(&dup, frozen).iter().any(|e| e.contains("both use 1")));

    let oneof = "message M {\n  uint64 a = 1;\n  string b = 2;\n  reserved 6;\n  oneof v {\n    string t = 3;\n  }\n}\nenum E {\n  E_X = 0;\n}\n";
    assert_eq!(
        parse(oneof).numbers.get(&("M".into(), "t".into())),
        Some(&3)
    );
}
