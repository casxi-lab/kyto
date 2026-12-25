//! What the steps of a cold boot saw on the display (`docs/bench/formats.md`,
//! the display in a receipt and steps in a receipt). A run gives each frame
//! to a [`Watcher`], which keeps what the regions of the steps read and no
//! whole frame; [`Shown`] judges that record, for the run and for a reader of
//! its receipt alike.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::instance::{CaptureParameters, Parameters};
use crate::plan::{Entry, MAX_PICTURE_PIXELS, Picture, Region};
use crate::power::{self, nanos};
use crate::progress::{Outcome, taken_in_time};
use crate::receipt::{Base64, Event, EventKind, KeyAction, SignalSeen, Unmet};
use crate::region::{Brightness, Reading, cut};
use crate::steps::{Comparison, Method, RegionStep, key_of};

/// The most looks of a cold boot.
pub const MAX_LOOKS: usize = 65_536;

/// The most bytes of pixels in the looks of a cold boot.
pub const MAX_LOOK_BYTES: usize = 16 << 20;

/// How many frame periods without a frame show that a capture device whose
/// signal is locked stalled.
const STALLED_PERIODS: u64 = 10;

/// How many frame periods a wait has to last before it shows by itself that
/// no frame came: a shorter one can pass between two frames.
const SHOWN_PERIODS: u64 = 2;

/// A frame: its number, and when it arrived on the host.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FrameSeen {
    pub sequence: u64,
    pub at_ns: u64,
}

/// What the capture device showed in a cold boot: the frames that arrived,
/// the numbers missing between them while the signal stayed locked, and what
/// the steps looked at, in the order of the steps.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Display {
    pub frames: u64,
    pub lost: u64,
    pub looks: Vec<Look>,
}

/// A stretch of frames in which the region of a step read the same.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Look {
    pub step: usize,
    /// Whether this is the last frame before the key of the step was sent.
    pub baseline: bool,
    pub first: FrameSeen,
    pub last: FrameSeen,
    pub frames: u64,
    pub sha256: crate::digest::Sha256,
    pub brightness: Option<Brightness>,
    pub outliers: Option<u64>,
    pub pixels_base64: Option<Base64>,
}

impl Look {
    fn new(step: usize, baseline: bool, frame: FrameSeen, reading: Reading) -> Self {
        Self {
            step,
            baseline,
            first: frame,
            last: frame,
            frames: 1,
            sha256: reading.sha256,
            brightness: reading.brightness,
            outliers: reading.outliers,
            pixels_base64: None,
        }
    }

    /// What the region read.
    pub fn reading(&self) -> Reading {
        Reading {
            sha256: self.sha256.clone(),
            brightness: self.brightness.clone(),
            outliers: self.outliers,
        }
    }

    fn set_reading(&mut self, reading: Reading) {
        self.sha256 = reading.sha256;
        self.brightness = reading.brightness;
        self.outliers = reading.outliers;
    }
}

/// What an `expect_region` step showed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RegionSeen {
    pub method: Method,
    /// The step that pressed its key.
    pub key_step: Option<usize>,
    /// The digest or the cells that the step expects.
    pub expected: String,
    /// What the match read, or else the last look after the baseline.
    pub found: Option<String>,
    pub outliers: Option<u64>,
    /// The last frame before the match that the step looked at.
    pub before: Option<FrameSeen>,
    /// The first frame after the baseline that matched.
    #[serde(rename = "match")]
    pub matched: Option<FrameSeen>,
    pub latency: Option<Latency>,
}

impl RegionSeen {
    /// Whether no frame is missing between the match and the one before it.
    fn follows(&self) -> bool {
        let frames = self.before.zip(self.matched);
        frames
            .is_some_and(|(before, matched)| before.sequence.saturating_add(1) == matched.sequence)
    }
}

/// The bounds of the time from the taking of a key to its picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Latency {
    pub min_ns: i64,
    pub max_ns: i64,
}

/// The record that the rules of the display read: the plan, the parameters,
/// and the events and the display of a cold boot.
#[derive(Clone, Copy, Debug)]
pub struct Shown<'a> {
    pub entry: &'a Entry,
    pub pictures: &'a [Picture],
    pub parameters: &'a Parameters,
    pub events: &'a [Event],
    pub display: Option<&'a Display>,
}

