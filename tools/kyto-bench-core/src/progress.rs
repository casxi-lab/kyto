//! How far the steps of a cold boot are (`docs/bench/formats.md`, steps of
//! version 2): which line a step waits for, when it can start and when it is
//! done, all from what a receipt records. A run asks while it goes on, and a
//! reader of its receipt asks the same of the record.

use std::collections::{BTreeMap, BTreeSet};

use crate::document::Version;
use crate::observe::{MarkerSeen, StepSeen, TraceSeen};
use crate::plan::{AfterFailedStep, Entry, Measure};
use crate::power::nanos;
use crate::receipt::{Event, EventKind, Taken, UsbState};
use crate::records::{self, SystemLogSeen};
use crate::steps::{Action, InjectStep, Keys, key_of};

/// A complete line of the console output: where it starts, where its content
/// ends, and when it came.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub offset: u64,
    pub end: u64,
    pub at_ns: u64,
}

/// What became of a step: when that was known, and whether it failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Outcome {
    pub at_ns: u64,
    pub failed: bool,
}

/// What became of an `expect_region` step by a time, if that is known.
pub type RegionOutcome<'a> = &'a dyn Fn(usize, u64) -> Option<Outcome>;

/// The record of a cold boot so far, as the steps read it.
#[derive(Clone, Copy)]
pub struct Progress<'a> {
    /// The version of the receipt whose rules hold.
    pub version: Version,
    pub entry: &'a Entry,
    pub bytes: &'a [u8],
    pub lines: &'a [Span],
    /// The marker lines, in order, the places among them of those of each
    /// name, and the end of the last complete line.
    pub markers: &'a [MarkerSeen],
    pub named: &'a BTreeMap<String, Vec<usize>>,
    pub complete: u64,
    /// The event of each `send` step that was sent, and its response if it has
    /// one.
    pub sends: &'a BTreeMap<usize, usize>,
    pub responses: &'a BTreeMap<usize, Span>,
    pub events: &'a [Event],
    pub region: RegionOutcome<'a>,
}

impl<'a> Progress<'a> {
    /// The events that `step` made, with their indexes: its send, its
    /// reports or its start.
    fn own(&self, step: usize) -> impl Iterator<Item = (usize, &'a Event)> + use<'a> {
        let sent = self.sends.get(&step).copied();
        let events = self.events.iter().enumerate();
        events.filter(move |(index, event)| match event.event {
            EventKind::Send { .. } => sent == Some(*index),
            EventKind::Inject { step: own, .. } | EventKind::AwaitRegion { step: own } => {
                own == step
            }
            _ => false,
        })
    }

    /// The first event that `step` made, once it has started.
    fn first(&self, step: usize) -> Option<&'a Event> {
        match self.entry.steps().get(step)?.send() {
            Some(_) => self.events.get(*self.sends.get(&step)?),
            None => self.own(step).next().map(|(_, event)| event),
        }
    }

    /// What became of `step` by `now`; `None` while it is not known.
    pub fn outcome(&self, step: usize, now: u64) -> Option<Outcome> {
        let outcome = match &self.entry.steps().get(step)?.action {
            Action::Send(send) => {
                let sent = self.first(step)?.at_ns;
                let response = self.responses.get(&step);
                Outcome {
                    at_ns: response.map_or(sent.saturating_add(nanos(send.timeout_ms)), |line| {
                        line.at_ns
                    }),
                    failed: response.is_none(),
                }
            }
            Action::Inject(inject) => self.injected(step, inject)?,
            Action::ExpectRegion(_) => return (self.region)(step, now),
        };
        (outcome.at_ns <= now).then_some(outcome)
    }

    /// What became of the reports of `step`, once all were sent: the last one
    /// was taken, or its time is over.
    fn injected(&self, step: usize, inject: &InjectStep) -> Option<Outcome> {
        let reports: Vec<&Event> = self.own(step).map(|(_, event)| event).collect();
        let last = reports
            .last()
            .filter(|_| reports.len() == inject.reports())?;
        let over = last.at_ns.saturating_add(nanos(inject.taken_within_ms));
        let taken = |report: &&Event| taken_in_time(report, inject).is_some();
        Some(Outcome {
            at_ns: taken_in_time(last, inject).unwrap_or(over),
            failed: !reports.iter().all(taken) || released_early(&reports, inject),
        })
    }

    /// When `step` was done, by `now`. One that failed is done only in an
    /// entry that goes on after it.
    pub fn done(&self, step: usize, now: u64) -> Option<u64> {
        let outcome = self.outcome(step, now)?;
        let goes_on = self.entry.after_failed_step == AfterFailedStep::Continue;
        (!outcome.failed || goes_on).then_some(outcome.at_ns)
    }

