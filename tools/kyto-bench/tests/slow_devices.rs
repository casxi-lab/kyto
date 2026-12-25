//! Runs of plans of version 2 on devices that work but now and then take
//! long, up to the second that the interfaces allow. Each case draws a plan,
//! what the board does and when, and which calls of which devices take long.
//! What the board really did is kept beside the run, and what the receipt
//! says is held against it:
//!
//! - a board that did not do what a step waits for does not pass that step,
//!   whatever it wrote or showed by itself before the step began;
//! - a board that did all of it in good time does not fail, but for the two
//!   cases that [`Case::excused`] gives;
//! - no step begins after the boot timeout, and what a step counts came in its
//!   own time.
//!
//! The constant [`SEED`] and the index of a case make it, with a SplitMix64
//! generator, so every run makes the same cases; one that fails is named on
//! standard error. Every time is one of the simulated bench clock; nothing
//! sleeps or reads the system clock.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, VecDeque};
use std::fs;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use kyto_bench::device::{
    Answer, CaptureCapabilities, Captured, Clock, Console, DeviceError, DisplayCapture, Frame, Key,
    KeyInjector, LinkSaid, Loading, Measurement, Nanos, PowerConfirm, PowerState, PowerSwitch,
    Quantity, Received, Report, Sample, SignalControl, SupplyMeter, UsbLoader, UsbState, Word,
};
use kyto_bench::env::{self, Bench, Env};
use kyto_bench::inputs::Inputs;
use kyto_bench::run;
use kyto_bench::sim::{Picture, Script, SimCapture, SimWorld};
use kyto_bench_core::board::{Board, Level};
use kyto_bench_core::digest::Sha256;
use kyto_bench_core::inputs;
use kyto_bench_core::instance::Instance;
use kyto_bench_core::names::GenerationName;
use kyto_bench_core::plan::RunPlan;
use kyto_bench_core::receipt::{
    ColdBootRecord, EndReason, Event, EventKind, Outcome, Receipt, Taken, Verdict,
};
use kyto_bench_core::rejudge::rejudge;

const BOARD: &str = include_str!("data/version-2/board.toml");
const INSTANCE: &str = include_str!("data/version-2/instance.toml");

const SEED: u64 = 0x6b79_746f_2d73_6c6f;

/// The number of cases.
const CASES: u64 = 1_000;

const MS: u64 = 1_000_000;

/// The time between two frames, and the size of one.
const PERIOD: u64 = 16_666_666;
const WIDTH: usize = 32;
const HEIGHT: usize = 24;

/// The brightness of the display before anything, while it shows the first
/// picture, and once it shows what the key does.
const DARK: u8 = 30;
const LOGO: u8 = 90;
const NEW: u8 = 200;

/// The key that changes the display.
const ONE: u16 = 0x1E;

/// How long the word that the board took a report needs to reach the host.
const WORD: u64 = MS;

/// How long before a send begins the run can have read the console last. What
/// the board writes in between counts as written after it.
const UNREAD: u64 = 4 * MS;

const PAYLOAD: &[u8] = b"a device tree";
const ANSWER: &str = "STATS seq=1\r\n";
const RECORD: &str = "record begins\r\nrecord ends\r\n";

/// A SplitMix64 generator.
struct Rng(u64);

impl Rng {
    /// The generator of case `index`.
    fn case(index: u64) -> Self {
        let mut rng = Self(SEED);
        rng.0 = rng.next() ^ index;
        rng
    }

    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// A number in `range`, which is not empty.
    fn within(&mut self, range: Range<u64>) -> u64 {
        range.start + self.next() % (range.end - range.start)
    }

    /// Whether an event of `percent` in a hundred happens.
    fn chance(&mut self, percent: u64) -> bool {
        self.next() % 100 < percent
    }

    /// Something of `percent` in a hundred, a time in `range`, whole
    /// milliseconds and some more.
    fn time(&mut self, percent: u64, range: Range<u64>) -> Option<u64> {
        let (happens, at) = (self.chance(percent), self.within(range));
        let more = self.within(0..MS);
        happens.then_some(at * MS + more)
    }
}

/// Names a case while the panic of its failure unwinds.
struct Named(u64);

impl Drop for Named {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!("case {} of the seed {SEED:#018x} failed", self.0);
        }
    }
}

/// A kind of call that can take long.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Call {
    Wait,
    Confirm,
    Signal,
    Load,
    Receive,
    Send,
    Link,
    Linked,
    Report,
    Taken,
    Capture,
    Sample,
}

const CALLS: [Call; 12] = [
    Call::Wait,
    Call::Confirm,
    Call::Signal,
    Call::Load,
    Call::Receive,
    Call::Send,
    Call::Link,
    Call::Linked,
    Call::Report,
    Call::Taken,
    Call::Capture,
    Call::Sample,
];

/// The first call of a kind from a time after the power on takes this much
/// longer: before its device does anything, and after it did. The board can do
/// something by itself meanwhile, this long after the call began.
#[derive(Clone, Debug)]
struct Spell {
    call: Call,
    from: u64,
    before: u64,
    after: u64,
    own: Option<(u64, Own)>,
}

/// What the board does by itself.
#[derive(Clone, Debug)]
enum Own {
    /// It writes the line of an answer, whose second part comes this much later.
    Answer(u64),
    /// It writes a record.
    Record,
    /// It shows [`LOGO`] or [`NEW`] for this long.
    Logo(u64),
    New(u64),
}

