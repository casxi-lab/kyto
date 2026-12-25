//! The pages with the requirements and the contract of the firmware
//! (`docs/firmware/requirements.md`, `docs/firmware/contract.md`) against the
//! tests: every requirement has a test in the contract, and every test that the
//! contract names is there and runs, also for what the libraries get wrong.

use std::collections::{BTreeMap, BTreeSet};

const REQUIREMENTS: &str = include_str!("../../../docs/firmware/requirements.md");
const CONTRACT: &str = include_str!("../../../docs/firmware/contract.md");

/// The files whose tests the contract may name.
const TESTS: [(&str, &str); 14] = [
    (
        "firmware/injector-chip/tests/connected.rs",
        include_str!("../../injector-chip/tests/connected.rs"),
    ),
    (
        "firmware/injector-chip/tests/control.rs",
        include_str!("../../injector-chip/tests/control.rs"),
    ),
    (
        "firmware/injector-chip/tests/device.rs",
        include_str!("../../injector-chip/tests/device.rs"),
    ),
    (
        "firmware/injector-chip/tests/pullup.rs",
        include_str!("../../injector-chip/tests/pullup.rs"),
    ),
    (
        "firmware/injector-chip/tests/registers.rs",
        include_str!("../../injector-chip/tests/registers.rs"),
    ),
    (
        "firmware/injector-chip/tests/start.rs",
        include_str!("../../injector-chip/tests/start.rs"),
    ),
    (
        "firmware/injector-chip/tests/usb.rs",
        include_str!("../../injector-chip/tests/usb.rs"),
    ),
    (
        "firmware/injector-chip/tests/watchdog.rs",
        include_str!("../../injector-chip/tests/watchdog.rs"),
    ),
    (
        "firmware/injector-logic/tests/fuzz.rs",
        include_str!("fuzz.rs"),
    ),
    (
        "firmware/injector-logic/tests/rules.rs",
        include_str!("rules.rs"),
    ),
    (
        "firmware/injector-logic/tests/watch.rs",
        include_str!("watch.rs"),
    ),
    (
        "firmware/link/tests/fuzz.rs",
        include_str!("../../link/tests/fuzz.rs"),
    ),
    (
        "firmware/link/tests/link.rs",
        include_str!("../../link/tests/link.rs"),
    ),
    (
        "tools/kyto-bench/tests/link.rs",
        include_str!("../../../tools/kyto-bench/tests/link.rs"),
    ),
];

/// The requirements that nothing from outside can tempt the code to break, so
/// that they have no negative test.
const ONLY_POSITIVE: [&str; 2] = ["LINK-R03", "LINK-R04"];

/// The head of the table of the tests.
const HEAD: &str = "| Requirement | Test | File | Kind |\n| --- | --- | --- | --- |\n";

/// The ids of the requirements, in the order of the page.
fn requirements(page: &str) -> Vec<&str> {
    page.lines()
        .filter_map(|line| line.strip_prefix("### "))
        .collect()
}

/// Whether the source `text` has the test, and nothing leaves it out: neither a
/// comment around it nor an attribute above `#[test]`, such as `#[ignore]`.
fn runs(text: &str, test: &str) -> bool {
    let Some((before, _)) = text.split_once(&format!("\n#[test]\nfn {test}() {{\n")) else {
        return false;
    };
    // A comment can stand between the attribute and the test.
    let mut above = before.lines().rev().map(str::trim);
    let above = above
        .find(|line| !line.is_empty() && !line.starts_with("//"))
        .unwrap_or("");
    let is_attribute = above.starts_with('#') || above.ends_with(']');
    !is_attribute && !text.contains("/*") && !text.contains("#![cfg")
}

/// What stands between the backquotes of a cell that holds nothing else.
fn name(cell: &str) -> Option<&str> {
    let name = cell.strip_prefix('`')?.strip_suffix('`')?;
    (!name.is_empty() && !name.contains('`')).then_some(name)
}

