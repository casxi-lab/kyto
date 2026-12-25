//! One cold boot of an entry, from the devices that it makes ready before the
//! power on to the end of its steps. The run reads the console and takes each
//! turn once it is due: the steps of the entry in order and, after some of
//! them, the request for the record that the system under test keeps of
//! itself. Between these it takes the frames of the display and the samples
//! of the supply, so that neither waits for a step.
//!
//! Before it does anything for a step, the run takes every chunk that the
//! console stamped before now and every frame that arrived by now; past a
//! deadline it still takes a chunk stamped before that deadline and a frame
//! that arrived by it. The rules that say when a step can start and what
//! became of it are those of `kyto_bench_core`, over the same record as in
//! the receipt.

use std::ops::{ControlFlow, RangeInclusive};
use std::rc::Rc;

use kyto_bench_core::board::{DeliveryMethod, Level};
use kyto_bench_core::display::Display;
use kyto_bench_core::instance::Parameters;
use kyto_bench_core::names::GenerationName;
use kyto_bench_core::observe::Matcher;
use kyto_bench_core::plan::{AfterFailedStep, Entry};
use kyto_bench_core::power::{self, Needs};
use kyto_bench_core::progress::{Progress, requests};
use kyto_bench_core::receipt::{Base64, EndReason, Event, EventKind, KeyAction, Taken, UsbLoad};
use kyto_bench_core::records::Measurement;
use kyto_bench_core::steps::{Action, InjectStep, Keys, RegionStep};

use crate::device::{
    Answer, DeviceError, Doubt, LinkSaid, Loading, Nanos, Report, Role, UsbState, Word,
};
use crate::env::Bench;
use crate::inputs::Inputs;
use crate::measure::{Measuring, SamplesFile};
use crate::record::{self, Capture, Got};
use crate::screen::Screen;

/// The longest that the run leaves the frames of the display alone, or waits
/// for a loader or an injector without looking for an interrupt: much less
/// than the time in which a capture device fills up.
const SLICE: Nanos = Nanos::from_millis(4);

/// The shortest time from one try to take a sample to the next.
const RETRY: Nanos = Nanos::from_millis(1);

/// The device of `role` in `slot`.
fn device<T: ?Sized>(slot: &mut Option<Box<T>>, role: Role) -> Result<&mut T, DeviceError> {
    let missing = || DeviceError::new(role, "the bench has no such device");
    slot.as_deref_mut().ok_or_else(missing)
}

/// A command to the injector to connect its keyboard to the board, or to
/// disconnect it, that waits for the word that it did.
struct Link {
    connect: bool,
    /// The index of its event.
    event: usize,
    /// Until when it waits.
    limit: Nanos,
}

impl Link {
    /// Records in `events` the command that was sent at `at` after `received`
    /// bytes and waits for the time of `parameters`, until `by` at the latest.
    fn new(
        connect: bool,
        at: Nanos,
        parameters: &Parameters,
        by: Nanos,
        events: &mut Vec<Event>,
        received: u64,
    ) -> Self {
        let input = parameters.input.as_ref();
        let timeout = Nanos::from_millis(input.map_or(0, |input| input.link_timeout_ms));
        Self {
            connect,
            event: record::add(events, at, received, linked(connect, None)),
            limit: by.min(at.saturating_add(timeout)),
        }
    }

    /// Waits a few milliseconds more for the injector of `bench` and records
    /// what it says in `events`, a failure of it after `received` bytes; whether
    /// it did what it was told or, while it can still say so, the time.
    fn said(
        &self,
        bench: &mut Bench,
        events: &mut Vec<Event>,
        received: u64,
    ) -> ControlFlow<bool, Nanos> {
        let asked = bench.clock.now();
        let until = self.limit.min(asked.saturating_add(SLICE));
        let said = device(&mut bench.input, Role::Input).and_then(|input| input.linked(until));
        let now = bench.clock.now();
        match said {
            // Once the limit has passed, it is asked a last time.
            Ok(None) if asked < self.limit => ControlFlow::Continue(now),
            Ok(said) => {
                let said = said.filter(|said| said.at <= self.limit);
                events[self.event].event = linked(self.connect, said);
                ControlFlow::Break(said.is_some())
            }
            Err(error) => {
                record::failed(events, now, received, &error);
                ControlFlow::Break(false)
            }
        }
    }
}