/// A step of a plan, each with the time that it gives the board.
#[derive(Clone, Copy, Debug)]
enum Step {
    /// Sends a text and waits for the answer.
    Send(u64),
    /// Waits for [`LOGO`], without a key.
    Logo(u64),
    /// Presses [`ONE`], waits for [`NEW`], and releases it.
    Press(u64),
    New(u64),
    Release(u64),
    /// Holds another key.
    Hold(u64),
}

impl Step {
    fn limit(self) -> u64 {
        match self {
            Self::Send(limit) | Self::Logo(limit) | Self::New(limit) => limit,
            Self::Press(within) | Self::Release(within) | Self::Hold(within) => within,
        }
    }
}

/// What the board does. Times are from the power on, durations from what it
/// answers; `None` is never.
#[derive(Clone, Debug)]
struct Behaviour {
    ready: u64,
    /// When it answers a text, takes a key, draws what the key does, and writes
    /// the record that it is asked for.
    answers: Option<u64>,
    takes: Option<u64>,
    draws: Option<u64>,
    records: Option<u64>,
    /// What it does by itself, and when.
    own: Vec<(u64, Own)>,
    /// How long a picture takes from the board to the host.
    latency: u64,
}

#[derive(Clone, Debug)]
struct Case {
    /// Whether the board does all in good time and nothing by itself that a
    /// step could take for something else.
    good: bool,
    steps: Vec<Step>,
    /// The time from one step to the next.
    wait: u64,
    boot_timeout: u64,
    log_timeout: Option<u64>,
    goes_on: bool,
    period: u64,
    board: Behaviour,
    spells: Vec<Spell>,
    /// For each time that the run hears of something that a step can wait for:
    /// how long that call still takes, and what is slow when the next step is
    /// due or, so much later, when its time is nearly over.
    nudges: Vec<Option<(u64, Spell)>>,
}

impl Case {
    fn new(rng: &mut Rng) -> Self {
        let good = rng.chance(40);
        let mut steps = Vec::new();
        for _ in 0..rng.within(1..4) {
            let limit = match good {
                true => rng.within(200..600) * MS,
                false => rng.within(20..500) * MS,
            };
            let within = rng.within(20..150) * MS;
            let pressed = steps.iter().any(|step| matches!(step, Step::Press(_)));
            match rng.within(0..10) {
                0..4 => steps.push(Step::Send(limit)),
                4..6 if !pressed => steps.push(Step::Logo(limit)),
                6..9 if !pressed => {
                    steps.extend([Step::Press(within), Step::New(limit), Step::Release(within)]);
                }
                _ => steps.push(Step::Hold(within)),
            }
        }
        let presses = |step: &Step| matches!(step, Step::Press(_) | Step::Hold(_));
        let log_timeout = (steps.iter().any(presses) && rng.chance(40))
            .then(|| rng.within(if good { 100..500 } else { 10..300 }) * MS);
        let ready = rng.within(150..400) * MS;
        let own = |rng: &mut Rng| match rng.within(0..8) {
            _ if good => Own::Answer(0),
            0..3 => Own::Answer(rng.time(20, 1..60).unwrap_or(0)),
            3 => Own::Record,
            4 | 5 => Own::Logo(rng.within(1..300) * MS),
            _ => Own::New(rng.within(1..300) * MS),
        };
        let mut board = Behaviour {
            ready,
            // For a good board half of the shortest time that a step gives it.
            answers: rng.time(if good { 100 } else { 30 }, 0..100),
            takes: rng.time(if good { 100 } else { 80 }, 0..if good { 9 } else { 160 }),
            draws: rng.time(if good { 100 } else { 40 }, 0..60),
            records: rng.time(if good { 100 } else { 40 }, 0..50),
            own: Vec::new(),
            latency: rng.within(20..38) * MS,
        };
        if good {
            board.own.push((MS, Own::Logo(u64::MAX / 2)));
        }
        for _ in 0..rng.within(0..4) {
            let at = ready.saturating_sub(100 * MS) + rng.within(0..500 * MS);
            board.own.push((at, own(rng)));
        }
        // One that begins shortly before `limit` goes on after it, and what the
        // board does by itself comes too late.
        let spell = |rng: &mut Rng, limit: Option<u64>| {
            let early = limit.map_or(0, |_| rng.within(0..20 * MS));
            let takes = match rng.within(0..5) {
                0 | 1 if limit.is_none() => rng.within(1..30 * MS),
                0..4 => rng.within(30 * MS..200 * MS),
                _ => rng.within(200 * MS..990 * MS),
            };
            let before = match rng.within(0..4) {
                0 => 0,
                1 => takes,
                _ => rng.within(0..takes),
            };
            // Between the end of a step and the start of the next one, the run
            // asks the meter and the capture device.
            let call = match rng.within(0..10) {
                0..4 => Call::Sample,
                4..8 => Call::Capture,
                _ => CALLS[rng.within(0..CALLS.len() as u64) as usize],
            };
            Spell {
                call,
                from: limit.map_or(0, |limit| limit - early),
                before,
                after: takes - before,
                own: rng.chance(75).then(|| (rng.within(early..takes), own(rng))),
            }
        };
        let boot_timeout = match good {
            true => 10_000 * MS,
            false => rng.within(300..3_000) * MS,
        };
        let spells = (0..rng.within(0..4)).map(|_| match rng.chance(30) {
            true => spell(rng, Some(boot_timeout)),
            false => Spell {
                from: rng.within(0..1_500 * MS),
                ..spell(rng, None)
            },
        });
        let spells = spells.collect();
        let nudges = (0..rng.within(0..8)).map(|_| {
            let still = rng.time(70, 0..60).unwrap_or(0);
            let limit = steps[rng.within(0..steps.len() as u64) as usize].limit();
            let limit = rng.chance(30).then_some(limit);
            rng.chance(80).then(|| (still, spell(rng, limit)))
        });
        let nudges = nudges.collect();
        Self {
            good,
            wait: if rng.chance(30) {
                rng.within(1..100)
            } else {
                0
            },
            boot_timeout,
            log_timeout,
            goes_on: rng.chance(50),
            period: if rng.chance(50) {
                10
            } else {
                rng.within(10..100)
            },
            board,
            spells,
            nudges,
            steps,
        }
    }