/// What is wrong with the table of the tests in `contract`.
fn problems(requirements_page: &str, contract: &str) -> Vec<String> {
    let mut problems = Vec::new();
    let ids = requirements(requirements_page);
    let mut next: BTreeMap<&str, usize> = BTreeMap::new();
    for id in &ids {
        let (group, number) = id.split_once("-R").unwrap_or((id, ""));
        let expected = next.entry(group).or_insert(1);
        if number != format!("{expected:02}") {
            problems.push(format!("{id}: is not {group}-R{expected:02}"));
        }
        if group.is_empty() || !group.bytes().all(|byte| byte.is_ascii_uppercase()) {
            problems.push(format!("{id}: has no group"));
        }
        *expected += 1;
    }
    let mut kinds: BTreeMap<&str, Vec<&str>> = ids.iter().map(|id| (*id, Vec::new())).collect();
    let section = contract.split_once(HEAD).map_or("", |(_, rest)| rest);
    let section = section.split("\n## ").next().unwrap_or("");
    let end = section
        .lines()
        .position(|line| !line.starts_with('|'))
        .unwrap_or(usize::MAX);
    let mut named = BTreeSet::new();
    for (at, row) in section.lines().enumerate() {
        if at >= end {
            if row.trim_start().starts_with('|') {
                problems.push(format!("{row}: stands outside the table"));
            }
            continue;
        }
        let cells: Vec<&str> = row
            .strip_prefix("| ")
            .and_then(|row| row.strip_suffix(" |"))
            .map_or(Vec::new(), |row| row.split(" | ").collect());
        let [of, test, file, kind] = cells[..] else {
            problems.push(format!("{row}: has not four cells"));
            continue;
        };
        let (Some(test), Some(file)) = (name(test), name(file)) else {
            problems.push(format!("{row}: has a name without its backquotes"));
            continue;
        };
        if !named.insert((test, file)) {
            problems.push(format!("{test}: has two rows"));
        }
        if !matches!(kind, "negative" | "positive") {
            problems.push(format!("{test}: `{kind}` is no kind"));
        }
        for link in of.split(", ") {
            let id = link.trim_start_matches('[').split(']').next().unwrap_or("");
            let anchor = id.to_lowercase();
            if link != format!("[{id}](requirements.md#{anchor})") {
                problems.push(format!("{test}: `{link}` is no link to a requirement"));
            }
            match kinds.get_mut(id) {
                Some(kinds) => kinds.push(kind),
                None => problems.push(format!("{test}: there is no requirement {id}")),
            }
        }
        let there = TESTS
            .iter()
            .any(|(path, text)| file == *path && runs(text, test));
        if !there {
            problems.push(format!("{test}: is no test in {file}"));
        }
    }
    for (id, kinds) in kinds {
        if kinds.is_empty() {
            problems.push(format!("{id}: has no test"));
        } else if kinds.contains(&"negative") == ONLY_POSITIVE.contains(&id) {
            problems.push(format!("{id}: has the tests {kinds:?}"));
        }
    }
    problems
}

#[test]
fn every_requirement_has_its_tests() {
    assert!(requirements(REQUIREMENTS).len() >= 16);
    assert_eq!(problems(REQUIREMENTS, CONTRACT), Vec::<String>::new());
}

#[test]
fn everything_that_the_libraries_get_wrong_has_its_tests() {
    let (_, table) = CONTRACT.split_once("| What is wrong | Where |").unwrap();
    let rows: Vec<&str> = table
        .lines()
        .skip(2)
        .take_while(|line| line.starts_with('|'))
        .collect();
    assert!(rows.len() >= 6);
    for row in rows {
        let tests = row.trim_end_matches(" |").rsplit(" | ").next().unwrap();
        for test in tests.split(", ") {
            let test = name(test).unwrap_or("");
            let there = TESTS.iter().any(|(path, text)| {
                path.starts_with("firmware/injector-chip/") && runs(text, test)
            });
            assert!(there, "{test}");
        }
    }
}