impl<'a> Shown<'a> {
    /// The `expect_region` step `step`, and how many pixels its region has.
    fn expected(&self, step: usize) -> Option<(&'a RegionStep, u64)> {
        let expect = self.entry.steps().get(step)?.expect_region()?;
        let region = region_of(self.entry, expect)?;
        Some((expect, u64::from(region.width) * u64::from(region.height)))
    }

    /// When `step` started to wait for its region.
    fn started(&self, step: usize) -> Option<u64> {
        self.events.iter().find_map(|event| match event.event {
            EventKind::AwaitRegion { step: started } if started == step => Some(event.at_ns),
            _ => None,
        })
    }

    /// When the key that `step` presses was sent, and when the board took it,
    /// if it did in time.
    fn pressed(&self, step: usize) -> Option<(u64, Option<u64>)> {
        let inject = self.entry.steps().get(step)?.inject()?;
        self.events.iter().find_map(|event| match event.event {
            EventKind::Inject {
                step: pressing,
                action: KeyAction::Press,
                ..
            } if pressing == step => Some((event.at_ns, taken_in_time(event, inject))),
            _ => None,
        })
    }

    /// When the board took the key that `step` presses.
    fn taken(&self, step: usize) -> Option<u64> {
        self.pressed(step)?.1
    }

    /// When the time of `step`, which waits for its region, is over, once it
    /// has started.
    fn limit(&self, step: usize) -> Option<u64> {
        let (expect, _) = self.expected(step)?;
        Some(self.started(step)?.saturating_add(nanos(expect.timeout_ms)))
    }

    /// After which time no step looks at a frame: the boot timeout or, when it
    /// came first, the end of the cold boot.
    fn over(&self) -> Option<u64> {
        let mut events = self.events.iter();
        let end = events.find(|event| matches!(event.event, EventKind::End { .. }));
        let timeout = power::boot_timeout(self.entry, self.events);
        end.map(|end| end.at_ns).into_iter().chain(timeout).min()
    }

    /// Whether the region of `step` matched in `look`.
    fn matches(&self, step: usize, look: &Look) -> bool {
        self.expected(step)
            .is_some_and(|(expect, pixels)| expect.comparison.matches(&look.reading(), pixels))
    }

    /// Whether `step` with this `baseline` fails at once: it has a key, and no
    /// baseline or one that matched.
    fn fails_at_once(&self, step: usize, baseline: Option<&Look>) -> bool {
        key_of(self.entry.steps(), step).is_some()
            && baseline.is_none_or(|look| self.matches(step, look))
    }

    /// The looks that `step` can have taken: its baseline, which came by the
    /// time its key was sent, and, unless it failed at once, those all of
    /// whose frames came from then on or, without a key, from its start on,
    /// until its time, or that of the cold boot, was over.
    fn looks(&self, step: usize) -> (Option<&'a Look>, Vec<&'a Look>) {
        let key = key_of(self.entry.steps(), step);
        let from = match key {
            Some(key) => self.pressed(key).map(|(sent, _)| sent),
            None => self.started(step),
        };
        let Some(from) = from else {
            return (None, Vec::new());
        };
        let ends = self.limit(step).into_iter().chain(self.over());
        let until = ends.min().unwrap_or(u64::MAX);
        let looks = self.display.map_or(&[][..], |display| &display.looks);
        let own = looks.iter().filter(|look| look.step == step);
        let (baseline, after): (Vec<_>, Vec<_>) = own.partition(|look| look.baseline);
        let baseline = baseline.first().copied();
        let baseline = baseline.filter(|look| look.last.at_ns <= from);
        let looked = !self.fails_at_once(step, baseline);
        let after = after.into_iter();
        let after =
            after.filter(|look| looked && from <= look.first.at_ns && look.last.at_ns <= until);
        (baseline, after.collect())
    }

