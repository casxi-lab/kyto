//! The flow of a run. Before any power command, the payload of every entry
//! is checked from its source files, then staged and checked as staged; a
//! payload that breaks a rule refuses the run. The run then switches the
//! supply off, and once readings confirm it, runs the entries in order. For
//! each cold boot it takes the steps of the board description in their
//! order: publishing the entry's payload and checking the copy that the
//! board is served, for the first cold boot of the entry; waiting the off
//! interval from the last off confirmation; setting the signals of the
//! board; opening the console and, for an entry that looks at the display,
//! the capture device; switching the supply on, confirmed by readings. A
//! [`Boot`] then takes the steps of the entry until the cold boot ends, and
//! the run switches the supply off, confirmed by readings, after every cold
//! boot that started, and closes the console. On a bench with an injector,
//! its keyboard is disconnected before every power off. A cold boot that does
//! not pass ends its entry, and a fault ends the run; when readings did not
//! confirm the last power off, the run switches the supply off once more
//! first.
//!
//! The steps that serve more than one cold boot are functions of their own,
//! which the flow and the commands call: [`check_sources`] and
//! [`prepare_entry`] before any power command, [`publish_entry`], and
//! [`switch_confirmed`] with [`power_off_confirmed`] and
//! [`readings_confirm`].
//!
//! Every wait, timeout and time comes from the bench clock, and the flow
//! ends a cold boot at its deadline whatever the console reports. The rules
//! that judge what happened are those of `kyto_bench_core`, which a reader of
//! the receipt calls again on what it records.
//!
//! An interrupt that the bench catches stops the run: before the first
//! power command, at once, even when staging refused the run; after it,
//! once the cold boot under way has been switched off as usual, and the
//! supply is switched off once more.

use std::panic::{self, AssertUnwindSafe};

use kyto_bench_core::board::Step;
use kyto_bench_core::digest::Sha256;
use kyto_bench_core::display::was_locked;
use kyto_bench_core::instance::{Confirmation, Parameters, PinnedFile};
use kyto_bench_core::names::PayloadName;
use kyto_bench_core::payload::{self, digests};
use kyto_bench_core::power::{self, Confirming};
use kyto_bench_core::receipt::{
    Command, EntryRecord, Event, EventKind, Outcome, Receipt, Refusal, Verdict,
};
use kyto_bench_core::steps::Keys;
use kyto_bench_core::verdict;

use crate::assemble;
use crate::boot::{self, Boot, Wait};
use crate::device::{DeviceError, Nanos, PowerState, Role};
use crate::env::{Bench, Env};
use crate::gate::WriteGate;
use crate::inputs::Inputs;
use crate::measure::SamplesFile;
use crate::record;

/// Why a run gave no receipt.
#[derive(Debug, PartialEq, Eq)]
pub enum NoReceipt {
    /// An input error, before any device was used: the nonce or the bench
    /// could not be had.
    Input(String),
    /// An interrupt stopped the run. One that came after the run's first
    /// power command switched the supply off once more.
    Interrupted,
}

/// What a run gave: its receipt, refused or judged, and the files of samples
/// that the receipt names.
#[derive(Debug)]
pub struct Ran {
    pub receipt: Receipt,
    pub samples: Vec<SamplesFile>,
}