    /// The run plan of the case.
    fn plan(&self) -> String {
        let shows = |brightness: u8| Sha256::of(&[brightness; 3 * 16 * 8]);
        let (wait, steps) = (self.wait, self.steps.iter().enumerate());
        let steps = steps.map(|(index, step)| {
            let after = if index == 0 {
                "after = \"ready\", "
            } else {
                ""
            };
            let step = match step {
                Step::Send(limit) => {
                    let limit = limit / MS;
                    format!("send = \"?\\r\", expect = '^STATS seq=1$', timeout_ms = {limit}")
                }
                Step::Logo(limit) | Step::New(limit) => {
                    let (picture, since) = match step {
                        Step::Logo(_) => (shows(LOGO), ", since = \"none\""),
                        _ => (shows(NEW), ""),
                    };
                    let limit = limit / MS;
                    format!(
                        "expect_region = \"field\", method = \"exact\", sha256 = \"{picture}\", \
                         timeout_ms = {limit}{since}"
                    )
                }
                Step::Press(within) | Step::Release(within) => {
                    let inject = match step {
                        Step::Press(_) => "press",
                        _ => "release",
                    };
                    let within = within / MS;
                    format!("inject = \"{inject}\", usage = {ONE}, taken_within_ms = {within}")
                }
                Step::Hold(within) => {
                    let within = within / MS;
                    format!(
                        "inject = \"hold\", page = 12, usage = 547, hold_ms = 150, \
                         taken_within_ms = {within}"
                    )
                }
            };
            format!("  {{ {after}{step}, wait_ms = {wait} }},\n")
        });
        let steps: String = steps.collect();
        let looks = |step: &Step| matches!(step, Step::Logo(_) | Step::New(_));
        let regions = match self.steps.iter().any(looks) {
            true => "regions = [{ name = \"field\", x = 0, y = 8, width = 16, height = 8 }]\n",
            false => "",
        };
        let log = self.log_timeout.map(|limit| {
            let limit = limit / MS;
            format!(
                "system_log = {{ send = \"record\\r\", from = \"record\", to = \"record-end\", \
                 timeout_ms = {limit}, every_presses = 1 }}\n"
            )
        });
        let log = log.unwrap_or_default();
        let goes_on = if self.goes_on { "continue" } else { "end" };
        let (payload, period) = (Sha256::of(PAYLOAD), self.period);
        let boot_timeout = self.boot_timeout / MS;
        format!(
            "format = \"kyto-bench run plan\"\nformat_version = 2\nboard = \"synthetic-module\"\n\n\
             [[entries]]\nname = \"keys\"\npayload_dir = \"keys\"\n\
             payload = [{{ name = \"board-b.dtb\", sha256 = \"{payload}\" }}]\ncold_boots = 1\n\
             boot_timeout_ms = {boot_timeout}\nend = {{ marker = \"ready\" }}\n\
             boot_method = \"usb\"\nboard_state = {{ radio = \"high\" }}\n\
             after_failed_step = \"{goes_on}\"\nmarkers = [\n  \
             {{ name = \"ready\", line = '^ready$' }},\n  \
             {{ name = \"record\", line = '^record begins$' }},\n  \
             {{ name = \"record-end\", line = '^record ends$' }},\n]\n{regions}\
             steps = [\n{steps}]\n{log}\
             measure = [{{ meter = \"running\", period_ms = {period} }}]\n"
        )
    }

    /// Why the board of a good case can fail after all. Either the cold boot
    /// ended at the boot timeout, and the devices took so long that it came
    /// before the steps were done, which take `needed` on devices that never do.
    /// Or the run got no frame that showed the picture of `step` in its time,
    /// though there were some: the capture device had dropped them when the run
    /// came back to it.
    fn excused(&self, needed: u64, truth: &Truth, end: EndReason, step: Option<&Seen>) -> bool {
        let late = needed + truth.spent + 100 * MS > self.boot_timeout;
        let dropped = step.is_some_and(|step| {
            let in_time = |at: u64| (step.from..=step.limit).contains(&at);
            let mut missing = truth.missing.iter();
            let mut frames = truth.frames.iter();
            missing.any(|at| {
                let shown = truth.shown(&self.board, at - self.board.latency);
                in_time(*at) && shown == step.picture
            }) && !frames.any(|(at, shown)| in_time(*at) && *shown == step.picture)
        });
        end == EndReason::BootTimeout && late || dropped
    }
}