    /// What `step` showed; `None` when it is no `expect_region` step or did
    /// not start.
    pub fn region(&self, step: usize) -> Option<RegionSeen> {
        self.started(step)?;
        let comparison = &self.expected(step)?.0.comparison;
        let (baseline, after) = self.looks(step);
        let at = after.iter().position(|look| self.matches(step, look));
        let before = at.and_then(|at| match at {
            0 => baseline,
            at => Some(after[at - 1]),
        });
        let found = at.map_or(after.last(), |at| after.get(at)).copied();
        let text = |look: &Look| match &look.brightness {
            Some(brightness) => brightness.cells(),
            None => look.sha256.to_string(),
        };
        let key_step = key_of(self.entry.steps(), step);
        let (before, matched) = (before.map(|look| look.last), at.map(|at| after[at].first));
        Some(RegionSeen {
            method: comparison.name(),
            key_step,
            expected: match comparison {
                Comparison::Exact { sha256 } => sha256.to_string(),
                Comparison::Pattern { cells, .. } => cells.clone(),
                Comparison::Tolerance { picture, .. } => {
                    let mut pictures = self.pictures.iter();
                    let picture = pictures.find(|known| &known.name == picture)?;
                    picture.sha256.to_string()
                }
            },
            found: found.map(text),
            outliers: found.and_then(|look| look.outliers),
            before,
            matched,
            latency: self.latency(key_step, before, matched),
        })
    }

    /// The bounds of the time from the taking of the key of `key_step` to a
    /// picture that came after the frame `before` and by `matched`; `None`
    /// when a part of it is not known.
    fn latency(
        &self,
        key_step: Option<usize>,
        before: Option<FrameSeen>,
        matched: Option<FrameSeen>,
    ) -> Option<Latency> {
        let capture = self.parameters.capture.as_ref()?;
        let [least, most] = [capture.latency_min_ns?, capture.latency_max_ns?].map(i128::from);
        let error = i128::from(self.parameters.input.as_ref()?.taken_error_ns);
        let taken = i128::from(self.taken(key_step?)?);
        let bound =
            |ns: i128| i64::try_from(ns).unwrap_or(if ns < 0 { i64::MIN } else { i64::MAX });
        Some(Latency {
            min_ns: bound(i128::from(before?.at_ns) - most - taken),
            max_ns: bound(i128::from(matched?.at_ns) - least - (taken - error)),
        })
    }

    /// Why `step` does not pass the rule `step.region`, or `None` when it
    /// passes. Frames that are missing just before the match are a fault of
    /// the bench, unless the frame before them left the board after it took
    /// the key, or it did not take the key, which `step.taken` judges.
    pub fn region_failure(&self, step: usize) -> Option<Unmet> {
        let failure = |text: &str| Some(Unmet::failed(text));
        let Some(seen) = self.region(step) else {
            return failure("it did not start");
        };
        let (baseline, _) = self.looks(step);
        if self.fails_at_once(step, baseline) {
            return failure(match baseline {
                None => "no frame came before its key was sent",
                Some(_) => "its region matched before its key was sent",
            });
        }
        let Some(matched) = seen.matched else {
            return failure("its region did not match in time");
        };
        let key_step = seen.key_step?;
        if self.lost_before_match(&seen) {
            return failure("the signal was lost just before the frame that matched");
        }
        let capture = self.parameters.capture.as_ref();
        let measured = capture.is_some_and(|capture| capture.latency_min_ns.is_some());
        let early = match (seen.latency, self.taken(key_step)) {
            (Some(latency), _) => latency.max_ns < 0,
            // No frame arrives before it left the board.
            (None, Some(taken)) if !measured => {
                let input = self.parameters.input.as_ref();
                let error = input.map_or(0, |input| input.taken_error_ns);
                matched.at_ns < taken.saturating_sub(error)
            }
            _ => false,
        };
        if early {
            return failure("its picture left the board before the key was taken");
        }
        let after_key = seen.latency.is_some_and(|latency| latency.min_ns >= 0);
        let known = after_key || self.taken(key_step).is_none() || seen.follows();
        (!known).then(|| Unmet::faulted("frames are missing just before the one that matched"))
    }

    /// What became of `step` by `now`: a frame matched, it failed at once or
    /// its time is over. `None` while that is not known.
    pub fn outcome(&self, step: usize, now: u64) -> Option<Outcome> {
        let started = self.started(step)?;
        let matched = self.region(step)?.matched;
        let at_ns = match matched {
            Some(frame) => frame.at_ns.max(started),
            None if self.fails_at_once(step, self.looks(step).0) => started,
            None => self.limit(step)?,
        };
        let failed = matched.is_none() || self.region_failure(step).is_some();
        (at_ns <= now).then_some(Outcome { at_ns, failed })
    }

