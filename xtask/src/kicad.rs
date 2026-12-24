//! What KiCad's electrical and design rule checks reported about a project,
//! and whether the project passes.
//!
//! # Rules
//!
//! 1. No violation remains, of any severity, except the ones that the project
//!    file excludes with a reason. A track that is missing and a difference
//!    between the board and its schematic are violations too.
//! 2. An exclusion of the design rule check matches a violation that is still
//!    there.
//! 3. KiCad ignores no check but those of [`IGNORED`], and no custom rule lowers
//!    its severity to `ignore` or `exclusion`.
//! 4. The report comes from the registered version of KiCad.
//!
//! KiCad's exit status is not enough for these rules: it is 0 as well when the
//! rules file has an error, which makes KiCad drop all of it, and when the
//! board could not be compared with its schematic. The callers of this module
//! therefore also look for the violation of [`CANARY`] and for the line that
//! [`compared_with_schematic`] reads.

use std::collections::BTreeSet;

use serde_json::Value;

use crate::sexpr;

/// The checks that KiCad may ignore, by their key in a report, and why. KiCad
/// ignores these unless a project turns them on; the other checks that it
/// ignores by default have to be turned on in the project file.
pub const IGNORED: [(&str, &str); 6] = [
    (
        "footprint_filter",
        "the filter of a symbol only narrows the choice of a footprint in the editor",
    ),
    (
        "footprint_filters_mismatch",
        "the filter of a symbol only narrows the choice of a footprint in the editor",
    ),
    ("four_way_junction", "a crossing with a junction is clear"),
    ("simulation_model_issue", "no circuit is simulated here"),
    (
        "track_not_centered_on_via",
        "a track may end anywhere on a via",
    ),
    (
        "tuning_profile_track_geometries",
        "the custom rules of a board state the widths of its tracks",
    ),
];

/// The key of the check that finds missing connections.
const MISSING_CONNECTION: &str = "unconnected_items";

/// The name of the rule in [`CANARY`].
const CANARY_NAME: &str = "every footprint fails this";