/// What a step that looks at the display waited for: its picture, and from
/// when and until when a frame of it counts.
struct Seen {
    picture: u8,
    from: u64,
    limit: u64,
}

/// What really happened, by the bench clock.
#[derive(Clone, Debug, Default)]
struct Truth {
    /// When the supply was switched on.
    on: Option<u64>,
    /// How much longer than they had to the calls took since then.
    spent: u64,
    /// The console output that is still to come, or that the run has not read.
    output: VecDeque<(u64, Vec<u8>)>,
    /// When each line of an answer and each record began and was complete.
    answers: Vec<(u64, u64)>,
    records: Vec<(u64, u64)>,
    /// When the run began each send to the console.
    sends: Vec<u64>,
    /// When it began to send each report, and when the word that the board took
    /// it reached the host.
    reports: Vec<(u64, Option<u64>)>,
    /// When the injector connected its keyboard.
    linked: Option<u64>,
    /// While the board shows [`LOGO`] and [`NEW`] by itself.
    logo: Vec<Range<u64>>,
    new: Vec<Range<u64>>,
    /// When the board took [`ONE`].
    pressed: Option<u64>,
    /// The number of the frame that comes next, and the times of those that the
    /// capture device dropped.
    next: Option<u64>,
    missing: Vec<u64>,
    /// When each frame that the run got came, and what it showed.
    frames: Vec<(u64, u8)>,
}

impl Truth {
    /// While the board shows [`NEW`], also after the key.
    fn new_shown(&self, board: &Behaviour) -> Vec<Range<u64>> {
        let drawn = self.pressed.zip(board.draws);
        let drawn = drawn.map(|(pressed, draws)| pressed + draws..u64::MAX);
        self.new.iter().cloned().chain(drawn).collect()
    }

    /// What the board shows at `at`.
    fn shown(&self, board: &Behaviour, at: u64) -> u8 {
        if self.new_shown(board).iter().any(|new| new.contains(&at)) {
            NEW
        } else if self.logo.iter().any(|logo| logo.contains(&at)) {
            LOGO
        } else {
            DARK
        }
    }

    /// The board does `own` by itself at `at`.
    fn own(&mut self, at: u64, own: &Own) {
        match own {
            Own::Answer(later) => {
                let (first, last) = ANSWER.split_at(5);
                self.write(at, first.as_bytes());
                self.write(at + later, last.as_bytes());
                self.answers.push((at, at + later));
            }
            Own::Record => {
                self.write(at, RECORD.as_bytes());
                self.records.push((at, at));
            }
            Own::Logo(lasts) => self.logo.push(at..at + lasts),
            Own::New(lasts) => self.new.push(at..at + lasts),
        }
    }

    /// The board writes `bytes` at `at`.
    fn write(&mut self, at: u64, bytes: &[u8]) {
        let index = self.output.partition_point(|(other, _)| *other <= at);
        self.output.insert(index, (at, bytes.to_vec()));
    }
}

/// What the devices of a case share.
struct Shared {
    world: SimWorld,
    board: Behaviour,
    wait: u64,
    spells: RefCell<Vec<Spell>>,
    nudges: RefCell<VecDeque<Option<(u64, Spell)>>>,
    /// How long the call under way still takes.
    still: Cell<u64>,
    truth: RefCell<Truth>,
}

impl Shared {
    fn now(&self) -> u64 {
        self.world.now().0
    }

    fn pass(&self, time: u64) {
        self.world.wait_until(Nanos(self.now() + time));
    }

    /// A call of the kind `call` that does `act`, and takes long when its time
    /// has come.
    fn call<T>(&self, call: Call, act: impl FnOnce() -> T) -> T {
        let on = self.truth.borrow().on;
        let mut spells = self.spells.borrow_mut();
        let now = self.now();
        let due = |spell: &Spell| spell.call == call && on.is_some_and(|on| on + spell.from <= now);
        let due = spells.iter().position(due).map(|at| spells.remove(at));
        drop(spells);
        let (before, after) = due
            .as_ref()
            .map_or((0, 0), |spell| (spell.before, spell.after));
        if let Some((at, own)) = due.and_then(|spell| spell.own) {
            self.truth.borrow_mut().own(now + at, &own);
        }
        self.pass(before);
        let done = act();
        let after = after + self.still.take();
        self.pass(after);
        self.truth.borrow_mut().spent += before + after;
        done
    }

    /// The run hears of something of the time `at` that a step can wait for.
    fn hears(&self, at: u64) {
        if let Some((still, spell)) = self.nudges.borrow_mut().pop_front().flatten() {
            let from = at + self.wait * MS + spell.from - self.truth.borrow().on.unwrap();
            self.still.set(still);
            self.spells.borrow_mut().push(Spell { from, ..spell });
        }
    }
}

/// A device of the bench, whose calls can take long.
struct Slow<D>(Rc<Shared>, D);

impl Clock for Slow<()> {
    fn now(&self) -> Nanos {
        self.0.world.now()
    }

    fn wait_until(&self, deadline: Nanos) -> Nanos {
        self.0
            .call(Call::Wait, || self.0.world.wait_until(deadline));
        self.0.world.now()
    }
}