    /// Why `step` does not pass the rule `step.latency`, or `None` when it
    /// passes or has no limit. When only frames that are missing just before
    /// the match can be why it may have come too late, that is a fault of the
    /// bench, unless the signal was lost there.
    pub fn latency_failure(&self, step: usize) -> Option<Unmet> {
        let (expect, _) = self.expected(step)?;
        let limit = i64::try_from(expect.max_latency_ns?).unwrap_or(i64::MAX);
        let latency = |seen: RegionSeen| Some((seen.latency?, seen));
        let Some((Latency { min_ns, max_ns }, seen)) = self.region(step).and_then(latency) else {
            return Some(Unmet::failed("no latency could be worked out"));
        };
        if max_ns <= limit {
            return None;
        }
        let above = format!("at most {max_ns} ns, above {limit} ns");
        if min_ns > limit {
            return Some(Unmet::failed(above));
        }
        let within = format!("{above}, though at least one that the limit allows");
        Some(match seen.follows() || self.lost_before_match(&seen) {
            true => Unmet::failed(within),
            false => Unmet::faulted(format!(
                "{within}; frames are missing just before the match"
            )),
        })
    }

    /// Whether the signal was lost between the match and the frame before it.
    /// Of the states at the time of the one before, only the last can have come
    /// after it, and a loss at the time of the match came after the match. A
    /// loss before both is none between them, also while no state after it says
    /// that the signal is back: the frames came all the same.
    fn lost_before_match(&self, seen: &RegionSeen) -> bool {
        let Some((before, matched)) = seen.before.zip(seen.matched) else {
            return false;
        };
        let lost = |(_, state): (u64, SignalSeen)| state == SignalSeen::Lost;
        let with = |(at, _): &(u64, SignalSeen)| *at == before.at_ns && *at < matched.at_ns;
        let after = |(at, _): &(u64, SignalSeen)| before.at_ns < *at && *at < matched.at_ns;
        let with_before = self.signals().filter(with).last();
        with_before.is_some_and(lost) || self.signals().filter(after).any(lost)
    }

    /// Why no frame of the board came for a step that waited for one, the
    /// rule `display.no_signal`, or `None` when it passes. A signal that was
    /// never locked is a failure of the board only when it was `locked_before`,
    /// in an earlier cold boot of the run, and the capture device gave a state
    /// of it in this one that was not still unknown when such a step stopped
    /// looking.
    pub fn no_signal(&self, locked_before: bool) -> Option<Unmet> {
        let unmatched = |step: &usize| {
            let seen = self.region(*step);
            seen.is_some_and(|seen| seen.matched.is_none())
        };
        let steps = 0..self.entry.steps().len();
        let steps: Vec<_> = steps.filter(unmatched).collect();
        if steps.is_empty() {
            return None;
        }
        let silent = |step: &usize| {
            let until = self.looked_until(*step);
            until.and_then(|until| self.state(until)) == Some(SignalSeen::Unknown)
        };
        if steps.iter().any(silent) {
            return Some(Unmet::faulted("the capture device gave no picture"));
        }
        if !was_locked(self.events) {
            let said = self.signals().next().is_some();
            return Some(match locked_before && said {
                true => {
                    Unmet::failed("the signal was never locked, but was in an earlier cold boot")
                }
                false => Unmet::faulted("the signal was never locked"),
            });
        }
        let stalled = steps.into_iter().any(|step| self.stalled(step));
        stalled.then(|| Unmet::faulted("no frame came though the signal was locked"))
    }