/// Runs the plan of `inputs` on the bench that `env` opens and returns what
/// it gave, or why it gave no receipt.
pub fn run(env: &dyn Env, inputs: &Inputs) -> Result<Ran, NoReceipt> {
    let refused = |receipt, refusal| {
        let (receipt, samples) = (assemble::refused(receipt, refusal), Vec::new());
        Ok(Ran { receipt, samples })
    };
    let nonce = env.nonce().map_err(NoReceipt::Input)?;
    let mut receipt = assemble::start(inputs, nonce, env.tool());
    let mut sources = Vec::new();
    for (index, entry) in inputs.plan.entries.iter().enumerate() {
        let read = inputs.sources(entry);
        if let Err(refusal) = check_sources(inputs, index, &read, &mut receipt.entries[index]) {
            return refused(receipt, refusal);
        }
        sources.push(read);
    }
    let (board, instance) = (&inputs.board, &inputs.instance);
    let open = env.open_bench(board, instance, &inputs.instance_dir);
    let mut bench = open.map_err(NoReceipt::Input)?;
    check_keys(inputs, &bench).map_err(NoReceipt::Input)?;
    let prepared = sources
        .into_iter()
        .enumerate()
        .try_for_each(|(index, read)| {
            let record = &mut receipt.entries[index];
            prepare_entry(env, inputs, &mut bench, index, read, record)
        });
    if bench.interrupt.caught() {
        env.say("the run was interrupted before its first power command");
        return Err(NoReceipt::Interrupted);
    }
    if let Err(refusal) = prepared {
        return refused(receipt, refusal);
    }
    let (off_at, released, locked, interrupted) = (None, false, false, false);
    let mut flow = Flow {
        env,
        inputs,
        bench,
        receipt,
        samples: Vec::new(),
        off_at,
        released,
        locked,
        interrupted,
    };
    // A run that unwinds, or that an interrupt stops, leaves the supply
    // off, as far as the devices let it.
    let ran = panic::catch_unwind(AssertUnwindSafe(|| flow.run_entries()));
    // An interrupt caught after the run's last check of it counts too.
    flow.interrupted |= flow.bench.interrupt.caught();
    if ran.is_err() || flow.interrupted {
        let why = match ran {
            Err(_) => "the run stopped",
            Ok(()) => "the run was interrupted",
        };
        let (parameters, bench) = (instance.parameters(), &mut flow.bench);
        let off = || abort_off(env, bench, parameters, &mut Vec::new(), why);
        // The power off was sent before the driver of a meter can stop it.
        if panic::catch_unwind(AssertUnwindSafe(off)).is_err() {
            env.say(&format!("{why}; readings did not confirm the power off"));
        }
    }
    match ran {
        Err(panic) => panic::resume_unwind(panic),
        Ok(()) if flow.interrupted => Err(NoReceipt::Interrupted),
        Ok(()) => Ok(Ran {
            receipt: assemble::finish(flow.receipt),
            samples: flow.samples,
        }),
    }
}

/// Checks that the injector of `bench` can send every key of the plan.
fn check_keys(inputs: &Inputs, bench: &Bench) -> Result<(), String> {
    let Some(input) = &bench.input else {
        return Ok(());
    };
    for entry in &inputs.plan.entries {
        for step in entry.steps() {
            let key = match step.inject().map(|inject| inject.keys) {
                Some(Keys::Press(key) | Keys::Release(key) | Keys::Hold { key, .. }) => key,
                Some(Keys::ReleaseAll) | None => continue,
            };
            if !input.sends(key) {
                let (name, page, usage) = (&entry.name, key.page, key.usage);
                return Err(format!(
                    "entry {name}: the injector cannot send the usage {usage:#04x} of the page \
                     {page:#04x}"
                ));
            }
        }
    }
    Ok(())
}

/// Switches the supply off once more after a run stopped with the board
/// perhaps on, records it in `events`, and says on standard error, after
/// `why`, whether readings confirmed it.
fn abort_off(
    env: &dyn Env,
    bench: &mut Bench,
    parameters: &Parameters,
    events: &mut Vec<Event>,
    why: &str,
) {
    let off = power_off_confirmed(bench, parameters, events, 0);
    let not = if off.is_some() { "" } else { "not " };
    env.say(&format!("{why}; readings did {not}confirm the power off"));
}

/// Records the source files `read` of entry `index` of `inputs` in `record`
/// and checks them: [`payload::check_entry`].
pub fn check_sources(
    inputs: &Inputs,
    index: usize,
    read: &[Option<Vec<u8>>],
    record: &mut EntryRecord,
) -> Result<(), Refusal> {
    let (board, entry) = (&inputs.board, &inputs.plan.entries[index]);
    let files = &mut record.payload.files;
    for (file, bytes) in files.iter_mut().zip(read) {
        file.bytes = bytes.as_ref().map(|bytes| bytes.len() as u64);
        file.source_sha256 = bytes.as_deref().map(Sha256::of);
    }
    let sources = digests(files, |file| file.source_sha256.as_ref());
    let refused = |name: &PayloadName| {
        let at = files.iter().position(|file| &file.name == name)?;
        payload::refused_property(board, name, read[at].as_deref()?)
    };
    let identity = &inputs.instance.parameters().identity;
    let payload = inputs.payload(entry);
    payload::check_entry(index, board, entry, identity, payload, &sources, &refused)
}