impl PowerSwitch for Slow<Box<dyn PowerSwitch>> {
    fn command(&mut self, state: PowerState) -> Result<Nanos, DeviceError> {
        let at = self.1.command(state)?;
        let mut truth = self.0.truth.borrow_mut();
        if state == PowerState::Off {
            return Ok(at);
        }
        let board = &self.0.board;
        truth.on = Some(at.0);
        truth.write(at.0 + MS, b"syn waits for usb\r\n");
        truth.write(at.0 + board.ready, b"ready\r\n");
        for (after, own) in &board.own {
            truth.own(at.0 + after, own);
        }
        Ok(at)
    }
}

impl PowerConfirm for Slow<Box<dyn PowerConfirm>> {
    fn quantity(&self) -> Quantity {
        self.1.quantity()
    }

    fn read(&mut self) -> Result<Measurement, DeviceError> {
        self.0.call(Call::Confirm, || self.1.read())
    }
}

/// The console, which stamps what the board writes when it arrives, also when
/// the run asks for it later.
impl Console for Slow<()> {
    fn open(&mut self, _: Nanos) -> Result<Nanos, DeviceError> {
        Ok(self.0.world.now())
    }

    fn receive(&mut self, deadline: Nanos) -> Result<Received, DeviceError> {
        Ok(self.0.call(Call::Receive, || {
            let mut truth = self.0.truth.borrow_mut();
            let held = truth.output.pop_front_if(|(at, _)| *at <= deadline.0);
            let until = held.as_ref().map_or(deadline, |(at, _)| Nanos(*at));
            let now = self.0.world.wait_until(until);
            match held {
                Some((at, bytes)) => {
                    if bytes.ends_with(b"\n") && !bytes.starts_with(b"syn") {
                        drop(truth);
                        self.0.hears(at);
                    }
                    Received::Bytes {
                        at: Nanos(at),
                        bytes,
                    }
                }
                None => Received::Deadline { at: now },
            }
        }))
    }

    fn send(&mut self, bytes: &[u8]) -> Result<Nanos, DeviceError> {
        let begun = self.0.now();
        self.0.truth.borrow_mut().sends.push(begun);
        Ok(self.0.call(Call::Send, || {
            let (at, board) = (self.0.now(), &self.0.board);
            let mut truth = self.0.truth.borrow_mut();
            if bytes == b"record\r" {
                if let Some(after) = board.records {
                    let ((first, last), from, to) = (RECORD.split_at(15), at, at + after);
                    truth.write(from, first.as_bytes());
                    truth.write(to, last.as_bytes());
                    truth.records.push((from, to));
                }
            } else if let Some(after) = board.answers {
                truth.write(at + after, ANSWER.as_bytes());
                truth.answers.push((at + after, at + after));
            }
            Nanos(at)
        }))
    }

    fn close(&mut self) -> Result<(), DeviceError> {
        Ok(())
    }
}

/// The injector, whose word about a report reaches the host [`WORD`] after the
/// board took it.
impl KeyInjector for Slow<()> {
    fn sends(&self, _: Key) -> bool {
        true
    }

    fn link(&mut self, _: bool) -> Result<Nanos, DeviceError> {
        Ok(self.0.call(Call::Link, || {
            let at = self.0.now();
            self.0.truth.borrow_mut().linked = Some(at);
            Nanos(at)
        }))
    }

    fn linked(&mut self, deadline: Nanos) -> Result<Option<LinkSaid>, DeviceError> {
        Ok(self.0.call(Call::Linked, || {
            let at = self.0.truth.borrow().linked.unwrap() + 3 * MS;
            if at > deadline.0.max(self.0.now()) {
                self.0.world.wait_until(deadline);
                return None;
            }
            self.0.world.wait_until(Nanos(at));
            Some(LinkSaid {
                at: Nanos(at),
                starts: 1,
                injector_ns: at,
            })
        }))
    }

    fn send(&mut self, report: Report) -> Result<Nanos, DeviceError> {
        let begun = self.0.now();
        Ok(self.0.call(Call::Report, || {
            let at = self.0.now();
            let taken = self.0.board.takes.map(|takes| at + takes);
            let mut truth = self.0.truth.borrow_mut();
            truth.reports.push((begun, taken.map(|taken| taken + WORD)));
            if matches!(report, Report::Press(key) if key.usage == ONE) {
                truth.pressed = taken;
            }
            Nanos(at)
        }))
    }

    fn taken(&mut self, deadline: Nanos) -> Result<Answer, DeviceError> {
        Ok(self.0.call(Call::Taken, || {
            let word = self.0.truth.borrow().reports.last().unwrap().1;
            let word = word.filter(|at| *at <= deadline.0.max(self.0.now()));
            self.0.world.wait_until(word.map_or(deadline, Nanos));
            word.into_iter().for_each(|at| self.0.hears(at));
            Answer {
                word: word.map_or(Word::None, |at| Word::Taken(Nanos(at))),
                usb: Some(UsbState::Configured),
                injector_ns: word,
            }
        }))
    }
}

impl DisplayCapture for Slow<Box<dyn DisplayCapture>> {
    fn open(&mut self, deadline: Nanos) -> Result<Nanos, DeviceError> {
        self.1.open(deadline)
    }

    fn capabilities(&mut self) -> Result<CaptureCapabilities, DeviceError> {
        self.1.capabilities()
    }