    /// The states of the signal, each from its time on.
    fn signals(&self) -> impl Iterator<Item = (u64, SignalSeen)> + 'a {
        signals(self.events)
    }

    /// The state of the signal at the time `at`, once there is one.
    fn state(&self, at: u64) -> Option<SignalSeen> {
        let states = self.signals().take_while(|(from, _)| *from <= at);
        states.last().map(|(_, state)| state)
    }

    /// When `step`, which started and has no match, stopped looking: when its
    /// time, or that of the cold boot, was over. One that failed at once did not
    /// wait: what counts for it is what came until its key was sent.
    fn looked_until(&self, step: usize) -> Option<u64> {
        if self.fails_at_once(step, self.looks(step).0) {
            let key = key_of(self.entry.steps(), step)?;
            return Some(self.pressed(key)?.0);
        }
        let limit = self.limit(step)?;
        Some(self.over().map_or(limit, |over| over.min(limit)))
    }

    /// Whether the capture device stalled while `step`, which has no match,
    /// waited: no frame arrived in the ten frame periods before the end of its
    /// wait, though the signal was locked. A step without a key looks at no
    /// frame before its start, so of a shorter wait that its timeout ended all
    /// counts, from two periods on; so does the time since the key was sent
    /// when no frame arrived in it. For a step that failed at once, which did
    /// not wait, the ten periods before its key was sent count.
    fn stalled(&self, step: usize) -> bool {
        let (Some(started), Some(limit), Some(capture), Some(end)) = (
            self.started(step),
            self.limit(step),
            &self.parameters.capture,
            self.looked_until(step),
        ) else {
            return false;
        };
        let period = capture.frame_period_ns;
        let periods = period.saturating_mul(STALLED_PERIODS);
        let (baseline, after) = self.looks(step);
        let key = key_of(self.entry.steps(), step);
        let shown = |from: u64| {
            let lasted = end.saturating_sub(from) >= period.saturating_mul(SHOWN_PERIODS);
            end == limit && lasted
        };
        let sent = key.and_then(|key| Some(self.pressed(key)?.0));
        let blind = |sent: u64| after.is_empty() && shown(sent) && self.locked(sent, end);
        if sent.is_some_and(blind) {
            return true;
        }
        let from = if key.is_some() || end.saturating_sub(started) >= periods {
            end.checked_sub(periods)
        } else {
            shown(started).then_some(started)
        };
        let last = after.last().copied().or(baseline);
        from.is_some_and(|from| {
            last.is_none_or(|look| look.last.at_ns < from) && self.locked(from, end)
        })
    }

    /// Whether the signal was locked all through the time `from` to `to`.
    fn locked(&self, from: u64, to: u64) -> bool {
        let mut later = self.signals().filter(|(at, _)| *at > from && *at <= to);
        self.state(from) == Some(SignalSeen::Locked)
            && later.all(|(_, state)| state == SignalSeen::Locked)
    }

    /// Whether the last look of `step` holds its pixels when they are not
    /// those of the picture: it matched with a tolerance, or `step.region`
    /// does not pass. The region of no more than [`MAX_PICTURE_PIXELS`].
    pub fn holds_pixels(&self, step: usize) -> bool {
        let Some((expect, pixels)) = self.expected(step) else {
            return false;
        };
        let tolerance = matches!(expect.comparison, Comparison::Tolerance { .. });
        pixels <= MAX_PICTURE_PIXELS && (tolerance || self.region_failure(step).is_some())
    }
}

/// The states of the signal in `events`, each from its time on.
fn signals(events: &[Event]) -> impl Iterator<Item = (u64, SignalSeen)> + '_ {
    events.iter().filter_map(|event| match event.event {
        EventKind::DisplaySignal { state } => Some((event.at_ns, state)),
        _ => None,
    })
}

/// Whether the signal of the display was locked at any time in `events`, those
/// of a cold boot.
pub fn was_locked(events: &[Event]) -> bool {
    signals(events).any(|(_, state)| state == SignalSeen::Locked)
}

/// The region that `expect` names in `entry`.
pub(crate) fn region_of<'a>(entry: &'a Entry, expect: &RegionStep) -> Option<&'a Region> {
    let mut regions = entry.regions.iter();
    regions.find(|region| region.name == expect.region)
}

/// Looks at the frames of a cold boot as they arrive, for the steps that wait
/// for a region.
pub struct Watcher<'a> {
    entry: &'a Entry,
    capture: &'a CaptureParameters,
    /// The pixels of the pictures of the plan, by their names.
    pictures: &'a BTreeMap<String, Vec<u8>>,
    frames: u64,
    lost: u64,
    /// The newest frame and its bytes.
    newest: Option<(FrameSeen, Vec<u8>)>,
    /// Whether the signal was lost since that frame.
    broken: bool,
    watches: BTreeMap<usize, Watch>,
    /// The looks taken, and the bytes that their pixels may need.
    taken: usize,
    held: usize,
    full: bool,
}