    /// The line of the marker that `step` starts after, once it was read.
    pub fn trigger(&self, step: usize) -> Option<&'a MarkerSeen> {
        let after = self.entry.steps().get(step)?.after.as_ref()?;
        self.marker(after, self.search_from(step)?)
    }

    /// The offset from which on the line of the marker of `step` counts: the
    /// response before it, or the bytes received before the step before it
    /// did something, or before its key was sent.
    fn search_from(&self, step: usize) -> Option<u64> {
        let Some(before) = step.checked_sub(1) else {
            return Some(0);
        };
        if let Some(response) = self.responses.get(&before) {
            return Some(response.offset);
        }
        let steps = self.entry.steps();
        let pressed = key_of(steps, before).filter(|key| {
            steps[*key..before]
                .iter()
                .all(|step| step.inject().is_some())
        });
        let first = pressed
            .and_then(|key| self.first(key))
            .or_else(|| self.first(before));
        first.map(|event| event.received)
    }

    /// When `step` can start, as far as that is known by `now`: the step
    /// before it is done, its wait is over and its line was read. The wait of
    /// the first step counts from its line.
    pub fn starts(&self, step: usize, now: u64) -> Option<u64> {
        let planned = self.entry.steps().get(step)?;
        let line = match planned.after {
            Some(_) => Some(self.trigger(step)?.at_ns),
            None => None,
        };
        let since = match step.checked_sub(1) {
            Some(before) => self.done(before, now)?,
            None => line?,
        };
        let waited = since.saturating_add(nanos(planned.wait_ms));
        Some(waited.max(line.unwrap_or(0)))
    }

    /// Whether `step` could start when `event`, its own, came: at that time,
    /// and with its line and the response before it read to their ends.
    /// Version 1 goes by the bytes received before it alone.
    pub fn could_start(&self, step: usize, event: &Event) -> bool {
        match self.version {
            Version::V1 => self.starts(step, u64::MAX).is_some(),
            Version::V2 => {
                let read = |line: u64| {
                    let read = self.bytes.get(line as usize..event.received as usize);
                    read.is_some_and(|read| read.contains(&b'\n'))
                };
                let before = step.checked_sub(1);
                let response = before.and_then(|before| self.responses.get(&before));
                let line = self.trigger(step).map(|marker| marker.line);
                let mut lines = line.into_iter().chain(response.map(|line| line.offset));
                let starts = self.starts(step, event.at_ns);
                lines.all(read) && starts.is_some_and(|starts| starts <= event.at_ns)
            }
        }
    }

    /// The steps that started before they could, but for sends, which then
    /// are none.
    pub fn early(&self) -> BTreeSet<usize> {
        let early = |step: &usize| {
            let first = self.first(*step);
            first.is_some_and(|event| !self.could_start(*step, event))
        };
        (0..self.entry.steps().len()).filter(early).collect()
    }

    /// The steps that did something in a cold boot that ended at `end`, and
    /// the sends whose bytes were not sent though they had their line. The
    /// regions are left out.
    pub fn steps(&self, end: u64) -> Vec<StepSeen> {
        let steps = self.entry.steps().iter().enumerate();
        let seen = steps.filter_map(|(step, planned)| {
            let own: Vec<usize> = self.own(step).map(|(index, _)| index).collect();
            let line = self.trigger(step).map(|marker| marker.line);
            let ready = || {
                let done = step == 0 || self.done(step - 1, end).is_some();
                done && (planned.after.is_none() || line.is_some())
            };
            let send = planned.send().is_some();
            if own.is_empty() && !(send && ready()) {
                return None;
            }
            let inject = planned.inject().is_some();
            Some(StepSeen {
                step,
                trigger_line: line,
                send_event: own.first().copied().filter(|_| send),
                response_line: self.responses.get(&step).map(|line| line.offset),
                trace: self.trace(step),
                inject_events: if inject { own } else { Vec::new() },
                region: None,
            })
        });
        seen.collect()
    }

    /// The line in which the system under test says under which number it
    /// traced the key of `step`: the first that starts after the bytes
    /// received before its first report and within those received before
    /// that of the next step with a trace.
    fn trace(&self, step: usize) -> Option<TraceSeen> {
        let steps = self.entry.steps();
        let form = steps.get(step)?.inject()?.trace.as_ref()?;
        let from = self.first(step)?.received;
        let traced = |index: &usize| {
            let inject = steps[*index].inject();
            inject.is_some_and(|inject| inject.trace.is_some())
        };
        let next = (step + 1..steps.len()).filter(traced);
        let until = next.filter_map(|index| self.first(index)).next();
        let until = until.map_or(u64::MAX, |event| event.received);
        let at = self.lines.partition_point(|line| line.offset < from);
        let mut lines = self.lines[at..]
            .iter()
            .take_while(|line| line.offset < until);
        lines.find_map(|line| {
            let value = form.group(self.content(line), "value")?;
            Some(TraceSeen {
                line: line.offset,
                value: String::from_utf8_lossy(value).into_owned(),
            })
        })
    }

    /// The bytes of `line`, without its line ending.
    fn content(&self, line: &Span) -> &'a [u8] {
        &self.bytes[line.offset as usize..line.end as usize]
    }

    /// The copies of the record that the system under test was asked for, in
    /// an entry with one.
    pub fn system_logs(&self) -> Option<Vec<SystemLogSeen>> {
        let log = self.entry.system_log.as_ref()?;
        let events = self.events.iter().enumerate();
        let copies = events.filter_map(|(request_event, event)| {
            if !matches!(event.event, EventKind::LogRequest { .. }) {
                return None;
            }
            let from = self.marker(&log.from, event.received);
            let to = from.and_then(|from| self.marker(&log.to, from.line + 1));
            Some(SystemLogSeen {
                request_event,
                from_line: from.map(|marker| marker.line),
                to_line: to.map(|marker| marker.line),
            })
        });
        Some(copies.collect())
    }

    /// The first complete line of the marker `name` that starts at `from` or
    /// after.
    fn marker(&self, name: &str, from: u64) -> Option<&'a MarkerSeen> {
        let named = self.named.get(name)?;
        let at = named.partition_point(|at| self.markers[*at].line < from);
        let marker = &self.markers[*named.get(at)?];
        (marker.line < self.complete).then_some(marker)
    }

    /// The start and the end of the stretch of the supply that `measure`
    /// names, as far as they are known: from the power on or the first line
    /// of `from`, to the end of the cold boot or the first line of `to` that
    /// starts after that.
    pub fn stretch(&self, measure: &Measure) -> (Option<u64>, Option<u64>) {
        records::stretch(measure, self.events, |name, from| self.marker(name, from))
    }

    /// What became, by `now`, of the last request for that record: its last
    /// line came, or its time is over. `None` without a request or while its
    /// answer comes.
    pub fn answered(&self, now: u64) -> Option<Outcome> {
        let log = self.entry.system_log.as_ref()?;
        let copies = self.system_logs()?;
        let copy = copies.last()?;
        let until = self.events[copy.request_event]
            .at_ns
            .saturating_add(nanos(log.timeout_ms));
        let to = copy.to_line.and_then(|line| self.marker(&log.to, line));
        let outcome = match to.filter(|marker| marker.at_ns <= until) {
            Some(marker) => Outcome {
                at_ns: marker.at_ns,
                failed: false,
            },
            None => Outcome {
                at_ns: until,
                failed: true,
            },
        };
        (outcome.at_ns <= now).then_some(outcome)
    }
}

