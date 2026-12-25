//! The steps of a run plan entry: what the run sends to the console, which
//! keys it presses and what it expects on the display
//! (`docs/bench/formats.md`, steps of version 2). Only the sends are steps
//! of version 1.

use std::collections::BTreeSet;

use serde::{Deserialize, Deserializer, Serialize, de::Error as _};

use crate::digest::Sha256;
use crate::document::{is_name, named_enum};
use crate::pattern::LinePattern;
use crate::plan::{MAX_MS, MAX_SEND, Picture, Region};

/// The usage page of the keys of a keyboard.
pub const KEYBOARD_PAGE: u16 = 0x07;

/// The most keys other than modifiers that can be held at once.
pub const MAX_HELD: usize = 6;

/// The most cells of a pattern.
const MAX_CELLS: u32 = 1024;

/// The word of `since` that gives a step no key.
const NO_KEY: &str = "none";

/// One step of an entry. It starts once the step before it is done,
/// `wait_ms` have passed since then and the line of `after` has been read.
#[derive(Clone, Debug, Deserialize)]
#[serde(try_from = "toml::Table")]
pub struct Step {
    pub after: Option<String>,
    pub wait_ms: u64,
    pub action: Action,
}

/// What a step does.
#[derive(Clone, Debug)]
pub enum Action {
    Send(SendStep),
    Inject(InjectStep),
    ExpectRegion(RegionStep),
}

/// Bytes sent to the console, and the line that must answer them within
/// `timeout_ms`.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SendStep {
    pub send: String,
    pub expect: LinePattern,
    pub timeout_ms: u64,
}

/// A key: a usage and its usage page.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Key {
    pub page: u16,
    pub usage: u16,
}

impl Key {
    /// Whether it is a modifier, which a report holds apart from other keys.
    pub fn is_modifier(self) -> bool {
        self.page == KEYBOARD_PAGE && (0xE0..=0xE7).contains(&self.usage)
    }
}

/// What an `inject` step does with the keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keys {
    Press(Key),
    Release(Key),
    /// Presses a key and releases it `ms` after the press was sent.
    Hold {
        key: Key,
        ms: u64,
    },
    ReleaseAll,
}

/// Reports of keys, each of which the board must take in time.
#[derive(Clone, Debug)]
pub struct InjectStep {
    pub keys: Keys,
    pub taken_within_ms: u64,
    pub label: Option<String>,
    /// The line, with the group `value`, in which the system under test
    /// says under which number it traced the key.
    pub trace: Option<LinePattern>,
}

impl InjectStep {
    /// The key that the step presses.
    pub fn pressed(&self) -> Option<Key> {
        match self.keys {
            Keys::Press(key) | Keys::Hold { key, .. } => Some(key),
            Keys::Release(_) | Keys::ReleaseAll => None,
        }
    }

    /// How many reports the step sends: a hold presses and releases.
    pub fn reports(&self) -> usize {
        match self.keys {
            Keys::Hold { .. } => 2,
            _ => 1,
        }
    }
}

/// A region that must show what the step expects within `timeout_ms`.
#[derive(Clone, Debug)]
pub struct RegionStep {
    pub region: String,
    pub comparison: Comparison,
    pub timeout_ms: u64,
    /// The label of the step whose key the picture answers, or `none`.
    pub since: Option<String>,
    pub max_latency_ns: Option<u64>,
}

/// When a region matches.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Comparison {
    /// Its bytes have this digest.
    Exact { sha256: Sha256 },
    /// It shows these dark and light cells, row by row.
    Pattern {
        columns: u32,
        rows: u32,
        cells: String,
    },
    /// Few of its pixels differ from those of a picture.
    Tolerance {
        picture: String,
        max_channel_difference: u8,
        max_outliers_ppm: u32,
    },
}

impl Step {
    /// The send, if the step is one.
    pub fn send(&self) -> Option<&SendStep> {
        match &self.action {
            Action::Send(send) => Some(send),
            _ => None,
        }
    }