/// What a step looked at so far.
struct Watch {
    looks: Vec<Look>,
    /// What the newest frame that the step looked at read, and its bytes.
    newest: Option<(Reading, Vec<u8>)>,
    /// Whether it looks at the next frame: nothing matched yet, and it did
    /// not fail at once.
    open: bool,
    /// When the step began to look: when its key was sent or, without one, when
    /// it started.
    from: u64,
    /// When the step stops to look, once it has started.
    until: Option<u64>,
    /// Whether the signal was lost since the last look.
    broken: bool,
    /// The bytes that it may need for pixels, 0 once its pixels are settled.
    reserved: usize,
    settled: bool,
}

impl<'a> Watcher<'a> {
    /// A watcher at the start of a cold boot of `entry`, with the pixels of
    /// the pictures of its plan.
    pub fn new(
        entry: &'a Entry,
        capture: &'a CaptureParameters,
        pictures: &'a BTreeMap<String, Vec<u8>>,
    ) -> Self {
        Self {
            entry,
            capture,
            pictures,
            frames: 0,
            lost: 0,
            newest: None,
            broken: false,
            watches: BTreeMap::new(),
            taken: 0,
            held: 0,
            full: false,
        }
    }

    /// Whether a look did not fit, which ends the cold boot.
    pub fn is_full(&self) -> bool {
        self.full
    }

    /// Takes the frame `sequence` of the board, which arrived at `at_ns`. The
    /// caller gives the frames in the order in which they arrived, and none
    /// that arrived after the end of the cold boot; nothing here checks that.
    pub fn frame(&mut self, sequence: u64, at_ns: u64, bytes: Vec<u8>) {
        let frame = FrameSeen { sequence, at_ns };
        if let Some((last, _)) = &self.newest
            && !self.broken
        {
            let missing = sequence.saturating_sub(last.sequence.saturating_add(1));
            self.lost = self.lost.saturating_add(missing);
        }
        self.frames += 1;
        self.broken = false;
        let open = |watch: &Watch| {
            let looks = watch.from <= at_ns && watch.until.is_none_or(|until| at_ns <= until);
            watch.open && looks
        };
        let steps = self.watches.iter().filter(|(_, watch)| open(watch));
        for step in steps.map(|(step, _)| *step).collect::<Vec<_>>() {
            self.look(step, frame, &bytes, false);
        }
        self.renew_baselines(frame, &bytes);
        self.newest = Some((frame, bytes));
    }

    /// Takes `frame` as the baseline of each step whose key was not sent before
    /// it arrived, when the capture device gave it only then. Frames come in the
    /// order in which they arrived, so the step has looked at none that arrived
    /// later.
    fn renew_baselines(&mut self, frame: FrameSeen, bytes: &[u8]) {
        if self.full {
            return;
        }
        let steps = self.entry.steps();
        let late = |(step, watch): &(&usize, &mut Watch)| {
            frame.at_ns <= watch.from && !watch.settled && key_of(steps, **step).is_some()
        };
        let late = self.watches.iter_mut().filter(late);
        let mut renewed = Vec::new();
        for (step, watch) in late {
            self.taken -= watch.looks.len();
            watch.looks.clear();
            watch.open = true;
            renewed.push(*step);
        }
        for step in renewed {
            self.look(step, frame, bytes, true);
        }
    }

    /// Notes that the signal was lost: no stretch goes on after it.
    pub fn signal_lost(&mut self) {
        self.broken = true;
        for watch in self.watches.values_mut() {
            watch.broken = true;
        }
    }

    /// Notes that the report of the key that `step` presses was sent at
    /// `at_ns`: every step that waits for its picture takes the newest frame as
    /// its baseline and looks at the frames that arrive from then on.
    pub fn key_sent(&mut self, step: usize, at_ns: u64) {
        let steps = self.entry.steps();
        let answers = (step..steps.len()).filter(|index| key_of(steps, *index) == Some(step));
        for index in answers {
            self.watch(index, at_ns);
            // The frame is put back: it is the baseline of other steps too.
            match self.newest.take() {
                Some((frame, bytes)) => {
                    self.look(index, frame, &bytes, true);
                    self.newest = Some((frame, bytes));
                }
                None => self.close(index),
            }
        }
    }