/// Stages the source files `read` of entry `index` of `inputs` on the
/// delivery device of `bench`, through the write gate of the entry, reads
/// the staged copy back into `record` and checks it:
/// [`payload::check_staged`]. A payload that the gate refuses, and a failure
/// of the device, leave the copy unread, and `env` says why.
pub fn prepare_entry(
    env: &dyn Env,
    inputs: &Inputs,
    bench: &mut Bench,
    index: usize,
    read: Vec<Option<Vec<u8>>>,
    record: &mut EntryRecord,
) -> Result<(), Refusal> {
    let entry = &inputs.plan.entries[index];
    let payload = inputs.payload(entry);
    let files: Vec<(PayloadName, Vec<u8>)> = payload
        .iter()
        .zip(read)
        .map(|(file, bytes)| (file.name.clone(), bytes.unwrap_or_default()))
        .collect();
    let delivery = &mut *bench.delivery;
    let report = |error: &dyn std::fmt::Display| {
        env.say(&format!("staging the payload of {}: {error}", entry.name));
    };
    match WriteGate::new(&entry.writes, &inputs.board).stage(delivery, &files) {
        Ok(generation) => {
            record.payload.generation = Some(generation);
            for file in &mut record.payload.files {
                match delivery.read_staged(&generation, &file.name) {
                    Ok(bytes) => file.staged_sha256 = Some(Sha256::of(&bytes)),
                    Err(error) => report(&error),
                }
            }
        }
        Err(error) => report(&error),
    }
    let staged = digests(&record.payload.files, |file| file.staged_sha256.as_ref());
    payload::check_staged(index, payload, &staged)
}

/// Makes the board served the staged generation of `record`, the record of
/// an entry whose payload is `payload`, and reads the served copy back into
/// it, with an event for the switch and for each failure; whether every file
/// of the copy has the SHA-256 of the payload ([`payload::check_served`]).
pub fn publish_entry(bench: &mut Bench, payload: &[PinnedFile], record: &mut EntryRecord) -> bool {
    let events = &mut record.events;
    let Some(generation) = record.payload.generation else {
        return false;
    };
    match bench.delivery.switch_to(&generation) {
        Ok(_) => {
            let switch = EventKind::Switch { generation };
            record::add(events, bench.clock.now(), 0, switch);
        }
        Err(error) => {
            record::failed(events, bench.clock.now(), 0, &error);
            return false;
        }
    }
    for file in &mut record.payload.files {
        match bench.delivery.read_served(&file.name) {
            Ok(bytes) => file.served_sha256 = Some(Sha256::of(&bytes)),
            Err(error) => record::failed(events, bench.clock.now(), 0, &error),
        }
    }
    let served = digests(&record.payload.files, |file| file.served_sha256.as_ref());
    let checks = payload::check_served(payload, &served);
    checks.iter().all(|check| check.result == Outcome::Pass)
}

/// Sends `command` to the power switch of `bench`, recorded in `events`
/// after `received` bytes, and confirms it: [`readings_confirm`] from the
/// time it was sent; that time, when readings confirmed it.
pub fn switch_confirmed(
    bench: &mut Bench,
    confirmation: &Confirmation,
    command: Command,
    events: &mut Vec<Event>,
    received: u64,
) -> Option<Nanos> {
    switch(bench, confirmation, command, events, received, &mut idle)
}

/// Waits for `until` and does nothing meanwhile.
fn idle(bench: &mut Bench, _: &mut Vec<Event>, until: Nanos) -> Nanos {
    bench.clock.wait_until(until)
}