/// Tells the injector of `bench` to disconnect its keyboard from the board and
/// waits for it to say that it did, for the time of `parameters`. The command
/// and what the injector said of it are recorded in `events` after `received`
/// bytes.
pub fn disconnect(
    bench: &mut Bench,
    parameters: &Parameters,
    events: &mut Vec<Event>,
    received: u64,
) {
    match device(&mut bench.input, Role::Input).and_then(|input| input.link(false)) {
        Ok(at) => {
            let link = Link::new(false, at, parameters, Nanos(u64::MAX), events, received);
            while link.said(bench, events, received).is_continue() {}
        }
        Err(error) => record::failed(events, bench.clock.now(), received, &error),
    }
}

/// The event of a command to connect the keyboard, or to disconnect it, of
/// which the injector `said` this in time.
fn linked(connect: bool, said: Option<LinkSaid>) -> EventKind {
    let confirmed = said.is_some();
    let starts = said.map(|said| said.starts);
    let injector_ns = said.map(|said| said.injector_ns);
    match connect {
        true => EventKind::Attach {
            confirmed,
            starts,
            injector_ns,
        },
        false => EventKind::Detach {
            confirmed,
            starts,
            injector_ns,
        },
    }
}

/// What a cold boot does beside reading its console: it looks at the display
/// and measures the supply.
struct Beside<'a> {
    entry: &'a Entry,
    screen: Option<Screen<'a>>,
    measuring: Measuring<'a>,
    /// Whether the capture device failed; its failure is recorded.
    failed: bool,
}

impl Beside<'_> {
    /// Takes the samples that are due, for the console output that `matcher`
    /// read and `events`; the time then, since a meter can take a while.
    fn measure(&mut self, bench: &mut Bench, matcher: &Matcher<'_>, events: &[Event]) -> Nanos {
        if !self.measuring.is_empty() {
            // A stretch that has just ended is asked for its last sample first.
            let now = bench.clock.now();
            self.measuring.sample(bench, now);
            self.measuring
                .bound(&matcher.progress(events, &|_, _| None));
        }
        bench.clock.now()
    }

    /// Takes the frames that arrived by `at`, but none that came after the boot
    /// timeout; what happened is recorded in `events` after `received` bytes.
    fn look(&mut self, bench: &mut Bench, events: &mut Vec<Event>, received: u64, at: Nanos) {
        let timeout = power::boot_timeout(self.entry, events);
        let by = timeout.map_or(at, |timeout| at.min(Nanos(timeout)));
        let open = |screen: &&mut Screen<'_>| screen.is_open;
        if let Some(screen) = self.screen.as_mut().filter(open)
            && !self.failed
        {
            let taken = device(&mut bench.capture, Role::Capture)
                .and_then(|capture| screen.take(capture, by, events, received));
            if let Err(error) = taken {
                record::failed(events, at, received, &error);
                self.failed = true;
            }
        }
    }

    /// When the run comes back to them after `now`, if there is anything.
    fn wake(&self, now: Nanos) -> Option<Nanos> {
        let frames = self.screen.as_ref().map(|_| now.saturating_add(SLICE));
        let sample = self.measuring.due();
        let sample = sample.map(|due| due.max(now.saturating_add(RETRY)));
        frames.into_iter().chain(sample).min()
    }
}

/// What the run does next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Turn {
    /// The step of this index or, after the last one, nothing.
    Step(usize),
    /// Asks for the record of the system under test after this step.
    Ask(usize),
    /// Waits for the last line of the record that it asked for after it.
    Answer(usize),
}

/// A cold boot of an entry.
pub struct Boot<'a> {
    entry: &'a Entry,
    parameters: &'a Parameters,
    delivery: DeliveryMethod,
    needs: Needs,
    pub capture: Capture<'a>,
    beside: Beside<'a>,
    /// When the release of a key held by the step under way is due.
    release_at: Option<Nanos>,
    /// Until when the step under way waits for its region.
    looks_until: Nanos,
    /// Whether the loader was asked and is to be stopped.
    loading: bool,
}