/// A custom rule that every footprint breaks. KiCad drops every custom rule of
/// a file with an error in a rule or in a condition, so the violation of this
/// one shows that it read the file. The expression of an assertion is not
/// covered: KiCad does not say when it is wrong.
const CANARY: &str = "
(rule \"every footprint fails this\"
  (constraint assertion \"A.Type == 'no such type'\")
  (condition \"A.Type == 'Footprint'\"))
";

/// One violation of a report.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Violation {
    /// The key of the check that found it, such as `clearance`.
    pub kind: String,
    /// What is wrong, with the name of a custom rule.
    pub description: String,
    /// The objects concerned, each with its position.
    pub items: Vec<String>,
    /// The reason of an excluded violation, which may be empty; none for one
    /// that is not excluded.
    pub excluded: Option<String>,
}

impl Violation {
    /// Whether [`CANARY`] is the rule that it breaks.
    pub fn is_canary(&self) -> bool {
        self.kind == "assertion_failure" && self.description.contains(CANARY_NAME)
    }

    fn shown(&self) -> String {
        let items = if self.items.is_empty() {
            String::new()
        } else {
            format!(" [{}]", self.items.join("; "))
        };
        format!("{}: {}{items}", self.kind, self.description)
    }
}

/// A report in KiCad's JSON form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    /// The version of KiCad that wrote it.
    pub version: String,
    /// The keys of the checks that did not run.
    pub ignored: BTreeSet<String>,
    /// The violations, sorted.
    pub violations: Vec<Violation>,
    /// The kind of every excluded violation, with the UUIDs of its objects.
    excluded: Vec<(String, Vec<String>)>,
}

impl Report {
    /// Reads the report of an electrical rule check, whose violations are
    /// grouped by sheet.
    pub fn electrical(text: &str) -> Result<Report, String> {
        let json = parse(text)?;
        let mut violations = Vec::new();
        for sheet in list(&json, "sheets")? {
            violations.extend(list(sheet, "violations")?);
        }
        Report::new(&json, violations)
    }

    /// Reads the report of a design rule check, with the missing connections
    /// and the differences from the schematic among the violations.
    pub fn design(text: &str) -> Result<Report, String> {
        let json = parse(text)?;
        let mut violations = Vec::new();
        for key in ["violations", "unconnected_items", "schematic_parity"] {
            violations.extend(list(&json, key)?);
        }
        Report::new(&json, violations)
    }

    fn new(json: &Value, violations: Vec<&Value>) -> Result<Report, String> {
        // Without the exclusions, a report hides them and their reasons.
        let severities = list(json, "included_severities")?;
        for severity in ["error", "warning", "exclusion"] {
            if !severities.iter().any(|value| value == severity) {
                return Err(format!("the report leaves out the severity `{severity}`"));
            }
        }
        let excluded = violations
            .iter()
            .filter(|violation| violation["excluded"] == true)
            .map(|violation| {
                let uuids = list(violation, "items")?
                    .iter()
                    .map(|item| string(item, "uuid"))
                    .collect::<Result<_, _>>()?;
                Ok((string(violation, "type")?, uuids))
            })
            .collect::<Result<_, String>>()?;
        let mut violations = violations
            .into_iter()
            .map(violation)
            .collect::<Result<Vec<_>, _>>()?;
        violations.sort();
        Ok(Report {
            version: string(json, "kicad_version")?,
            ignored: list(json, "ignored_checks")?
                .iter()
                .map(|check| string(check, "key"))
                .collect::<Result<_, _>>()?,
            violations,
            excluded,
        })
    }

    /// Every problem of the report under rules 1, 3 and 4.
    pub fn problems(&self, version: &str) -> Vec<String> {
        let mut problems = Vec::new();
        if self.version != version {
            problems.push(format!(
                "the report is from KiCad {}, not {version}",
                self.version
            ));
        }
        for key in &self.ignored {
            if !IGNORED.iter().any(|(ignored, _)| ignored == key) {
                problems.push(format!("the check `{key}` is ignored"));
            }
        }
        for violation in &self.violations {
            match violation.excluded.as_deref().map(str::trim) {
                None => problems.push(violation.shown()),
                Some("") => {
                    problems.push(format!("excluded without a reason: {}", violation.shown()))
                }
                Some(_) => {}
            }
        }
        problems
    }

    /// Every problem of the `exclusions` of a project file under rule 2. An
    /// exclusion names the kind of the violation, its position and the UUIDs
    /// of its objects, with a `|` between them. It may match more than one
    /// violation: KiCad reports two vias that are too close to each other once
    /// for every copper layer.
    ///
    /// Missing connections are only counted. KiCad finds their exclusions by
    /// the position, uses each of them once, and may name another object at
    /// that position than the exclusion does, such as the track that starts
    /// at a pad in place of the pad.
    pub fn stale(&self, exclusions: &[(String, String)]) -> Vec<String> {
        let (connections, others): (Vec<&str>, Vec<&str>) = exclusions
            .iter()
            .map(|(what, _)| what.as_str())
            .partition(|what| what.split('|').next() == Some(MISSING_CONNECTION));
        let mut problems: Vec<String> = others
            .into_iter()
            .filter(|what| {
                let fields: Vec<&str> = what.split('|').collect();
                !self.excluded.iter().any(|(kind, uuids)| {
                    fields[0] == kind && uuids.iter().all(|uuid| fields.contains(&uuid.as_str()))
                })
            })
            .map(|what| format!("no violation matches the exclusion {what}"))
            .collect();
        let missing = self
            .excluded
            .iter()
            .filter(|(kind, _)| kind == MISSING_CONNECTION)
            .count();
        if missing < connections.len() {
            problems.push(format!(
                "only {missing} missing connections match these {} exclusions: {}",
                connections.len(),
                connections.join(", ")
            ));
        }
        problems
    }
}

fn parse(text: &str) -> Result<Value, String> {
    serde_json::from_str(text).map_err(|error| format!("the report is not JSON: {error}"))
}

fn list<'a>(json: &'a Value, key: &str) -> Result<&'a Vec<Value>, String> {
    json[key]
        .as_array()
        .ok_or_else(|| format!("the report has no list `{key}`"))
}

fn string(json: &Value, key: &str) -> Result<String, String> {
    json[key]
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| format!("the report has no string `{key}`"))
}

fn violation(json: &Value) -> Result<Violation, String> {
    let items = list(json, "items")?
        .iter()
        .map(|item| {
            let position = &item["pos"];
            Ok(format!(
                "{} at {}, {}",
                string(item, "description")?,
                position["x"],
                position["y"]
            ))
        })
        .collect::<Result<_, String>>()?;
    let excluded = json["excluded"] == true;
    Ok(Violation {
        kind: string(json, "type")?,
        description: string(json, "description")?,
        items,
        excluded: excluded.then(|| json["comment"].as_str().unwrap_or_default().to_string()),
    })
}

/// Whether the standard output of a design rule check says that the board was
/// compared with its schematic. KiCad skips the comparison when it cannot read
/// the schematic, and still exits with status 0.
pub fn compared_with_schematic(output: &str) -> bool {
    output.lines().any(|line| {
        line.trim()
            .strip_prefix("Found ")
            .and_then(|rest| rest.strip_suffix(" schematic parity issues"))
            .is_some_and(|count| count.parse::<usize>().is_ok())
    })
}