    /// Starts `step`, which waits from `at_ns` until its timeout.
    pub fn start(&mut self, step: usize, at_ns: u64) {
        let steps = self.entry.steps();
        if !self.watches.contains_key(&step) {
            let has_key = key_of(steps, step).is_some();
            self.watch(step, if has_key { 0 } else { at_ns });
            // Its key was never sent, so it has no baseline.
            if has_key {
                self.close(step);
            }
        }
        let expect = steps.get(step).and_then(|step| step.expect_region());
        if let (Some(expect), Some(watch)) = (expect, self.watches.get_mut(&step)) {
            watch.until = Some(at_ns.saturating_add(nanos(expect.timeout_ms)));
        }
    }

    /// What became of `step` by `now`, from the `events` so far, as
    /// [`Shown::outcome`] gives it.
    pub fn outcome(
        &self,
        step: usize,
        now: u64,
        plan: &[Picture],
        parameters: &Parameters,
        events: &[Event],
    ) -> Option<Outcome> {
        let display = Display {
            looks: self.watches.get(&step)?.record(),
            ..Display::default()
        };
        let shown = Shown {
            entry: self.entry,
            pictures: plan,
            parameters,
            events,
            display: Some(&display),
        };
        shown.outcome(step, now)
    }

    /// Settles whether the pixels of `step`, which is done, are recorded,
    /// from the `events` so far; its other looks need none.
    pub fn settle(
        &mut self,
        step: usize,
        plan: &[Picture],
        parameters: &Parameters,
        events: &[Event],
    ) {
        let display = Display {
            looks: self
                .watches
                .get(&step)
                .map(Watch::record)
                .unwrap_or_default(),
            ..Display::default()
        };
        let shown = Shown {
            entry: self.entry,
            pictures: plan,
            parameters,
            events,
            display: Some(&display),
        };
        let holds = shown.holds_pixels(step);
        let failed = shown.region_failure(step).is_some();
        let picture = self.picture(step);
        let Some(watch) = self.watches.get_mut(&step).filter(|watch| !watch.settled) else {
            return;
        };
        watch.looks = display.looks;
        watch.settled = true;
        // No frame after this one is looked at.
        watch.open = false;
        self.held -= std::mem::take(&mut watch.reserved);
        let bytes = watch.newest.take().map(|(_, bytes)| bytes);
        let kept = bytes.filter(|bytes| holds && (failed || Some(&bytes[..]) != picture));
        if let (Some(bytes), Some(look)) = (kept, watch.looks.last_mut()) {
            self.held += bytes.len();
            look.pixels_base64 = Some(Base64(bytes));
        }
    }

    /// Ends the cold boot, whose events are `events`, and gives what the
    /// display showed.
    pub fn finish(
        mut self,
        plan: &[Picture],
        parameters: &Parameters,
        events: &[Event],
    ) -> Display {
        for step in self.watches.keys().copied().collect::<Vec<_>>() {
            self.settle(step, plan, parameters, events);
        }
        let looks = self.watches.into_values().flat_map(|watch| watch.looks);
        Display {
            frames: self.frames,
            lost: self.lost,
            looks: looks.collect(),
        }
    }

    /// Begins to look for `step` at the frames that arrive from `from` on. The
    /// bytes that its last look may have to hold are reserved, so that they fit
    /// whatever comes.
    fn watch(&mut self, step: usize, from: u64) {
        let expect = self
            .entry
            .steps()
            .get(step)
            .and_then(|step| step.expect_region());
        let region = expect.and_then(|expect| region_of(self.entry, expect));
        let pixels = region.map_or(0, |region| {
            u64::from(region.width) * u64::from(region.height)
        });
        let channels = if self.capture.format.is_rgb() { 3 } else { 1 };
        let reserved = match usize::try_from(pixels) {
            Ok(count) if pixels <= MAX_PICTURE_PIXELS => count * channels,
            _ => 0,
        };
        let mut watch = Watch {
            looks: Vec::new(),
            newest: None,
            open: true,
            from,
            until: None,
            broken: false,
            reserved,
            settled: false,
        };
        if self.held + reserved > MAX_LOOK_BYTES {
            (self.full, watch.open, watch.reserved) = (true, false, 0);
        }
        self.held += watch.reserved;
        self.watches.insert(step, watch);
    }

    /// Stops to look for `step`.
    fn close(&mut self, step: usize) {
        if let Some(watch) = self.watches.get_mut(&step) {
            watch.open = false;
        }
    }