/// As [`switch_confirmed`], with `wait` between two readings.
fn switch(
    bench: &mut Bench,
    confirmation: &Confirmation,
    command: Command,
    events: &mut Vec<Event>,
    received: u64,
    wait: Wait<'_>,
) -> Option<Nanos> {
    let state = match command {
        Command::On => PowerState::On,
        Command::Off => PowerState::Off,
    };
    let sent = match bench.power.command(state) {
        Ok(sent) => sent,
        Err(error) => {
            record::failed(events, bench.clock.now(), received, &error);
            return None;
        }
    };
    let relay = bench.relay.clone();
    // What came before the command, and before each reading, stands before it.
    wait(bench, events, sent);
    record::add(events, sent, received, EventKind::Power { command, relay });
    confirm(bench, confirmation, command, sent, events, received, wait).then_some(sent)
}

/// Takes a reading every `poll_ms` of `confirmation` from `since` until
/// readings confirm `command` or its timeout has passed, each recorded in
/// `events` after `received` bytes; whether readings confirmed it. A
/// failure of the meter, recorded too, ends the readings.
pub fn readings_confirm(
    bench: &mut Bench,
    confirmation: &Confirmation,
    command: Command,
    since: Nanos,
    events: &mut Vec<Event>,
    received: u64,
) -> bool {
    confirm(
        bench,
        confirmation,
        command,
        since,
        events,
        received,
        &mut idle,
    )
}

/// As [`readings_confirm`], with `wait` between two readings.
fn confirm(
    bench: &mut Bench,
    confirmation: &Confirmation,
    command: Command,
    since: Nanos,
    events: &mut Vec<Event>,
    received: u64,
    wait: Wait<'_>,
) -> bool {
    let mut confirming = Confirming::new(confirmation, command, since.0);
    let (poll, mut next) = (Nanos::from_millis(confirmation.poll_ms), since);
    loop {
        next = wait(bench, events, next.saturating_add(poll));
        let reading = match bench.confirm.read() {
            Ok(reading) => reading,
            Err(error) => {
                record::failed(events, bench.clock.now(), received, &error);
                return false;
            }
        };
        let (quantity, micro) = (bench.confirm.quantity(), reading.micro);
        wait(bench, events, reading.at);
        let kind = EventKind::Reading { quantity, micro };
        record::add(events, reading.at, received, kind);
        if confirming.read(confirmation, quantity, micro, reading.at.0) {
            return true;
        }
        if next.0 >= confirming.deadline() {
            return false;
        }
    }
}

/// Switches the supply off and confirms it: [`switch_confirmed`] with
/// [`Command::Off`]. On a bench with an injector, its keyboard is
/// disconnected first ([`boot::disconnect`]); the supply is switched off whether or
/// not the injector said that it was, and also when its driver panics, which
/// is recorded as a failure of the injector.
pub fn power_off_confirmed(
    bench: &mut Bench,
    parameters: &Parameters,
    events: &mut Vec<Event>,
    received: u64,
) -> Option<Nanos> {
    if parameters.input.is_some() {
        let link = || boot::disconnect(bench, parameters, events, received);
        if panic::catch_unwind(AssertUnwindSafe(link)).is_err() {
            let error =
                DeviceError::new(Role::Input, "its driver stopped with an error of the tool");
            record::failed(events, bench.clock.now(), received, &error);
        }
    }
    let confirmation = &parameters.confirmation;
    switch_confirmed(bench, confirmation, Command::Off, events, received)
}

/// A run on an open bench.
struct Flow<'a> {
    env: &'a dyn Env,
    inputs: &'a Inputs,
    bench: Bench,
    receipt: Receipt,
    /// The files of samples so far.
    samples: Vec<SamplesFile>,
    /// When readings last confirmed the supply off, if they did after the
    /// last power command.
    off_at: Option<u64>,
    /// Whether nothing kept the keyboard of the injector connected before the
    /// first power command.
    released: bool,
    /// Whether the signal of the display was locked in a cold boot so far.
    locked: bool,
    /// Whether an interrupt stopped the run.
    interrupted: bool,
}