    fn next(&mut self, deadline: Nanos) -> Result<Captured, DeviceError> {
        self.0.call(Call::Capture, || {
            let next = self.1.next(deadline)?;
            if let Captured::Frame(Frame {
                sequence,
                at,
                bytes,
            }) = &next
            {
                let mut truth = self.0.truth.borrow_mut();
                let missing = truth.next.unwrap_or(*sequence)..*sequence;
                truth.missing.extend(missing.map(|frame| frame * PERIOD));
                truth.next = Some(sequence + 1);
                let last = truth.frames.last().map(|(_, shown)| *shown);
                truth.frames.push((at.0, bytes[0]));
                if last != Some(bytes[0]) {
                    drop(truth);
                    self.0.hears(at.0);
                }
            }
            Ok(next)
        })
    }

    fn close(&mut self) -> Result<(), DeviceError> {
        self.1.close()
    }
}

impl SignalControl for Slow<Box<dyn SignalControl>> {
    fn set(&mut self, signal: &str, level: Level) -> Result<Nanos, DeviceError> {
        self.0.call(Call::Signal, || self.1.set(signal, level))
    }
}

impl UsbLoader for Slow<Box<dyn UsbLoader>> {
    fn load(&mut self, generation: &GenerationName, until: Nanos) -> Result<Loading, DeviceError> {
        self.0.call(Call::Load, || self.1.load(generation, until))
    }

    /// Always as long as it may take.
    fn stop(&mut self) -> Result<(), DeviceError> {
        self.0.pass(3_000 * MS);
        self.1.stop()
    }
}

impl SupplyMeter for Slow<Box<dyn SupplyMeter>> {
    fn sample(&mut self) -> Result<Option<Sample>, String> {
        self.0.call(Call::Sample, || self.1.sample())
    }
}

/// Surroundings whose bench has the devices of `shared`.
struct SlowEnv(Rc<Shared>);

impl Env for SlowEnv {
    fn open_bench(&self, _: &Board, instance: &Instance, _: &Path) -> Result<Bench, String> {
        let shared = &self.0;
        let shown = Rc::clone(shared);
        let picture: Picture = Box::new(move |_, at| {
            let at = at.0.saturating_sub(shown.board.latency);
            let shown = shown.truth.borrow().shown(&shown.board, at);
            vec![shown; 3 * WIDTH * HEIGHT]
        });
        let silent = Box::new(|_, _: &_| Script::default());
        let bench = env::simulated_as(&shared.world, silent, instance, picture);
        let meters = bench.meters.into_iter().map(|(name, meter)| {
            let meter: Box<dyn SupplyMeter> = Box::new(Slow(Rc::clone(shared), meter));
            (name, meter)
        });
        Ok(Bench {
            clock: Rc::new(Slow(Rc::clone(shared), ())),
            power: Box::new(Slow(Rc::clone(shared), bench.power)),
            confirm: Box::new(Slow(Rc::clone(shared), bench.confirm)),
            console: Box::new(Slow(Rc::clone(shared), ())),
            input: Some(Box::new(Slow(Rc::clone(shared), ()))),
            capture: Some(Box::new(Slow(Rc::clone(shared), bench.capture.unwrap()))),
            signals: Some(Box::new(Slow(Rc::clone(shared), bench.signals.unwrap()))),
            loader: Some(Box::new(Slow(Rc::clone(shared), bench.loader.unwrap()))),
            meters: meters.collect(),
            ..env::simulated(&shared.world, Box::new(|_, _| Script::default()))
        })
    }

    fn nonce(&self) -> Result<String, String> {
        Ok("0".repeat(32))
    }
}

/// `text` with `from`, which occurs exactly once, replaced by `to`.
fn edited(text: &str, from: &str, to: &str) -> String {
    assert_eq!(text.matches(from).count(), 1, "{from:?} is there once");
    text.replacen(from, to, 1)
}

/// The instance configuration of the set of documents with small frames.
fn instance() -> String {
    let size = format!("width = {WIDTH}\nheight = {HEIGHT}\n");
    let text = edited(INSTANCE, "width = 640\nheight = 480\n", &size);
    let part = "width = 8, height = 8, sha256 = ";
    let own = Sha256::of(&[SimCapture::OWN_PICTURE; 3 * 8 * 8]);
    let from = format!("{part}\"{}\"", Sha256::of(b""));
    edited(&text, &from, &format!("{part}\"{own}\""))
}

/// What every case has in common.
struct Documents {
    board: Board,
    instance: Instance,
    instance_sha256: Sha256,
    /// The directory of the payload.
    root: PathBuf,
}

impl Documents {
    fn new() -> Self {
        // No case is about the time that the supply is off.
        let board = edited(BOARD, "off_interval_ms = 2000", "off_interval_ms = 100");
        let text = instance();
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("slow-devices");
        fs::create_dir_all(root.join("keys")).unwrap();
        fs::write(root.join("keys/board-b.dtb"), PAYLOAD).unwrap();
        Self {
            board: Board::parse(&board).unwrap(),
            instance: Instance::parse(&text).unwrap(),
            instance_sha256: Sha256::of(text.as_bytes()),
            root,
        }
    }
}