    /// The report of keys, if the step is one.
    pub fn inject(&self) -> Option<&InjectStep> {
        match &self.action {
            Action::Inject(inject) => Some(inject),
            _ => None,
        }
    }

    /// The expected region, if the step is one.
    pub fn expect_region(&self) -> Option<&RegionStep> {
        match &self.action {
            Action::ExpectRegion(expect) => Some(expect),
            _ => None,
        }
    }
}

/// The message of `error`, with the key that it is about on its last line.
pub(crate) fn message(error: toml::de::Error) -> String {
    let text = error.to_string();
    match text.trim_end().rsplit_once("\nin `") {
        Some((message, key)) => format!("{message}, in `{key}"),
        None => text.trim_end().to_string(),
    }
}

/// Reads the steps of an entry; the error says which step it is.
pub(crate) fn numbered<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Vec<Step>>, D::Error> {
    let Some(tables) = Option::<Vec<toml::Table>>::deserialize(deserializer)? else {
        return Ok(None);
    };
    let step = |(index, table): (usize, toml::Table)| {
        let broken = |broken| D::Error::custom(format!("step {index}: {broken}"));
        Step::try_from(table).map_err(broken)
    };
    let steps: Result<Vec<Step>, D::Error> = tables.into_iter().enumerate().map(step).collect();
    steps.map(Some)
}

impl TryFrom<toml::Table> for Step {
    type Error = String;