/// What a cold boot recorded.
pub struct Recorded {
    pub events: Vec<Event>,
    pub bytes: Vec<u8>,
    pub index: Vec<[u64; 2]>,
    /// `None` for an entry that looks at no region.
    pub display: Option<Display>,
    pub measurements: Vec<Measurement>,
    pub samples: Vec<SamplesFile>,
}

impl<'a> Boot<'a> {
    /// A cold boot of `entry` of `inputs` before anything happened, on
    /// `bench`.
    pub fn new(inputs: &'a Inputs, entry: &'a Entry, bench: &Bench) -> Self {
        let (board, parameters) = (&inputs.board, inputs.instance.parameters());
        let matcher = Matcher::new(board, entry, &parameters.tftp, inputs.payload(entry));
        let clock = Rc::clone(&bench.clock);
        let needs = Needs::of(board, entry, parameters);
        let shown = parameters.capture.as_ref().filter(|_| needs.capture);
        let method = board.boot_method(&entry.boot_method);
        Self {
            entry,
            parameters,
            delivery: method.map_or(DeliveryMethod::Tftp, |method| method.delivery),
            needs,
            capture: Capture::new(matcher, entry.max_capture_bytes, clock),
            beside: Beside {
                entry,
                screen: shown.map(|capture| Screen::new(inputs, entry, capture)),
                measuring: Measuring::new(entry, &parameters.meters, bench),
                failed: false,
            },
            release_at: None,
            looks_until: Nanos(0),
            loading: false,
        }
    }

    /// Records the failure of a device in `result`; what it gave otherwise.
    fn passed<T>(&mut self, result: Result<T, DeviceError>) -> Option<T> {
        result.map_err(|error| self.capture.failed(&error)).ok()
    }

    /// Opens the capture device for an entry that looks at the display, then
    /// the console; whether both are ready in time.
    pub fn open(&mut self, bench: &mut Bench) -> bool {
        if let Some(screen) = &mut self.beside.screen {
            let ready = self.parameters.capture.as_ref();
            let ready = Nanos::from_millis(ready.map_or(0, |capture| capture.ready_timeout_ms));
            let deadline = bench.clock.now().saturating_add(ready);
            let events = &mut self.capture.events;
            let opened = device(&mut bench.capture, Role::Capture)
                .and_then(|capture| screen.open(capture, deadline, events));
            if self.passed(opened).is_none() {
                return false;
            }
        }
        let ready = Nanos::from_millis(self.parameters.console.ready_timeout_ms);
        let deadline = bench.clock.now().saturating_add(ready);
        let ready = self.capture.open(&mut *bench.console, deadline);
        ready.is_some_and(|at| self.event(bench, at, EventKind::ConsoleReady {}))
    }

    /// Records `event`, which came at `at`, a time that has passed, after the
    /// frames that came by then; whether the capture device still works.
    fn event(&mut self, bench: &mut Bench, at: Nanos, event: EventKind) -> bool {
        self.look(bench, at);
        let received = self.capture.received();
        record::add(&mut self.capture.events, at, received, event);
        !self.beside.failed
    }

    /// Sets each signal that the tool sets to the level that the entry needs;
    /// whether every command was sent.
    pub fn set_signals(&mut self, bench: &mut Bench) -> bool {
        // The plan was checked: the entry gives each a level.
        let levels = self.needs.signals.iter();
        let levels = levels.filter_map(|(signal, level)| Some((signal.clone(), (*level)?)));
        self.set(bench, levels.collect())
    }

    fn set(&mut self, bench: &mut Bench, levels: Vec<(String, Level)>) -> bool {
        for (signal, level) in levels {
            let sent = device(&mut bench.signals, Role::BootControl)
                .and_then(|signals| signals.set(&signal, level));
            let Some(at) = self.passed(sent) else {
                return false;
            };
            self.event(bench, at, EventKind::SetSignal { signal, level });
        }
        !self.beside.failed
    }