/// The one cold boot of a run of `case`, on devices that are `slow` as it says
/// or never, and what really happened. The receipt of one on slow devices is
/// read back as it was written and re-derives to itself.
fn boot(case: &Case, slow: bool, documents: &Documents) -> (ColdBootRecord, Truth) {
    let text = case.plan();
    let plan = RunPlan::parse(&text).unwrap_or_else(|error| panic!("{error}\n{text}"));
    let (board, instance) = (documents.board.clone(), documents.instance.clone());
    inputs::check(&board, &instance, &plan).unwrap_or_else(|error| panic!("{error}\n{text}"));
    let inputs = Inputs {
        plan,
        plan_sha256: Sha256::of(text.as_bytes()),
        instance,
        instance_sha256: documents.instance_sha256.clone(),
        instance_dir: documents.root.clone(),
        board,
        payload_root: documents.root.clone(),
        pictures: BTreeMap::new(),
        series: None,
    };
    let shared = Rc::new(Shared {
        world: SimWorld::new(),
        board: case.board.clone(),
        wait: case.wait,
        spells: RefCell::new(if slow {
            case.spells.clone()
        } else {
            Vec::new()
        }),
        nudges: RefCell::new(if slow {
            case.nudges.clone().into()
        } else {
            VecDeque::new()
        }),
        still: Cell::new(0),
        truth: RefCell::default(),
    });
    let receipt = run::run(&SlowEnv(Rc::clone(&shared)), &inputs)
        .unwrap()
        .receipt;
    if slow {
        let read = Receipt::parse(receipt.render().as_bytes()).unwrap();
        assert_eq!(read, receipt);
        assert_eq!(rejudge(&read).as_ref(), Ok(&read));
    }
    let [cold_boot] = &receipt.entries[0].cold_boots[..] else {
        panic!("one cold boot: {receipt:?}");
    };
    let truth = shared.truth.borrow().clone();
    (cold_boot.clone(), truth)
}

/// Whether one of `lines` began at `from` or later and was complete by `to`.
fn written(lines: &[(u64, u64)], from: u64, to: u64) -> bool {
    let mut lines = lines.iter();
    lines.any(|(began, complete)| *began >= from && *complete <= to)
}

/// Holds `cold_boot` against what really happened in it. The run of the case
/// needs `needed` on devices that are never slow.
fn compare(case: &Case, cold_boot: &ColdBootRecord, truth: &Truth, needed: u64) {
    let on = truth.on.unwrap();
    let boot = on + case.boot_timeout;
    let mut sends = truth.sends.iter();
    let mut reports = truth.reports.iter();
    // Whether the board did what each step waits for, and what a step that
    // looks at the display could see.
    let mut did = vec![true; case.steps.len()];
    let mut started = vec![0; case.steps.len()];
    // From when on a line answers it.
    let mut first = vec![0; case.steps.len()];
    let mut seen: BTreeMap<usize, Seen> = BTreeMap::new();
    let (mut recorded, mut key) = (true, 0);
    for Event {
        at_ns: at, event, ..
    } in &cold_boot.events
    {
        match event {
            EventKind::Send { step, .. } => {
                let (begun, Step::Send(limit)) = (*sends.next().unwrap(), case.steps[*step]) else {
                    panic!("step {step} sends nothing");
                };
                assert!(begun <= boot, "step {step} began after the boot timeout");
                started[*step] += 1;
                first[*step] = begun - UNREAD;
                did[*step] = written(&truth.answers, begun - UNREAD, boot.min(at + limit));
            }
            EventKind::LogRequest { .. } => {
                let begun = *sends.next().unwrap();
                assert!(begun <= boot, "it asked after the boot timeout");
                let limit = boot.min(at + case.log_timeout.unwrap());
                recorded &= written(&truth.records, begun - UNREAD, limit);
            }
            EventKind::Inject {
                step,
                taken,
                taken_at_ns,
                ..
            } => {
                let &(begun, word) = reports.next().unwrap();
                let within = match case.steps[*step] {
                    Step::Press(within) | Step::Release(within) | Step::Hold(within) => within,
                    other => panic!("step {step} presses no key: {other:?}"),
                };
                assert!(begun <= boot, "step {step} began after the boot timeout");
                let word = word.filter(|word| *word <= boot.min(at + within));
                let says = word.map_or(Taken::No, |_| Taken::Yes);
                assert_eq!((*taken, *taken_at_ns), (says, word), "step {step}");
                started[*step] += 1;
                did[*step] &= word.is_some();
                if matches!(case.steps[*step], Step::Press(_)) {
                    key = *at;
                }
            }
            EventKind::AwaitRegion { step } => {
                assert!(*at <= boot, "step {step} began after the boot timeout");
                let (picture, from, limit) = match case.steps[*step] {
                    Step::Logo(limit) => (LOGO, *at, limit),
                    Step::New(limit) => (NEW, key, limit),
                    other => panic!("step {step} looks at nothing: {other:?}"),
                };
                let limit = boot.min(at + limit);
                seen.insert(
                    *step,
                    Seen {
                        picture,
                        from,
                        limit,
                    },
                );
                started[*step] += 1;
                let latency = case.board.latency;
                // Any instant at which it showed the picture and that a frame
                // of the step can hold. The bounds of the latency leave open by
                // 20 ms whether it did before it took the key.
                let shown = |shown: &Range<u64>, from: u64| {
                    shown.start.max(from) < shown.end.min((limit - latency).saturating_add(1))
                };
                did[*step] = match case.steps[*step] {
                    Step::Logo(_) => {
                        let mut logo = truth.logo.iter();
                        logo.any(|logo| shown(logo, from - latency))
                    }
                    _ => {
                        let new = truth.new_shown(&case.board);
                        let before = key.saturating_sub(200 * MS)..key;
                        let all_along = new
                            .iter()
                            .any(|new| new.start <= before.start && before.end <= new.end);
                        // A key that it did not take in time fails its own step.
                        let pressed = truth.pressed.filter(|_| did[step - 1]);
                        let from = pressed.map_or(key - latency, |at| at - 20 * MS);
                        !all_along && new.iter().any(|new| shown(new, from))
                    }
                };
            }
            _ => {}
        }
    }
    for (step, planned) in case.steps.iter().enumerate() {
        let needs = if matches!(planned, Step::Hold(_)) {
            2
        } else {
            1
        };
        did[step] &= started[step] == needs;
    }
    let failed: Vec<_> = cold_boot
        .checks
        .iter()
        .filter(|check| check.result != Outcome::Pass)
        .map(|check| (&check.rule[..], &check.subject[..], check.result))
        .collect();
    // No device is broken, and the events of all of them stand in order.
    let broken = |(rule, ..): &(&str, _, _)| ["device.error", "power.order"].contains(rule);
    assert!(!failed.iter().any(broken), "{failed:?}");
    // A step whose board did not do its part does not pass, nor does the cold
    // boot.
    for (step, did) in did.iter().enumerate() {
        let subject = step.to_string();
        let fails = failed
            .iter()
            .any(|(rule, of, _)| rule.starts_with("step.") && *of == subject);
        let planned = case.steps[step];
        assert!(
            *did || fails,
            "step {step}, {planned:?}, passed: {failed:?}"
        );
    }
    let right = recorded && did.iter().all(|did| *did);
    assert!(right || cold_boot.verdict != Verdict::Pass, "it passed");
    // What a step counts came in its own time.
    for step in &cold_boot.observations.steps {
        if let Some(line) = step.response_line {
            let mut chunks = cold_boot.serial.index.iter().rev();
            let [_, at] = chunks.find(|[offset, _]| *offset <= line).unwrap();
            assert!(
                *at >= first[step.step],
                "step {} took an earlier line",
                step.step
            );
        }
        let Some(matched) = step.region.as_ref().and_then(|region| region.matched) else {
            continue;
        };
        let Seen { from, limit, .. } = seen[&step.step];
        let counts = (from..=limit).contains(&matched.at_ns);
        assert!(counts, "step {} matched at {matched:?}", step.step);
    }
    if case.good && cold_boot.verdict == Verdict::Fail {
        // Each step that began and failed has an excuse of its own. One that did
        // not begin, and the record, have that of the steps before them.
        let steps = failed
            .iter()
            .filter_map(|(_, subject, _)| subject.parse().ok());
        let steps: Vec<usize> = steps.filter(|step| started[*step] > 0).collect();
        let end = end(cold_boot).1;
        let mut excuses = steps.iter().map(|step| seen.get(step));
        let excused = match steps.is_empty() {
            true => case.excused(needed, truth, end, None),
            false => excuses.all(|step| case.excused(needed, truth, end, step)),
        };
        assert!(excused, "a good board fails: {failed:?}");
    }
}