    /// The pixels of the picture that `step` compares its region with.
    fn picture(&self, step: usize) -> Option<&'a [u8]> {
        let expect = self.entry.steps().get(step)?.expect_region()?;
        let picture = expect.comparison.picture()?;
        self.pictures.get(picture).map(|pixels| &pixels[..])
    }

    /// Looks at the region of `step` in `frame`, whose bytes are `bytes`, as
    /// its baseline or as a frame after it.
    fn look(&mut self, step: usize, frame: FrameSeen, bytes: &[u8], baseline: bool) {
        let entry = self.entry;
        let expect = entry
            .steps()
            .get(step)
            .and_then(|step| step.expect_region());
        let region = expect.and_then(|expect| region_of(entry, expect));
        let picture = self.picture(step);
        let (Some(expect), Some(region), Some(watch)) =
            (expect, region, self.watches.get_mut(&step))
        else {
            return;
        };
        if !watch.open {
            return;
        }
        let area = [region.x, region.y, region.width, region.height];
        let Some(bytes) = cut(bytes, self.capture.width, self.capture.format, area) else {
            return;
        };
        let comparison = &expect.comparison;
        let pixels = u64::from(region.width) * u64::from(region.height);
        let reading = comparison.read(&bytes, region.width, region.height, picture);
        let matched = comparison.matches(&reading, pixels);
        let last = watch
            .looks
            .last_mut()
            .filter(|look| !look.baseline && !watch.broken);
        match last {
            Some(last) if comparison.alike(&last.reading(), &reading, pixels) => {
                last.last = frame;
                last.frames += 1;
            }
            _ if self.taken == MAX_LOOKS => {
                (self.full, watch.open) = (true, false);
                return;
            }
            _ => {
                watch
                    .looks
                    .push(Look::new(step, baseline, frame, reading.clone()));
                self.taken += 1;
            }
        }
        watch.broken = false;
        watch.newest = Some((reading, bytes));
        watch.open = !matched;
    }
}

impl Watch {
    /// Its looks as they are recorded: the last one of a step without a
    /// match has what its last frame read.
    fn record(&self) -> Vec<Look> {
        let mut looks = self.looks.clone();
        if let (Some(last), Some((reading, _))) = (looks.last_mut(), &self.newest) {
            last.set_reading(reading.clone());
        }
        looks
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::instance::Instance;
    use crate::plan::RunPlan;

    const INSTANCE: &str = include_str!("../../kyto-bench/tests/data/version-2/instance.toml");
    const PLAN: &str = include_str!("../../kyto-bench/tests/data/version-2/run-plan.toml");

    /// The baselines of steps 3 and 6, whose key is that of step 2.
    #[test]
    fn a_baseline_that_is_read_late_counts_once_and_not_for_a_step_that_is_done() {
        let (plan, instance) = (
            RunPlan::parse(PLAN).unwrap(),
            Instance::parse(INSTANCE).unwrap(),
        );
        let parameters = instance.parameters();
        let capture = parameters.capture.as_ref().unwrap();
        let pictures = BTreeMap::from([("field-one".to_string(), vec![203; 3 * 400 * 48])]);
        let frame = || vec![60; 3 * 640 * 480];
        let mut watcher = Watcher::new(&plan.entries[0], capture, &pictures);
        let seen = |watcher: &Watcher<'_>| {
            let baselines = [3, 6].map(|step| watcher.watches[&step].looks[0].first.sequence);
            (baselines, watcher.taken)
        };
        watcher.frame(1, 1, frame());
        watcher.key_sent(2, 10);
        assert_eq!(seen(&watcher), ([1, 1], 2));
        watcher.frame(2, 5, frame());
        assert_eq!(seen(&watcher), ([2, 2], 2));
        watcher.settle(3, &plan.pictures, parameters, &[]);
        watcher.frame(3, 7, frame());
        assert_eq!(seen(&watcher), ([2, 3], 2));
        // One that arrived just when the key was sent did before the board
        // could take it; the next one is no baseline.
        watcher.frame(4, 10, frame());
        assert_eq!(seen(&watcher), ([2, 4], 2));
        watcher.frame(5, 11, frame());
        assert_eq!(seen(&watcher), ([2, 4], 3));
    }
}