/// The exclusions of the project file `text`, first those of the design rule
/// check and then those of the electrical rule check, each with its reason.
/// KiCad falls back to its default settings when it cannot read this file, so
/// it has to be valid.
pub fn exclusions(text: &str) -> Result<[Vec<(String, String)>; 2], String> {
    let json: Value =
        serde_json::from_str(text).map_err(|error| format!("is not valid JSON: {error}"))?;
    let read = |lists: &Value| match lists {
        Value::Null => Ok(Vec::new()),
        Value::Array(entries) => entries
            .iter()
            .map(|entry| match entry.as_array().map(Vec::as_slice) {
                Some([Value::String(what), Value::String(reason)]) if !reason.trim().is_empty() => {
                    Ok((what.clone(), reason.clone()))
                }
                _ => Err(format!("has an exclusion without a reason: {entry}")),
            })
            .collect(),
        _ => Err("has exclusions that are not a list".to_string()),
    };
    Ok([
        read(&json["board"]["design_settings"]["drc_exclusions"])?,
        read(&json["erc"]["erc_exclusions"])?,
    ])
}

/// The custom rules `text` with [`CANARY`] after them. A file of rules starts
/// with its version, but one that holds no rule may be empty.
pub fn with_canary(text: &str) -> String {
    let empty = sexpr::parse(text).is_ok_and(|nodes| nodes.is_empty());
    let version = if empty { "\n(version 1)" } else { "" };
    format!("{text}{version}{CANARY}")
}

/// What is wrong with the custom rules `text` under rule 3.
pub fn rules_problem(text: &str) -> Option<String> {
    let nodes = match sexpr::parse(text) {
        Ok(nodes) => nodes,
        Err(problem) => return Some(problem),
    };
    let mut problem = None;
    for node in &nodes {
        node.walk(&mut |node| {
            if node.name() == Some("severity")
                && let Some(severity @ ("ignore" | "exclusion")) = node.argument()
            {
                problem = Some(format!(
                    "{}: lowers a severity to `{severity}`; exclude the violation in the project file, with a reason",
                    node.line
                ));
            }
        });
    }
    problem
}

/// The names of the copper layers of the board `text` and of those of the
/// `others` that it uses.
pub fn layers(text: &str, others: &[&str]) -> Result<Vec<String>, String> {
    let nodes = sexpr::parse(text)?;
    let layers: Vec<String> = nodes
        .iter()
        .flat_map(|board| board.items())
        .filter(|node| node.name() == Some("layers"))
        .flat_map(|layers| layers.items())
        .filter_map(|layer| layer.items().get(1)?.text())
        .filter(|name| name.ends_with(".Cu") || others.contains(name))
        .map(str::to_string)
        .collect();
    if layers.iter().filter(|name| name.ends_with(".Cu")).count() < 2 {
        return Err("has fewer than two copper layers".to_string());
    }
    Ok(layers)
}

#[cfg(test)]
mod tests {
    use super::*;

    const VERSION: &str = "10.0.9";