#[test]
fn a_page_that_does_not_fit_is_found() {
    for (from, to, expected) in [
        (
            "a_second_attach_is_refused",
            "a_third_attach_is_refused",
            "is no test in",
        ),
        ("tests/link.rs", "tests/fuzz.rs", "is no test in"),
        (
            "[INJ-R03](requirements.md#inj-r03)",
            "[INJ-R04](requirements.md#inj-r04)",
            "INJ-R03: has no test",
        ),
        (
            "[INJ-R03](requirements.md#inj-r03)",
            "[INJ-R03](requirements.md#inj-r04)",
            "is no link",
        ),
        (
            "[INJ-R03](requirements.md#inj-r03)",
            "[INJ-R99](requirements.md#inj-r99)",
            "no requirement INJ-R99",
        ),
        (
            "rules.rs` | negative |",
            "rules.rs` | negativ |",
            "is no kind",
        ),
        ("| Requirement | Test |", "| Test |", "has no test"),
        // What follows an empty line is no part of the table.
        ("| [INJ-R03]", "\n| [INJ-R03]", "stands outside the table"),
        ("| [INJ-R03]", " | [INJ-R03]", "stands outside the table"),
        ("| [INJ-R03]", "|| [INJ-R03]", "has not four cells"),
        ("| [INJ-R03]", "| | [INJ-R03]", "is no link"),
        (
            "`a_second_attach_is_refused_and_changes_nothing`",
            "a_second_attach_is_refused_and_changes_nothing",
            "without its backquotes",
        ),
        (
            "`a_second_attach_is_refused_and_changes_nothing`",
            "`a_command_from_before_a_reset_is_refused`",
            "a_command_from_before_a_reset_is_refused: has two rows",
        ),
    ] {
        assert!(CONTRACT.contains(from), "{from}");
        let found = problems(REQUIREMENTS, &CONTRACT.replacen(from, to, 1)).join("\n");
        assert!(found.contains(expected), "{expected}: {found}");
    }
    let only_positive = CONTRACT.replace("| negative |", "| positive |");
    let found = problems(REQUIREMENTS, &only_positive);
    assert_eq!(
        found.len(),
        requirements(REQUIREMENTS).len() - ONLY_POSITIVE.len()
    );
    let gap = REQUIREMENTS.replacen("### INJ-R12", "### INJ-R13", 1);
    let found = problems(&gap, CONTRACT).join("\n");
    assert!(found.contains("INJ-R13: is not INJ-R12"), "{found}");
    for id in ["-R01", "inj-R01"] {
        let page = format!("{REQUIREMENTS}\n### {id}\n");
        let found = problems(&page, CONTRACT).join("\n");
        assert!(found.contains(&format!("{id}: has no group")), "{found}");
    }
}

#[test]
fn a_test_that_does_not_run_is_none() {
    let test = "\n#[test]\nfn a() {\n}\n";
    assert!(runs(&format!("use b;\n{test}"), "a"));
    assert!(runs(&format!("// b\n{test}"), "a"));
    for text in [
        format!("#[ignore]{test}"),
        format!("#[ignore]\n{test}"),
        format!("#[ignore]\n// Too slow.{test}"),
        format!("#[cfg(any())]\n\n/// Twice.{test}"),
        format!("#[cfg(any())]{test}"),
        format!("#[cfg(\n    any()\n)]{test}"),
        format!("/*{test}*/\n"),
        format!("#![cfg(any())]\n\nuse b;\n{test}"),
        test.replace("#[test]\n", "#[test]\n#[ignore]\n"),
        test.replace("#[test]\n", ""),
        test.replace("fn a", "fn b"),
        test.replace('\n', "\n// "),
    ] {
        assert!(!runs(&text, "a"), "{text}");
    }
}