    /// Asks whether the TFTP server answers before a boot over the network;
    /// whether nothing says that it does not.
    pub fn ask_server(&mut self, bench: &mut Bench) -> bool {
        if self.delivery != DeliveryMethod::Tftp {
            return true;
        }
        match self.passed(bench.delivery.answers()) {
            Some(Some(at)) => self.event(bench, at, EventKind::DeliveryReady {}),
            asked => asked.is_some(),
        }
    }

    /// Gives `act` the events of the cold boot and a way to wait in which the
    /// frames and the samples are taken that come until the end of the wait, for
    /// the time before the console is read.
    pub fn with_waits<T>(
        &mut self,
        bench: &mut Bench,
        act: impl FnOnce(&mut Bench, &mut Vec<Event>, Wait<'_>) -> T,
    ) -> T {
        let (capture, beside) = (&mut self.capture, &mut self.beside);
        let matcher = &capture.matcher;
        act(
            bench,
            &mut capture.events,
            &mut |bench, events, until| loop {
                let now = beside.measure(bench, matcher, events);
                beside.look(bench, events, matcher.received(), now.min(until));
                let wake = beside.wake(now).map_or(until, |wake| wake.min(until));
                let now = bench.clock.wait_until(wake);
                if now >= until {
                    return now;
                }
            },
        )
    }

    /// Waits until `until`, which can have passed, before the power on, while it
    /// takes the frames that come; whether the capture device still works.
    pub fn wait(&mut self, bench: &mut Bench, until: Nanos) -> bool {
        // An event that follows is not earlier than the ones that are there.
        let until = until.max(bench.clock.now());
        self.with_waits(bench, |bench, events, wait| wait(bench, events, until));
        !self.beside.failed
    }

    /// Runs the cold boot, whose supply was switched on at `on`, to its end:
    /// connects the injector for an entry that presses keys, hands the served
    /// `generation` over for a boot over USB, then takes the steps. The
    /// reason it ended, or `None` when an interrupt stopped the run.
    pub fn run(
        &mut self,
        bench: &mut Bench,
        on: Nanos,
        generation: Option<GenerationName>,
    ) -> Option<EndReason> {
        let timeout = Nanos::from_millis(self.entry.boot_timeout_ms);
        let boot = on.saturating_add(timeout);
        if bench.interrupt.caught() {
            return None;
        }
        let now = bench.clock.now();
        if let Some(reason) = self.look(bench, now) {
            return Some(reason);
        }
        let steps = self.entry.steps();
        if steps.iter().any(|step| step.inject().is_some())
            && let Err(ended) = self.connect(bench, boot)
        {
            return ended;
        }
        if self.delivery == DeliveryMethod::Usb
            && let Err(ended) = self.load(bench, boot, generation)
        {
            return ended;
        }
        self.take_steps(bench, boot)
    }

    /// Connects the keyboard of the injector to the board, until `boot` at the
    /// latest, while it reads the console; not at all when readings confirmed
    /// the power on only then. The error is why the cold boot ended.
    fn connect(&mut self, bench: &mut Bench, boot: Nanos) -> Result<(), Option<EndReason>> {
        if bench.clock.now() >= boot {
            return Err(Some(EndReason::BootTimeout));
        }
        let failed = Some(EndReason::DeviceError);
        let sent = device(&mut bench.input, Role::Input).and_then(|input| input.link(true));
        let at = self.passed(sent).ok_or(failed)?;
        let mut ended = self.look(bench, at);
        let received = self.capture.received();
        let events = &mut self.capture.events;
        let link = Link::new(true, at, self.parameters, boot, events, received);
        loop {
            let received = self.capture.received();
            match link.said(bench, &mut self.capture.events, received) {
                ControlFlow::Break(true) => {
                    return ended.map_or(Ok(()), |reason| Err(Some(reason)));
                }
                ControlFlow::Break(false) => return Err(failed),
                ControlFlow::Continue(now) if now < link.limit => {
                    self.listen(bench, now, &mut ended);
                }
                ControlFlow::Continue(_) => {}
            }
            if bench.interrupt.caught() {
                return Err(None);
            }
        }
    }

    /// Takes what the console, the display and the meters gave by `now`, while
    /// the run waits for the injector. The first reason to end the cold boot goes
    /// into `ended`, for the run to follow once the injector answered or its time
    /// is up; the console is then left alone.
    fn listen(&mut self, bench: &mut Bench, now: Nanos, ended: &mut Option<EndReason>) {
        let got = match ended {
            None => self.capture.catch_up(&mut *bench.console, now),
            Some(_) => Ok(Got::Deadline),
        };
        // What the others gave by now stands before a failure of the console.
        self.measure(bench);
        let looked = self.look(bench, now);
        *ended = match got {
            Ok(Got::End(reason)) => Some(reason),
            Ok(_) => ended.or(looked),
            Err(error) => {
                let received = self.capture.received();
                record::failed(&mut self.capture.events, now, received, &error);
                Some(EndReason::DeviceError)
            }
        };
    }

    /// Takes the samples that are due; the time then.
    fn measure(&mut self, bench: &mut Bench) -> Nanos {
        let capture = &self.capture;
        self.beside
            .measure(bench, &capture.matcher, &capture.events)
    }

    /// Takes the frames that came by `at`; the reason to end the cold boot, if
    /// there is one.
    fn look(&mut self, bench: &mut Bench, at: Nanos) -> Option<EndReason> {
        let received = self.capture.received();
        self.beside
            .look(bench, &mut self.capture.events, received, at);
        self.unseen()
    }

    /// The reason to end the cold boot when the capture device failed or a look
    /// did not fit.
    fn unseen(&self) -> Option<EndReason> {
        let full = |screen: &Screen<'_>| screen.watcher.is_full();
        match self.beside.failed {
            true => Some(EndReason::DeviceError),
            false if self.beside.screen.as_ref().is_some_and(full) => Some(EndReason::LookLimit),
            false => None,
        }
    }

    /// Hands `generation` over to a board that waits for it until `boot`,
    /// while it reads the console, and then releases the signals that only
    /// this way of booting needs. The error is why the cold boot ended. The
    /// loader is stopped by [`Boot::close`], whether or not it is done.
    fn load(
        &mut self,
        bench: &mut Bench,
        boot: Nanos,
        generation: Option<GenerationName>,
    ) -> Result<(), Option<EndReason>> {
        let failed = Err(Some(EndReason::DeviceError));
        // Publishing the payload gave the generation.
        let Some(generation) = generation else {
            return failed;
        };
        // Whether the board waited for it, once the loader was asked.
        let mut waited: Option<bool> = None;
        self.loading = true;
        loop {
            if bench.interrupt.caught() {
                return Err(None);
            }
            let now = self.measure(bench);
            if let Some(reason) = self.look(bench, now) {
                return Err(Some(reason));
            }
            let console = &mut *bench.console;
            let got = match now < boot {
                true => self.capture.receive(console, now),
                false => self.capture.receive_held(console, boot),
            };
            match got {
                Ok(Got::Bytes) => continue,
                Ok(Got::Deadline) => {}
                Ok(Got::End(reason)) => return Err(Some(reason)),
                Err(error) => {
                    self.capture.failed(&error);
                    return failed;
                }
            }
            if let Some(waited) = waited.filter(|_| now >= boot) {
                if !waited {
                    let result = UsbLoad::NoBoard;
                    self.event(bench, now, EventKind::UsbLoad { result });
                }
                return Err(Some(EndReason::BootTimeout));
            }
            let until = boot.min(now.saturating_add(SLICE));
            let loaded = device(&mut bench.loader, Role::UsbLoader)
                .and_then(|loader| loader.load(&generation, until));
            match self.passed(loaded) {
                Some(Loading::Complete) => {
                    let result = UsbLoad::Complete;
                    let now = bench.clock.now();
                    if now > boot {
                        return Err(Some(EndReason::BootTimeout));
                    }
                    self.event(bench, now, EventKind::UsbLoad { result });
                    let released = self.needs.released.clone();
                    let done = self.set(bench, released);
                    return if done { Ok(()) } else { failed };
                }
                Some(Loading::NoBoard) => waited = waited.or(Some(false)),
                Some(Loading::Underway) => waited = Some(true),
                None => return failed,
            }
        }
    }

    /// What `read` makes of how far the steps are.
    fn progress<T>(&self, read: impl FnOnce(Progress<'_>) -> T) -> T {
        let events = &self.capture.events;
        let region = |step, now| {
            let screen = self.beside.screen.as_ref()?;
            screen.outcome(step, now, events)
        };
        read(self.capture.matcher.progress(events, &region))
    }

    /// Takes the steps until the cold boot ends, at `boot` at the latest; the
    /// reason, or `None` when an interrupt stopped the run.
    fn take_steps(&mut self, bench: &mut Bench, boot: Nanos) -> Option<EndReason> {
        let entry = self.entry;
        let (count, asks) = (entry.steps().len(), requests(entry));
        let clock = Rc::clone(&bench.clock);
        let mut turn = Turn::Step(0);
        while !bench.interrupt.caught() {
            let now = self.measure(bench);
            if let Some(reason) = self.look(bench, now) {
                return Some(reason);
            }
            // Without an answer, a step that did all of its part, and a
            // request, have failed by the end of their time.
            let outcome = match turn {
                Turn::Step(step) => self.progress(|steps| steps.outcome(step, u64::MAX)),
                Turn::Ask(_) => None,
                Turn::Answer(_) => self.progress(|steps| steps.answered(u64::MAX)),
            };
            if outcome.is_some_and(|outcome| !outcome.failed) {
                turn = self.done(turn, |step| asks.contains(&step));
                continue;
            }
            if turn == Turn::Step(count) && self.capture.matcher.end_seen() {
                return Some(EndReason::EndCondition);
            }
            let deadline = outcome.map_or(boot, |outcome| boot.min(Nanos(outcome.at_ns)));
            let starts = match turn {
                _ if outcome.is_some() => None,
                Turn::Step(_) if self.release_at.is_some() => self.release_at,
                Turn::Step(step) => self.progress(|steps| steps.starts(step, now.0)).map(Nanos),
                Turn::Ask(_) => Some(now),
                Turn::Answer(_) => None,
            };
            let console = &mut *bench.console;
            // The capture device can have taken a while too.
            let held = clock.now();
            let got = match starts {
                Some(at) if at <= now && held <= boot => {
                    match self.capture.receive_held(console, held) {
                        // Not when the board can have written more meanwhile.
                        Ok(Got::Deadline) if clock.now() <= held.saturating_add(SLICE) => {
                            self.act(bench, &mut turn, now, boot)
                        }
                        got => got,
                    }
                }
                _ if now >= deadline => self.capture.receive_held(console, deadline),
                _ => {
                    let wakes = starts.into_iter().chain(self.beside.wake(now));
                    let wake = wakes.min().map_or(deadline, |wake| wake.min(deadline));
                    self.capture.receive(console, wake)
                }
            };
            match got {
                Ok(Got::Bytes) => {}
                // What came by the deadline is taken once it has passed.
                Ok(Got::Deadline) if now < deadline => {}
                Ok(Got::Deadline) if deadline == boot => return Some(EndReason::BootTimeout),
                Ok(Got::Deadline) => {
                    let steps = matches!(turn, Turn::Step(_));
                    if !steps || entry.after_failed_step == AfterFailedStep::End {
                        let early = deadline < self.looks_until;
                        return Some(match early {
                            true => EndReason::StepFailed,
                            false => EndReason::StepTimeout,
                        });
                    }
                    turn = self.done(turn, |step| asks.contains(&step));
                }
                Ok(Got::End(reason)) => return Some(reason),
                Err(error) => {
                    self.capture.failed(&error);
                    return Some(EndReason::DeviceError);
                }
            }
        }
        None
    }

    /// What follows `turn`, which is done: after a step that `asks` names,
    /// the request for the record.
    fn done(&mut self, turn: Turn, asks: impl Fn(usize) -> bool) -> Turn {
        match turn {
            Turn::Step(step) => {
                self.looks_until = Nanos(0);
                if let Some(screen) = &mut self.beside.screen {
                    screen.settle(step, &self.capture.events);
                }
                match asks(step) {
                    true => Turn::Ask(step),
                    false => Turn::Step(step + 1),
                }
            }
            Turn::Ask(step) => Turn::Answer(step),
            Turn::Answer(step) => Turn::Step(step + 1),
        }
    }

    /// Takes `turn`, which is due at `now`, in a cold boot that ends at `boot`
    /// at the latest.
    fn act(
        &mut self,
        bench: &mut Bench,
        turn: &mut Turn,
        now: Nanos,
        boot: Nanos,
    ) -> Result<Got, DeviceError> {
        let received = self.capture.received();
        match *turn {
            Turn::Step(step) => {
                let Some(planned) = self.entry.steps().get(step) else {
                    return Ok(Got::Bytes);
                };
                match &planned.action {
                    Action::Send(send) => {
                        let at = self.write(bench, send.send.as_bytes())?;
                        self.capture.sent(step, send.send.as_bytes(), at);
                    }
                    Action::Inject(inject) => return self.inject(bench, step, inject, boot),
                    Action::ExpectRegion(expect) => self.await_region(step, expect, now),
                }
            }
            Turn::Ask(step) => {
                let log = self.entry.system_log.as_ref();
                let bytes = log.map_or(&[][..], |log| log.send.as_bytes());
                let at = self.write(bench, bytes)?;
                let event = EventKind::LogRequest {
                    after_step: step,
                    bytes_base64: Base64(bytes.to_vec()),
                };
                record::add(&mut self.capture.events, at, received, event);
                *turn = Turn::Answer(step);
            }
            Turn::Answer(_) => {}
        }
        Ok(Got::Bytes)
    }

    /// Sends `bytes` to the console and takes the frames that arrived until it
    /// had them, so that what they show stands before the event of that time.
    fn write(&mut self, bench: &mut Bench, bytes: &[u8]) -> Result<Nanos, DeviceError> {
        let at = bench.console.send(bytes)?;
        self.look(bench, at);
        Ok(at)
    }

    /// Starts to wait for the region of `step` at `now`: every frame that
    /// arrived by then was taken.
    fn await_region(&mut self, step: usize, expect: &RegionStep, now: Nanos) {
        let received = self.capture.received();
        let event = EventKind::AwaitRegion { step };
        record::add(&mut self.capture.events, now, received, event);
        self.looks_until = now.saturating_add(Nanos::from_millis(expect.timeout_ms));
        if let Some(screen) = &mut self.beside.screen {
            screen.watcher.start(step, now.0);
        }
    }

    /// Sends the next report of `step` and waits for the board to take it,
    /// until `boot` at the latest, while it reads the console. The end of the
    /// cold boot when that gave a reason for it, or when the press of a hold was
    /// not taken, which leaves its release unsent. An injector that cannot tell
    /// whether the board took it is one that failed.
    fn inject(
        &mut self,
        bench: &mut Bench,
        step: usize,
        inject: &InjectStep,
        boot: Nanos,
    ) -> Result<Got, DeviceError> {
        let releases = self.release_at.take().is_some();
        let press = |key| (Report::Press(key), KeyAction::Press, Some(key));
        let release = |key| (Report::Release(key), KeyAction::Release, Some(key));
        let (report, action, key) = match inject.keys {
            Keys::Press(key) => press(key),
            Keys::Hold { key, .. } if !releases => press(key),
            Keys::Hold { key, .. } | Keys::Release(key) => release(key),
            Keys::ReleaseAll => (Report::ReleaseAll, KeyAction::ReleaseAll, None),
        };
        let received = self.capture.received();
        let sent_at = device(&mut bench.input, Role::Input)?.send(report)?;
        // The last frame before the key is the baseline of its picture.
        self.look(bench, sent_at);
        let event = EventKind::Inject {
            step,
            action,
            page: key.map(|key| key.page),
            usage: key.map(|key| key.usage),
            taken: Taken::Unknown,
            taken_at_ns: None,
            usb: None,
            injector_ns: None,
        };
        let index = record::add(&mut self.capture.events, sent_at, received, event);
        if let Some(screen) = &mut self.beside.screen
            && action == KeyAction::Press
        {
            screen.watcher.key_sent(step, sent_at.0);
        }
        let within = Nanos::from_millis(inject.taken_within_ms);
        let limit = boot.min(sent_at.saturating_add(within));
        let mut ended = self.unseen();
        let answer = loop {
            let asked = bench.clock.now();
            let until = limit.min(asked.saturating_add(SLICE));
            let answer = device(&mut bench.input, Role::Input)?.taken(until)?;
            let now = bench.clock.now();
            // Once the limit has passed, it is asked a last time.
            if answer.word != Word::None || asked >= limit || bench.interrupt.caught() {
                break possible(answer, sent_at..=now);
            }
            if now < limit {
                self.listen(bench, now, &mut ended);
            }
        };
        let at = match answer.word {
            Word::Taken(at) => Some(at).filter(|at| *at <= limit),
            Word::None | Word::Unknown(_) => None,
        };
        if let EventKind::Inject {
            taken,
            taken_at_ns,
            usb,
            injector_ns,
            ..
        } = &mut self.capture.events[index].event
        {
            *taken = match (at, &answer.word) {
                (Some(_), _) => Taken::Yes,
                (None, Word::Unknown(_)) => Taken::Unknown,
                (None, _) => Taken::No,
            };
            *taken_at_ns = at.map(|at| at.0);
            *usb = answer.usb;
            *injector_ns = answer.injector_ns.filter(|_| at.is_some());
        }
        if let Word::Unknown(doubt) = answer.word {
            return Err(DeviceError::new(Role::Input, doubt.detail()));
        }
        if let Some(reason) = ended {
            return Ok(Got::End(reason));
        }
        if let (Keys::Hold { ms, .. }, KeyAction::Press) = (inject.keys, action) {
            if at.is_none() && self.entry.after_failed_step == AfterFailedStep::End {
                return Ok(Got::End(match limit < boot {
                    true => EndReason::StepTimeout,
                    false => EndReason::BootTimeout,
                }));
            }
            self.release_at = Some(sent_at.saturating_add(Nanos::from_millis(ms)));
        }
        Ok(Got::Bytes)
    }

    /// Stops the loader if it was asked, then closes the console and the capture
    /// device, if they are open. The supply was switched off before: a loader can
    /// take seconds to stop.
    pub fn close(&mut self, bench: &mut Bench) {
        if self.loading {
            let stopped = device(&mut bench.loader, Role::UsbLoader);
            self.passed(stopped.and_then(|loader| loader.stop()));
        }
        self.capture.close(&mut *bench.console);
        let screen = self.beside.screen.as_mut();
        if screen.is_some_and(|screen| std::mem::take(&mut screen.is_open)) {
            let closed =
                device(&mut bench.capture, Role::Capture).and_then(|capture| capture.close());
            self.passed(closed);
        }
    }

    /// What the cold boot, number `number` of entry `index`, recorded.
    pub fn finish(self, index: usize, number: usize) -> Recorded {
        let Capture {
            events,
            bytes,
            index: chunks,
            matcher,
            ..
        } = self.capture;
        let progress = matcher.progress(&events, &|_, _| None);
        let measuring = self.beside.measuring;
        let (measurements, samples) = measuring.finish(&progress, &events, index, number);
        let display = self.beside.screen.map(|screen| screen.finish(&events));
        Recorded {
            events,
            bytes,
            index: chunks,
            display,
            measurements,
            samples,
        }
    }
}

/// What an injector said by the end of `wait`, which began when the report was
/// sent. Its word that the board took the report is no word when that cannot
/// be so, and after a bus reset the board has got at least that far.
fn possible(answer: Answer, wait: RangeInclusive<Nanos>) -> Answer {
    let detail = match answer.word {
        Word::Taken(at) if !wait.contains(&at) => {
            "the injector says that the board took the report at a time outside the wait for it"
        }
        Word::Taken(_) if answer.usb == Some(UsbState::Detached) => {
            "the injector says that the board took the report while the keyboard was disconnected"
        }
        Word::Unknown(Doubt::BusReset) if answer.usb != Some(UsbState::Configured) => {
            let usb = Some(UsbState::Reset);
            return Answer { usb, ..answer };
        }
        _ => return answer,
    };
    Answer {
        word: Word::Unknown(Doubt::Other(detail.into())),
        ..answer
    }
}

/// How the run waits for a time between two readings of the supply.
pub type Wait<'w> = &'w mut dyn FnMut(&mut Bench, &mut Vec<Event>, Nanos) -> Nanos;