impl Flow<'_> {
    /// Whether an interrupt stopped the run: one that the bench caught
    /// stops it from now on.
    fn stop(&mut self) -> bool {
        self.interrupted |= self.bench.interrupt.caught();
        self.interrupted
    }

    /// Switches the supply off before the first entry, then runs the
    /// entries in order until one is a bench fault or an interrupt stops
    /// the run. When readings did not confirm the last power off, which
    /// only a fault leaves, the supply is switched off once more, recorded
    /// in the events of the entry.
    fn run_entries(&mut self) {
        let (inputs, mut start) = (self.inputs, Vec::new());
        let parameters = inputs.instance.parameters();
        power_off_confirmed(&mut self.bench, parameters, &mut start, 0);
        self.off_at = power::off_confirmed_at(&parameters.confirmation, &start);
        let detach = power::start_detach(&start);
        self.released =
            parameters.input.is_none() || detach.is_some_and(|check| check.result == Outcome::Pass);
        self.receipt.start.events = start;
        for (index, entry) in inputs.plan.entries.iter().enumerate() {
            for number in 0..entry.cold_boots as usize {
                if self.cold_boot(index, number) != Some(Verdict::Pass) {
                    break;
                }
            }
            if self.stop() {
                return;
            }
            if self.off_at.is_none() {
                let events = &mut self.receipt.entries[index].events;
                let why = "the supply was switched off again after a fault";
                abort_off(self.env, &mut self.bench, parameters, events, why);
            }
            let payload = inputs.payload(entry);
            verdict::close_entry(&mut self.receipt, index, payload, entry.cold_boots);
            if self.receipt.entries[index].verdict == Verdict::BenchFault {
                break;
            }
        }
    }

    /// Runs cold boot `number` of entry `index` and records it; its verdict,
    /// or `None` when it could not start: the supply was not confirmed off,
    /// the injector did not say that its keyboard was disconnected before the
    /// first power command, or the payload could not be served or an
    /// interrupt came before any step of the cold boot was recorded. An
    /// interrupt takes no further step, and the supply of a cold boot that
    /// started is switched off.
    fn cold_boot(&mut self, index: usize, number: usize) -> Option<Verdict> {
        let (inputs, off_at) = (self.inputs, self.off_at.filter(|_| self.released)?);
        let (board, entry) = (&inputs.board, &inputs.plan.entries[index]);
        let parameters = inputs.instance.parameters();
        let mut boot = Boot::new(inputs, entry, &self.bench);
        let mut on = None;
        for step in &board.cold_boot.order {
            if self.stop() {
                break;
            }
            let bench = &mut self.bench;
            let done = match step {
                Step::Publish => {
                    let record = &mut self.receipt.entries[index];
                    number > 0 || publish_entry(bench, inputs.payload(entry), record)
                }
                Step::WaitOffInterval => {
                    let interval = Nanos::from_millis(board.cold_boot.off_interval_ms);
                    boot.wait(bench, Nanos(off_at).saturating_add(interval))
                }
                Step::OpenConsole => boot.open(bench),
                Step::SetSignals => boot.set_signals(bench),
                Step::PowerOn => {
                    let confirmation = &parameters.confirmation;
                    // Nothing is switched on once the capture device failed.
                    if boot.ask_server(bench) && boot.wait(bench, Nanos(0)) {
                        on = boot.with_waits(bench, |bench, events, wait| {
                            switch(bench, confirmation, Command::On, events, 0, wait)
                        });
                    }
                    on.is_some()
                }
            };
            if !done {
                break;
            }
        }
        if boot.capture.events.is_empty() {
            return None;
        }
        let generation = self.receipt.entries[index].payload.generation;
        if let Some(on) = on
            && let Some(reason) = boot.run(&mut self.bench, on, generation)
        {
            boot.capture.event(EventKind::End { reason });
        }
        // The cold boot has ended, however long the loader takes to stop.
        boot.unload(&mut self.bench);
        let received = boot.capture.received();
        let events = &mut boot.capture.events;
        power_off_confirmed(&mut self.bench, parameters, events, received);
        boot.close(&mut self.bench);
        let mut recorded = boot.finish(index, number);
        self.samples.append(&mut recorded.samples);
        let record = assemble::cold_boot(inputs, entry, number, recorded, off_at, self.locked);
        self.off_at = power::off_confirmed_at(&parameters.confirmation, &record.events);
        self.locked |= was_locked(&record.events);
        let verdict = record.verdict;
        self.receipt.entries[index].cold_boots.push(record);
        Some(verdict)
    }
}
