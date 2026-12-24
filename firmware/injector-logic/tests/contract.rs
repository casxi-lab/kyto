//! The pages with the requirements and the contract of the firmware
//! (`docs/firmware/requirements.md`, `docs/firmware/contract.md`) against the
//! tests: every requirement has a test in the contract, and every test that the
//! contract names is there, also for what the libraries get wrong.

use std::collections::BTreeMap;

const REQUIREMENTS: &str = include_str!("../../../docs/firmware/requirements.md");
const CONTRACT: &str = include_str!("../../../docs/firmware/contract.md");

/// The files whose tests the contract may name.
const TESTS: [(&str, &str); 12] = [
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

/// The ids of the requirements, in the order of the page.
fn requirements(page: &str) -> Vec<&str> {
    page.lines()
        .filter_map(|line| line.strip_prefix("### "))
        .collect()
}

/// Whether the source `text` has the test, whose name stands in backquotes.
fn has(text: &str, test: &str) -> bool {
    text.contains(&format!("#[test]\nfn {}() {{\n", test.trim_matches('`')))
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
        *expected += 1;
    }
    let mut kinds: BTreeMap<&str, Vec<&str>> = ids.iter().map(|id| (*id, Vec::new())).collect();
    let rows = contract
        .split_once("| Requirement | Test | File | Kind |\n| --- | --- | --- | --- |\n")
        .map_or("", |(_, rest)| rest);
    for row in rows.lines().take_while(|line| line.starts_with('|')) {
        let cells: Vec<&str> = row.trim_matches('|').split('|').map(str::trim).collect();
        let [of, test, file, kind] = cells[..] else {
            problems.push(format!("{row}: has not four cells"));
            continue;
        };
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
            .any(|(path, text)| file.trim_matches('`') == *path && has(text, test));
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
            let there = TESTS
                .iter()
                .any(|(path, text)| path.starts_with("firmware/injector-chip/") && has(text, test));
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
}