    fn try_from(mut table: toml::Table) -> Result<Self, String> {
        let own = |key: &'static str| move |error| format!("{}, in `{key}`", message(error));
        let after = table.remove("after").map(toml::Value::try_into);
        let wait_ms = table.remove("wait_ms").map(toml::Value::try_into);
        let kinds = ["send", "inject", "expect_region"];
        let action = match kinds.map(|kind| table.contains_key(kind)) {
            [true, false, false] => Action::Send(table.try_into().map_err(message)?),
            [false, true, false] => {
                Action::Inject(table.try_into::<RawInject>().map_err(message)?.check()?)
            }
            [false, false, true] => {
                Action::ExpectRegion(table.try_into::<RawRegion>().map_err(message)?.check()?)
            }
            _ => {
                return Err(
                    "a step has one of send and, in version 2, inject and expect_region".into(),
                );
            }
        };
        Ok(Self {
            after: after.transpose().map_err(own("after"))?,
            wait_ms: wait_ms.transpose().map_err(own("wait_ms"))?.unwrap_or(0),
            action,
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum RawKeys {
    Press,
    Release,
    Hold,
    ReleaseAll,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawInject {
    inject: RawKeys,
    page: Option<u16>,
    usage: Option<u16>,
    hold_ms: Option<u64>,
    taken_within_ms: u64,
    label: Option<String>,
    trace: Option<LinePattern>,
}

impl RawInject {
    fn check(self) -> Result<InjectStep, String> {
        let page = self.page.unwrap_or(KEYBOARD_PAGE);
        let key = self.usage.map(|usage| Key { page, usage });
        let keys = match (self.inject, key, self.hold_ms) {
            (RawKeys::Press, Some(key), None) => Keys::Press(key),
            (RawKeys::Release, Some(key), None) => Keys::Release(key),
            (RawKeys::Hold, Some(key), Some(ms)) => Keys::Hold { key, ms },
            (RawKeys::ReleaseAll, None, None) if self.page.is_none() => Keys::ReleaseAll,
            _ => {
                return Err(
                    "press, release and hold have a usage, release_all has neither usage nor page, \
                     and hold alone has hold_ms"
                        .into(),
                );
            }
        };
        if key.is_some_and(|key| key.page == 0 || key.usage == 0) {
            return Err("a usage and a usage page are 1 to 65535".into());
        }
        Ok(InjectStep {
            keys,
            taken_within_ms: self.taken_within_ms,
            label: self.label,
            trace: self.trace,
        })
    }
}

named_enum! {
    /// A way of comparing a region.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "lowercase")]
    pub enum Method {
        Exact = "exact",
        Pattern = "pattern",
        Tolerance = "tolerance",
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawRegion {
    expect_region: String,
    method: Method,
    sha256: Option<Sha256>,
    columns: Option<u32>,
    rows: Option<u32>,
    cells: Option<String>,
    picture: Option<String>,
    max_channel_difference: Option<u8>,
    max_outliers_ppm: Option<u32>,
    timeout_ms: u64,
    since: Option<String>,
    max_latency_ns: Option<u64>,
}

impl RawRegion {
    fn check(self) -> Result<RegionStep, String> {
        let name = self.method;
        let exact = self.sha256;
        let pattern = (self.columns, self.rows, self.cells);
        let tolerance = (
            self.picture,
            self.max_channel_difference,
            self.max_outliers_ppm,
        );
        let comparison = match (name, exact, pattern, tolerance) {
            (Method::Exact, Some(sha256), (None, None, None), (None, None, None)) => {
                Comparison::Exact { sha256 }
            }
            (
                Method::Pattern,
                None,
                (Some(columns), Some(rows), Some(cells)),
                (None, None, None),
            ) => Comparison::Pattern {
                columns,
                rows,
                cells,
            },
            (
                Method::Tolerance,
                None,
                (None, None, None),
                (Some(picture), Some(max_channel_difference), Some(max_outliers_ppm)),
            ) => Comparison::Tolerance {
                picture,
                max_channel_difference,
                max_outliers_ppm,
            },
            _ => return Err(format!("{name} has its own keys and no other method's")),
        };
        Ok(RegionStep {
            region: self.expect_region,
            comparison,
            timeout_ms: self.timeout_ms,
            since: self.since,
            max_latency_ns: self.max_latency_ns,
        })
    }
}

/// The key that the `expect_region` step `index` of `steps` answers: the
/// index of the `inject` step that presses it. `None` without one.
pub fn key_of(steps: &[Step], index: usize) -> Option<usize> {
    let expect = steps.get(index)?.expect_region()?;
    let mut before = steps[..index].iter().enumerate().rev();
    let presses = |step: &Step| {
        step.inject()
            .is_some_and(|inject| inject.pressed().is_some())
    };
    let found = match expect.since.as_deref() {
        Some(NO_KEY) => None,
        Some(label) => before.find(|(_, step)| {
            let named = |inject: &InjectStep| inject.label.as_deref() == Some(label);
            step.inject().is_some_and(named) && presses(step)
        }),
        None => before.find(|(_, step)| presses(step)),
    };
    found.map(|(index, _)| index)
}

/// Checks the rules of `steps` that no other document decides, against the
/// `regions` of their entry and the `pictures` of the plan; the error is the
/// rule that a step breaks.
pub(crate) fn check(
    steps: &[Step],
    regions: &[Region],
    pictures: &[Picture],
) -> Result<(), String> {
    let ms = |ms: u64| (1..=MAX_MS).contains(&ms);
    let mut labels = BTreeSet::new();
    let mut held = BTreeSet::new();
    for (index, step) in steps.iter().enumerate() {
        let rule = |kept: bool, rule: &str| {
            let broken = || format!("step {index}: {rule}");
            kept.then_some(()).ok_or_else(broken)
        };
        rule(
            index > 0 || step.after.is_some(),
            "the first step has after",
        )?;
        rule(step.wait_ms <= MAX_MS, "a wait is at most 1 h")?;
        match &step.action {
            Action::Send(send) => {
                let bytes = (1..=MAX_SEND).contains(&send.send.len());
                rule(bytes, "a step sends 1 to 4096 bytes")?;
                rule(ms(send.timeout_ms), "the timeout is 1 ms to 1 h")?;
            }
            Action::Inject(inject) => {
                rule(ms(inject.taken_within_ms), "taken_within_ms is 1 ms to 1 h")?;
                if let Some(label) = &inject.label {
                    let own = is_name(label) && label != NO_KEY && labels.insert(label);
                    rule(own, "the labels are distinct names other than none")?;
                }
                let trace = inject.trace.as_ref();
                rule(
                    trace.is_none_or(|line| line.has_group("value")),
                    "trace has the group value",
                )?;
                if let Some(key) = inject.pressed() {
                    rule(held.insert(key), "the key is held already")?;
                    let others = held.iter().filter(|key: &&Key| !key.is_modifier());
                    rule(
                        others.count() <= MAX_HELD,
                        "six keys are held besides modifiers",
                    )?;
                }
                match inject.keys {
                    Keys::Press(_) => {}
                    Keys::Release(key) => rule(held.remove(&key), "the key is not held")?,
                    Keys::Hold { key, ms: hold } => {
                        held.remove(&key);
                        rule(ms(hold), "hold_ms is 1 ms to 1 h")?;
                        let within = inject.taken_within_ms <= hold;
                        rule(within, "taken_within_ms is at most hold_ms")?;
                    }
                    Keys::ReleaseAll => held.clear(),
                }
            }
            Action::ExpectRegion(expect) => {
                rule(ms(expect.timeout_ms), "the timeout is 1 ms to 1 h")?;
                let key = key_of(steps, index);
                let none = expect.since.as_deref().is_none_or(|since| since == NO_KEY);
                rule(
                    key.is_some() || none,
                    "since is no label of a step before that presses a key",
                )?;
                rule(
                    key.is_some() || expect.max_latency_ns.is_none(),
                    "a latency needs a key",
                )?;
                let region = regions.iter().find(|region| region.name == expect.region);
                let Some(region) = region else {
                    return rule(false, "the entry has no such region");
                };
                expect
                    .comparison
                    .check(region, pictures)
                    .map_err(|broken| format!("step {index}: {broken}"))?;
            }
        }
    }
    Ok(())
}

impl Comparison {
    /// The name of the method in documents.
    pub fn name(&self) -> Method {
        match self {
            Comparison::Exact { .. } => Method::Exact,
            Comparison::Pattern { .. } => Method::Pattern,
            Comparison::Tolerance { .. } => Method::Tolerance,
        }
    }

    /// The name of the picture that the region is compared with, if any.
    pub fn picture(&self) -> Option<&str> {
        match self {
            Comparison::Tolerance { picture, .. } => Some(picture),
            _ => None,
        }
    }

    /// Checks the keys of the method for `region`.
    fn check(&self, region: &Region, pictures: &[Picture]) -> Result<(), &'static str> {
        match self {
            Comparison::Exact { .. } => Ok(()),
            Comparison::Pattern {
                columns,
                rows,
                cells,
            } => {
                let cut = |size: u32, by: u32| by > 0 && size.is_multiple_of(by);
                let count = columns.saturating_mul(*rows);
                if !cut(region.width, *columns) || !cut(region.height, *rows) || count > MAX_CELLS {
                    return Err("columns and rows cut the region into at most 1024 equal cells");
                }
                let digits = cells.bytes().all(|cell| matches!(cell, b'0' | b'1'));
                if cells.len() != count as usize || !digits {
                    return Err("cells has a 0 or a 1 for each cell");
                }
                Ok(())
            }
            Comparison::Tolerance {
                picture,
                max_outliers_ppm,
                ..
            } => {
                let picture = pictures.iter().find(|known| &known.name == picture);
                let size = [region.width, region.height];
                match picture {
                    None => Err("the plan has no such picture"),
                    Some(picture) if [picture.width, picture.height] != size => {
                        Err("the picture has the size of the region")
                    }
                    Some(_) if *max_outliers_ppm > 1_000_000 => {
                        Err("max_outliers_ppm is at most 1000000")
                    }
                    Some(_) => Ok(()),
                }
            }
        }
    }
}