/// When the board took the report of `event`, which `inject` sent, if it did
/// in time. It takes none from a keyboard that is not connected.
pub(crate) fn taken_in_time(event: &Event, inject: &InjectStep) -> Option<u64> {
    let EventKind::Inject {
        taken: Taken::Yes,
        taken_at_ns,
        usb,
        ..
    } = event.event
    else {
        return None;
    };
    if usb == Some(UsbState::Detached) {
        return None;
    }
    let over = event.at_ns.saturating_add(nanos(inject.taken_within_ms));
    taken_at_ns.filter(|at| (event.at_ns..=over).contains(at))
}

/// Whether `reports`, those of `inject`, release a key that it holds sooner
/// after the press than it says.
pub(crate) fn released_early(reports: &[&Event], inject: &InjectStep) -> bool {
    match (inject.keys, reports) {
        (Keys::Hold { ms, .. }, [press, release]) => {
            release.at_ns < press.at_ns.saturating_add(nanos(ms))
        }
        _ => false,
    }
}

/// The steps of `entry` after which a run asks for the record that the
/// system under test keeps of itself: after so many steps that press a key,
/// once none is held, and after the last step when one pressed a key since.
pub fn requests(entry: &Entry) -> BTreeSet<usize> {
    let Some(log) = &entry.system_log else {
        return BTreeSet::new();
    };
    let (mut after, mut held, mut presses) = (BTreeSet::new(), BTreeSet::new(), 0);
    let last = entry.steps().len().saturating_sub(1);
    for (index, step) in entry.steps().iter().enumerate() {
        match step.inject().map(|inject| inject.keys) {
            Some(Keys::Press(key)) => {
                held.insert(key);
                presses += 1;
            }
            Some(Keys::Hold { .. }) => presses += 1,
            Some(Keys::Release(key)) => {
                held.remove(&key);
            }
            Some(Keys::ReleaseAll) => held.clear(),
            None => {}
        }
        let due = presses >= log.every_presses && held.is_empty();
        if due || (index == last && presses > 0) {
            after.insert(index);
            presses = 0;
        }
    }
    after
}