/// When and why `cold_boot` ended.
fn end(cold_boot: &ColdBootRecord) -> (u64, EndReason) {
    let mut events = cold_boot.events.iter();
    let end = events.find_map(|event| match event.event {
        EventKind::End { reason } => Some((event.at_ns, reason)),
        _ => None,
    });
    end.unwrap()
}

/// Runs the cases `cases`; how many of a board that does all in good time, and
/// of any other, passed, failed and were a fault of the bench.
fn cases(cases: Range<u64>) -> [[u64; 3]; 2] {
    let documents = Documents::new();
    let mut ended = [[0; 3]; 2];
    for index in cases {
        let named = Named(index);
        let case = Case::new(&mut Rng::case(index));
        let mut needed = 0;
        if case.good {
            // On devices that are never slow the board passes.
            let (cold_boot, truth) = boot(&case, false, &documents);
            compare(&case, &cold_boot, &truth, needed);
            let failed = cold_boot.checks.iter();
            let failed: Vec<_> = failed.filter(|c| c.result != Outcome::Pass).collect();
            assert_eq!(cold_boot.verdict, Verdict::Pass, "{failed:?}\n{case:?}");
            needed = end(&cold_boot).0 - truth.on.unwrap();
        }
        let (cold_boot, truth) = boot(&case, true, &documents);
        compare(&case, &cold_boot, &truth, needed);
        let verdict = match cold_boot.verdict {
            Verdict::Pass => 0,
            Verdict::Fail => 1,
            Verdict::BenchFault => 2,
            Verdict::NotRun => panic!("a cold boot is judged"),
        };
        ended[usize::from(!case.good)][verdict] += 1;
        drop(named);
    }
    ended
}

#[test]
fn a_slow_device_neither_passes_nor_fails_a_board() {
    let [good, other] = cases(0..CASES);
    eprintln!("good {good:?}, other {other:?}");
    // There is something to tell apart: most of the good boards pass, and of
    // the others some do and more do not.
    let [passed, failed, faults] = good;
    assert!(passed > 9 * (failed + faults), "{good:?}");
    let [passed, failed, _] = other;
    assert!(passed * 20 > CASES && failed > passed, "{other:?}");
}