    fn design(violations: &str) -> Report {
        let text = format!(
            r#"{{
                "$schema": "https://schemas.kicad.org/drc.v1.json",
                "coordinate_units": "mm",
                "date": "2026-11-15T21:28:00",
                "ignored_checks": [
                    {{ "description": "Track not centered on via", "key": "track_not_centered_on_via" }}
                ],
                "included_severities": ["error", "warning", "exclusion"],
                "kicad_version": "{VERSION}",
                "schematic_parity": [],
                "source": "board.kicad_pcb",
                "unconnected_items": [],
                "violations": [{violations}]
            }}"#
        );
        Report::design(&text).expect("the report is valid")
    }

    const WIDTH: &str = r#"{
        "description": "Track width (rule 'a link' min width 0.5000 mm; actual 0.2500 mm)",
        "items": [
            { "description": "Track [LINK] on F.Cu", "pos": { "x": 100.0, "y": 90.5 }, "uuid": "u" }
        ],
        "severity": "error",
        "type": "track_width"
    }"#;

    fn excluded(comment: &str) -> String {
        format!(
            r#"{{
                {comment}
                "description": "Via is not connected",
                "excluded": true,
                "items": [],
                "severity": "warning",
                "type": "via_dangling"
            }}"#
        )
    }

    #[test]
    fn a_report_without_violations_passes() {
        assert_eq!(design("").problems(VERSION), Vec::<String>::new());
    }

    #[test]
    fn a_violation_is_a_problem_with_its_place() {
        assert_eq!(
            design(WIDTH).problems(VERSION),
            [
                "track_width: Track width (rule 'a link' min width 0.5000 mm; actual 0.2500 mm) [Track [LINK] on F.Cu at 100.0, 90.5]"
            ]
        );
    }

    #[test]
    fn missing_connections_and_differences_from_the_schematic_are_violations() {
        for key in ["unconnected_items", "schematic_parity"] {
            let text = format!(
                r#"{{
                    "ignored_checks": [],
                    "included_severities": ["error", "warning", "exclusion"],
                    "kicad_version": "{VERSION}",
                    "schematic_parity": [],
                    "unconnected_items": [],
                    "violations": []
                }}"#
            )
            .replace(
                &format!(r#""{key}": []"#),
                &format!(r#""{key}": [{WIDTH}]"#),
            );
            let report = Report::design(&text).expect("the report is valid");
            assert_eq!(report.problems(VERSION).len(), 1, "{key}");
        }
    }

    #[test]
    fn an_exclusion_needs_a_reason() {
        let with = design(&excluded(r#""comment": "a test point","#));
        assert_eq!(with.problems(VERSION), Vec::<String>::new());
        for comment in ["", r#""comment": "","#, r#""comment": " ","#] {
            let found = design(&excluded(comment)).problems(VERSION);
            assert_eq!(
                found,
                ["excluded without a reason: via_dangling: Via is not connected"]
            );
        }
    }

    #[test]
    fn an_exclusion_matches_a_violation_that_is_still_there() {
        let clearance = r#"{
            "comment": "one net in the product",
            "description": "Clearance violation (netclass 'Default' clearance 0.2000 mm; actual 0.1000 mm)",
            "excluded": true,
            "items": [
                { "description": "Via [A] on F.Cu - B.Cu", "pos": { "x": 1.0, "y": 1.0 }, "uuid": "u-1" },
                { "description": "Via [B] on F.Cu - B.Cu", "pos": { "x": 1.5, "y": 1.0 }, "uuid": "u-2" }
            ],
            "severity": "error",
            "type": "clearance"
        }"#;
        let exclusion = |what: &str| (what.to_string(), "a reason".to_string());
        let matching = exclusion("clearance|1250000|1000000|u-1|u-2");
        // Once for each of the two copper layers.
        let report = design(&format!("{clearance}, {clearance}"));
        assert_eq!(
            report.stale(std::slice::from_ref(&matching)),
            Vec::<String>::new()
        );
        for stale in [
            "clearance|1250000|1000000|u-1|u-3",
            "hole_clearance|1250000|1000000|u-1|u-2",
        ] {
            let exclusions = [matching.clone(), exclusion(stale)];
            assert_eq!(
                report.stale(&exclusions),
                [format!("no violation matches the exclusion {stale}")]
            );
        }
        // A violation that is not excluded does not count.
        let report = design(&clearance.replace("true", "false"));
        assert_eq!(report.stale(&[matching]).len(), 1);
    }

    #[test]
    fn an_exclusion_of_a_missing_connection_may_name_another_object() {
        let connection = r#"{
            "comment": "joined by the cable",
            "description": "Missing connection between items",
            "excluded": true,
            "items": [
                { "description": "Track [A] on F.Cu", "pos": { "x": 1.0, "y": 1.0 }, "uuid": "track" },
                { "description": "Pad 1 [A] of J1", "pos": { "x": 9.0, "y": 1.0 }, "uuid": "pad-2" }
            ],
            "severity": "error",
            "type": "unconnected_items"
        }"#;
        let exclusion = |x: usize| {
            (
                format!("unconnected_items|{x}|1000000|F.Cu|2|pad-1|pad-2"),
                "a reason".to_string(),
            )
        };
        let report = design(connection);
        assert_eq!(report.stale(&[exclusion(1)]), Vec::<String>::new());
        let found = report.stale(&[exclusion(1), exclusion(2)]);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].starts_with("only 1 missing connections match these 2 exclusions"));
    }

    #[test]
    fn an_ignored_check_needs_a_reason_in_the_table() {
        let mut report = design("");
        report.ignored.insert("clearance".to_string());
        assert_eq!(
            report.problems(VERSION),
            ["the check `clearance` is ignored"]
        );
    }

    #[test]
    fn a_report_of_another_version_fails() {
        assert_eq!(
            design("").problems("10.0.10"),
            ["the report is from KiCad 10.0.9, not 10.0.10"]
        );
    }

    #[test]
    fn a_report_that_hides_the_exclusions_is_refused() {
        let text = r#"{ "included_severities": ["error", "warning"], "sheets": [] }"#;
        assert_eq!(
            Report::electrical(text),
            Err("the report leaves out the severity `exclusion`".to_string())
        );
    }

    #[test]
    fn an_electrical_report_groups_violations_by_sheet() {
        let text = format!(
            r#"{{
                "ignored_checks": [],
                "included_severities": ["error", "warning", "exclusion"],
                "kicad_version": "{VERSION}",
                "sheets": [
                    {{ "path": "/", "violations": [] }},
                    {{ "path": "/power/", "violations": [{WIDTH}] }}
                ]
            }}"#
        );
        let report = Report::electrical(&text).expect("the report is valid");
        assert_eq!(report.problems(VERSION).len(), 1);
    }

    #[test]
    fn the_canary_is_a_rule_that_its_violation_names() {
        assert_eq!(sexpr::parse(CANARY).expect("it is valid").len(), 1);
        assert!(CANARY.contains(CANARY_NAME));
        let found = Violation {
            kind: "assertion_failure".to_string(),
            description: format!("Assertion failure (rule '{CANARY_NAME}')"),
            items: Vec::new(),
            excluded: None,
        };
        assert!(found.is_canary());
        assert!(!design(WIDTH).violations[0].is_canary());
    }

    #[test]
    fn the_canary_follows_the_version_of_the_rules() {
        let start = |rules: &str| {
            let nodes = sexpr::parse(&with_canary(rules)).expect("it is valid");
            let names: Vec<_> = nodes
                .iter()
                .map(|node| node.name().map(str::to_string))
                .collect();
            names
        };
        let expected = ["version", "rule"].map(|name| Some(name.to_string()));
        for rules in ["", "# No custom rules.", "(version 1)", "(version 1)\n"] {
            assert_eq!(start(rules), expected, "{rules:?}");
        }
        assert_eq!(start("(version 1)\n(rule \"a\")\n").len(), 3);
    }

    #[test]
    fn the_output_tells_whether_the_schematic_was_compared() {
        assert!(compared_with_schematic(
            "Found 0 violations\nFound 0 unconnected items\nFound 0 schematic parity issues\n"
        ));
        assert!(!compared_with_schematic(
            "Found 0 violations\nFound 0 unconnected items\n"
        ));
    }

    #[test]
    fn reads_the_exclusions_of_a_project() {
        let project = r#"{
            "board": { "design_settings": { "drc_exclusions": [["via_dangling|1|2|a|b", "a test point"]] } },
            "erc": { "erc_exclusions": [] }
        }"#;
        assert_eq!(
            exclusions(project),
            Ok([
                vec![(
                    "via_dangling|1|2|a|b".to_string(),
                    "a test point".to_string()
                )],
                Vec::new()
            ])
        );
        assert_eq!(exclusions("{}"), Ok([Vec::new(), Vec::new()]));
    }

    #[test]
    fn rejects_an_exclusion_without_a_reason_in_the_project() {
        for entry in [r#""via_dangling|1|2|a|b""#, r#"["a", ""]"#, r#"["a"]"#] {
            let project = format!(r#"{{ "erc": {{ "erc_exclusions": [{entry}] }} }}"#);
            let found = exclusions(&project).expect_err("the exclusion has no reason");
            assert!(found.starts_with("has an exclusion without a reason"));
        }
        assert!(exclusions("{,}").is_err());
    }

    #[test]
    fn rejects_a_rule_that_hides_its_violations() {
        let rule = |severity: &str| {
            format!(
                "(version 1)\n(rule \"a\"\n  (severity {severity})\n  (constraint clearance (min 1mm)))\n"
            )
        };
        assert_eq!(rules_problem(&rule("warning")), None);
        for severity in ["ignore", "exclusion"] {
            let found = rules_problem(&rule(severity)).expect("the rule hides its violations");
            assert!(found.starts_with("3: lowers a severity"), "{found}");
        }
        assert!(rules_problem("(rule").is_some());
    }

    #[test]
    fn reads_the_layers_that_a_board_uses() {
        let board = "(kicad_pcb (layers (0 \"F.Cu\" signal) (4 \"In1.Cu\" signal) (2 \"B.Cu\" signal) (1 \"F.Mask\" user)))";
        assert_eq!(
            layers(board, &["F.Mask", "B.Mask"]),
            Ok(["F.Cu", "In1.Cu", "B.Cu", "F.Mask"]
                .map(str::to_string)
                .to_vec())
        );
        assert!(layers("(kicad_pcb (layers (1 \"F.Mask\" user)))", &["F.Mask"]).is_err());
    }
}
