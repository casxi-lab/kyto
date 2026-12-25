//! Fuzz tests of the injector's decisions: a fixed number of sequences of
//! commands, bus events, faults and waits, from a fixed seed, against a model
//! of the chip and of the board. A sequence that fails is named by its index.

mod common;

use std::collections::{BTreeMap, BTreeSet};

use common::{A, MS, start};
use injector_logic::{
    BusEvent, Injector, Input, LAPSE_US, OFF_US, Outcome, Output, RELEASE_US, Start,
};
use kyto_link::{
    Answer, Cause, Command, CommandKind, Faults, Frames, KeyReport, MAX_FRAME, Reason, Release,
    Reply, Reset, Usb, Why, decode, encode,
};

const SEED: u64 = 0x6b79_746f_2d69_6e6a;

/// The number of sequences, the most steps of one, and how many of them have to
/// give a report to the board at least.
const SEQUENCES: u64 = 200_000;
const STEPS: usize = 64;
const WITH_REPORTS: u64 = SEQUENCES / 4;

/// A SplitMix64 generator.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ z >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ z >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ z >> 31
    }

    fn below(&mut self, end: u64) -> u64 {
        self.next() % end
    }

    fn one_in(&mut self, times: u64) -> bool {
        self.below(times) == 0
    }

    fn of<T: Copy>(&mut self, all: &[T]) -> T {
        all[self.below(all.len() as u64) as usize]
    }
}

/// A report of a `keys` command after it was given to the USB controller.
struct Sent {
    /// The time that the board has for it is over then.
    due: u64,
    /// Whether the bus did not run at some time since.
    bus_stopped: bool,
}

/// The chip and the board, as the firmware would see them.
struct Model {
    injector: Injector,
    /// What the board and the line do with a report that is taken back.
    chance: Rng,
    now: u64,
    /// Whether the pull-up is on, and whether it does what it is told.
    pull_up: bool,
    stuck: bool,
    /// Whether the pull-up is to be on.
    wanted: bool,
    /// The time by which it has to go off after a `detach`.
    off_by: Option<u64>,
    /// The time since which it is off.
    off_since: u64,
    /// Whether there was a fault, and whether it was given as one.
    faulted: bool,
    told: bool,
    /// The times of the commands that counted as signs of life.
    signs: Vec<u64>,
    frames: Frames,
    /// How far the board got with the keyboard.
    usb: Usb,
    /// The report in the buffer of the USB controller.
    buffer: Option<(u32, KeyReport)>,
    /// The reports of `keys` commands, by their tickets.
    sent: BTreeMap<u32, Sent>,
    /// The report that the board took last.
    held: KeyReport,
    /// The data packet, DATA0 or DATA1, of the next report, and the one that the
    /// board waits for: it acknowledges another one and drops it.
    device: bool,
    board: bool,
    /// What the board held when the pull-up went off, by the time.
    ends: BTreeMap<u64, KeyReport>,
    /// The session that the injector opened last.
    session: u32,
    /// The `keys` commands whose reports have no word yet, with their tickets.
    open: BTreeMap<u16, u32>,
    /// Those that waited when the host or a lapse began to disconnect the
    /// keyboard, which get no word, and those of which only the injector knows
    /// whether that or a fault came first.
    silent: BTreeSet<u16>,
    either: BTreeSet<u16>,
    /// The ticket of the last word that the host read.
    word: u32,
    /// The commands but `detach` that were not dropped and have no answer yet.
    unanswered: BTreeMap<u16, CommandKind>,
    /// The tickets that the board took, with the times.
    taken: BTreeMap<u32, u64>,
    sequence: u16,
    restarted: bool,
    seen: Seen,
}

/// What the sequences reached.
#[derive(Default)]
struct Seen {
    reasons: BTreeSet<Reason>,
    whys: BTreeSet<Why>,
    ends: BTreeSet<(Cause, Release)>,
    replies: BTreeSet<u8>,
    outputs: BTreeSet<u8>,
    /// How many of them gave the report of a `keys` command to the board.
    with_reports: u64,
}

impl Model {
    fn new(rng: &mut Rng, seen: Seen) -> Model {
        // Now and then the pull-up did not go off at the start.
        let pull_up = rng.one_in(64);
        let mut model = Model {
            injector: Injector::new(Start {
                pull_up,
                ..start(1, rng.of(Reset::ALL))
            }),
            chance: Rng(rng.next()),
            now: 0,
            pull_up,
            stuck: pull_up && rng.one_in(2),
            wanted: false,
            off_by: None,
            off_since: 0,
            faulted: pull_up,
            told: pull_up,
            signs: Vec::new(),
            frames: Frames::Stopped,
            usb: Usb::Detached,
            buffer: None,
            sent: BTreeMap::new(),
            held: KeyReport::NONE,
            device: false,
            board: false,
            ends: BTreeMap::new(),
            session: 0,
            open: BTreeMap::new(),
            silent: BTreeSet::new(),
            either: BTreeSet::new(),
            word: 0,
            unanswered: BTreeMap::new(),
            taken: BTreeMap::new(),
            sequence: 0,
            restarted: false,
            seen,
        };
        model.read();
        model
    }

    /// Gives an input and carries out what comes back.
    fn give(&mut self, input: Input) {
        let is_fault = match input {
            Input::Fault(faults) => !faults.is_none(),
            Input::PullUp(on) => on != self.wanted,
            _ => false,
        };
        self.faulted |= is_fault;
        match input {
            Input::Fault(_) => self.told |= is_fault,
            Input::Command(_, Command::Detach) if self.wanted && self.off_by.is_none() => {
                self.off_by = Some(self.now + RELEASE_US);
            }
            Input::Bus(BusEvent::Frames(frames)) if self.pull_up => {
                self.frames = frames;
                if let Some((ticket, _)) = self.buffer
                    && let Some(sent) = self.sent.get_mut(&ticket)
                {
                    sent.bus_stopped |= frames != Frames::Running;
                }
            }
            _ => {}
        }
        let before = self.injector.state(self.now);
        let last = self.sequence_that_waits();
        let told = self.told;
        let waited = self.buffer.map(|(ticket, _)| ticket);
        self.carry_out(input);
        if let Input::Command(sequence, command) = input
            && command != Command::Detach
            && self.injector.state(self.now).dropped == before.dropped
        {
            self.unanswered.insert(sequence, command.kind());
        }
        // The keyboard began to be disconnected while a report waited.
        if before.waiting
            && before.session != 0
            && self.injector.state(self.now).session == 0
            && let Some(sequence) = last
        {
            if is_fault || self.told != told {
                self.either.insert(sequence);
            } else {
                self.silent.insert(sequence);
            }
        }
        assert!(self.off_by.is_none_or(|by| self.now < by));
        if !self.restarted {
            assert!(self.wanted || !self.pull_up);
            assert!(!self.wanted || !self.faulted, "on after a fault");
            let state = self.injector.state(self.now);
            assert_eq!(state.usb, self.usb);
            // What a limit asks for is not lost, whatever comes with it: the
            // report whose time is over is taken back, and while the keyboard is
            // being disconnected there is one that the board has to take.
            let ticket = self.buffer.map(|(ticket, _)| ticket);
            if state.session != 0 && ticket == waited {
                let sent = ticket.and_then(|ticket| self.sent.get(&ticket));
                assert!(sent.is_none_or(|sent| self.now < sent.due));
            }
            assert!(!self.wanted || state.session != 0 || ticket.is_some());
        }
    }

    /// The number of the last `keys` command whose report went out.
    fn sequence_that_waits(&self) -> Option<u16> {
        let last = self.open.iter().max_by_key(|(_, ticket)| **ticket);
        last.map(|(sequence, _)| *sequence)
    }

    fn carry_out(&mut self, input: Input) {
        let mut next = Some(input);
        while let Some(input) = next.take() {
            let Some(output) = self.injector.handle(self.now, input) else {
                break;
            };
            self.seen.outputs.insert(match output {
                Output::Connect => 0,
                Output::Submit { .. } => 1,
                Output::TakeBack { .. } => 2,
                Output::Disconnect => 3,
                Output::Restart => 4,
            });
            next = match output {
                Output::Connect => {
                    // Only an `attach` of the open session connects.
                    let Input::Command(_, Command::Attach { session }) = input else {
                        panic!("{input:?} connected the keyboard");
                    };
                    assert_ne!(session, 0);
                    assert_eq!(session, self.session);
                    assert!(!self.pull_up);
                    assert!(!self.told, "after a fault");
                    assert!(self.now >= self.off_since + OFF_US, "too soon");
                    self.wanted = true;
                    self.usb = Usb::Attached;
                    if self.chance.one_in(64) {
                        // The firmware found one while it set the device up.
                        Some(self.fault(Faults::LINE_STATE))
                    } else {
                        self.pull_up = !self.stuck;
                        self.faulted |= self.stuck;
                        Some(Input::PullUp(self.pull_up))
                    }
                }
                Output::Submit { ticket, report } => {
                    assert!(self.pull_up);
                    assert_eq!(self.usb, Usb::Configured);
                    assert_eq!(self.buffer, None, "a report is still in the buffer");
                    assert!(report.is_valid());
                    // Else it is the one without keys, which may also come with a
                    // command that is refused.
                    if let Input::Command(sequence, Command::Keys { within_ms, .. }) = input
                        && self.injector.state(self.now).session != 0
                    {
                        self.open.insert(sequence, ticket);
                        let sent = Sent {
                            due: self.now + u64::from(within_ms) * MS,
                            bus_stopped: self.frames != Frames::Running,
                        };
                        self.sent.insert(ticket, sent);
                        self.signs.push(self.now);
                    } else {
                        assert_eq!(report, KeyReport::NONE);
                    }
                    // Now and then the board did something before it is written.
                    if self.chance.one_in(16) {
                        Some(self.disturb())
                    } else {
                        self.buffer = Some((ticket, report));
                        None
                    }
                }
                Output::TakeBack { ticket } => {
                    let buffer = self.buffer.take().expect("a report to take back");
                    assert_eq!(buffer.0, ticket);
                    // Now and then the board took it at the last moment, it or
                    // its acknowledgment got lost, the board did something else in
                    // between, or the controller hangs.
                    Some(match self.chance.below(64) {
                        0 => self.fault(Faults::CONTROLLER),
                        1..4 => self.disturb(),
                        4..16 => self.take(buffer),
                        16..32 => {
                            if self.chance.one_in(2) {
                                self.get(buffer, self.now);
                            }
                            self.device = self.chance.one_in(2);
                            Input::Report(ticket, Outcome::Unacknowledged)
                        }
                        _ => Input::Report(ticket, Outcome::Returned),
                    })
                }
                Output::Disconnect => {
                    if self.wanted {
                        self.off_since = self.now;
                    }
                    self.frames = Frames::Stopped;
                    self.usb = Usb::Detached;
                    self.wanted = false;
                    self.off_by = None;
                    self.pull_up = self.pull_up && self.stuck;
                    self.buffer = None;
                    // To the board the keyboard is gone, and its keys with it.
                    let held = std::mem::replace(&mut self.held, KeyReport::NONE);
                    self.ends.insert(self.now, held);
                    Some(Input::PullUp(self.pull_up))
                }
                Output::Restart => {
                    assert!(self.pull_up && self.stuck);
                    self.restarted = true;
                    None
                }
            };
        }
    }

    /// The firmware finds a fault while it carries out an output.
    fn fault(&mut self, fault: Faults) -> Input {
        self.faulted = true;
        self.told = true;
        Input::Fault(fault)
    }

    /// The board gets a report.
    fn get(&mut self, (ticket, report): (u32, KeyReport), at: u64) {
        if self.device == self.board {
            self.held = report;
            self.taken.insert(ticket, at);
            self.board = !self.board;
        }
    }

    /// The board gets a report, and its acknowledgment arrives. The firmware sees
    /// it a little later.
    fn take(&mut self, buffer: (u32, KeyReport)) -> Input {
        let taken_us = self.now.saturating_sub(self.chance.below(MS));
        self.get(buffer, taken_us);
        self.device = !self.device;
        Input::Report(buffer.0, Outcome::Taken { taken_us })
    }

    /// The board does something on the bus that ends a report.
    fn disturb(&mut self) -> Input {
        let event = self.chance.of(&[
            BusEvent::Reset,
            BusEvent::Configured,
            BusEvent::Deconfigured,
        ]);
        self.bus(event)
    }

    /// The board does something on the bus.
    fn bus(&mut self, event: BusEvent) -> Input {
        if self.pull_up && !matches!(event, BusEvent::Frames(_)) {
            self.buffer = None;
            self.usb = match event {
                BusEvent::Reset => Usb::Reset,
                // It belongs to a keyboard that was connected before.
                _ if self.usb == Usb::Attached => Usb::Attached,
                BusEvent::Configured => {
                    // The next report is DATA0 again, also after a halt, but
                    // not yet while it lasts.
                    self.device = false;
                    self.board = false;
                    Usb::Configured
                }
                _ => Usb::Reset,
            };
        }
        Input::Bus(event)
    }

    /// One step: something happens after some time.
    fn step(&mut self, rng: &mut Rng) {
        self.now += match rng.below(16) {
            0..13 => rng.below(20) * MS,
            13 | 14 => rng.below(300) * MS,
            _ => rng.below(1_200) * MS,
        };
        if rng.one_in(3) {
            self.give(Input::Tick);
        }
        if self.restarted {
            return;
        }
        let input = match rng.below(16) {
            // Most boards configure a keyboard that they see.
            _ if self.wanted && self.usb != Usb::Configured && rng.one_in(2) => {
                self.bus(match self.usb {
                    Usb::Attached => BusEvent::Reset,
                    _ if self.frames != Frames::Running => BusEvent::Frames(Frames::Running),
                    _ => BusEvent::Configured,
                })
            }
            0..8 => {
                self.sequence = self.sequence % 0xffff + 1;
                let command = self.command(rng);
                Input::Command(self.sequence, command)
            }
            8..11 if self.buffer.is_some() => {
                let buffer = self.buffer.take().unwrap();
                self.take(buffer)
            }
            // The word on a report from before.
            8 if !self.taken.is_empty() => {
                let tickets: Vec<u32> = self.taken.keys().copied().collect();
                let taken_us = self.now;
                Input::Report(rng.of(&tickets), Outcome::Taken { taken_us })
            }
            11 | 12 => self.bus(rng.of(&[
                BusEvent::Reset,
                BusEvent::Configured,
                BusEvent::Deconfigured,
                BusEvent::Frames(Frames::Running),
                BusEvent::Frames(Frames::Stopped),
                BusEvent::Frames(Frames::Suspended),
            ])),
            // The pull-up goes on by itself.
            10 if rng.one_in(64) => {
                self.pull_up = true;
                Input::PullUp(true)
            }
            14 if rng.one_in(16) => Input::Fault(rng.of(&[
                Faults::NONE,
                Faults::LINE_STATE,
                Faults::WATCHDOG_SCOPE,
                Faults::WATCHDOG_PAUSE,
                Faults::PULL_UP,
                Faults::CONTROLLER,
            ])),
            15 => {
                self.stuck = rng.one_in(64);
                Input::BadFrame
            }
            _ => Input::PullUp(self.pull_up),
        };
        self.give(input);
        if let Input::Command(_, Command::Open { session }) = input
            && self.injector.state(self.now).session == session
        {
            self.session = session;
        }
        if !rng.one_in(4) {
            self.read();
        }
    }

    /// A command, most often one that can be carried out.
    fn command(&self, rng: &mut Rng) -> Command {
        let state = self.injector.state(self.now);
        let session = match rng.below(16) {
            0 => rng.below(3) as u32,
            _ if self.session == 0 => 1 + rng.below(2) as u32,
            _ => self.session,
        };
        let report = rng.of(&[
            A,
            A,
            KeyReport::NONE,
            KeyReport {
                modifiers: 2,
                keys: [0; 6],
            },
            KeyReport {
                modifiers: 0,
                keys: [1; 6],
            },
        ]);
        let keys = Command::Keys {
            session,
            within_ms: rng.of(&[0, 1, 50, 100, 1_000, 0xffff]),
            report,
        };
        match rng.below(12) {
            0 => Command::Detach,
            1 => Command::Status,
            2 => Command::Identify,
            3 | 4 => Command::Beat { session },
            _ if state.session == 0 => Command::Open { session },
            5 => Command::Open { session },
            7 if state.usb == Usb::Detached => keys,
            _ if state.usb == Usb::Detached => Command::Attach { session },
            6 => Command::Attach { session },
            _ => keys,
        }
    }

    /// Reads what the injector says, and checks it against the model.
    fn read(&mut self) {
        let mut lapses = Vec::new();
        let mut open = Vec::new();
        // All that is read here waited together.
        let mut others = false;
        while let Some((sequence, answer)) = self.injector.next_answer() {
            let Answer { reply, state } = answer;
            let mut frame = [0; MAX_FRAME];
            let line = encode(sequence, &answer, &mut frame);
            self.seen.replies.insert(match reply {
                Reply::Identity(_) => 0,
                Reply::Done { .. } => 1,
                Reply::Refused { .. } => 2,
                Reply::Taken { .. } => 3,
                Reply::NotTaken { .. } => 4,
                Reply::Detached { .. } => 5,
                Reply::Started => 6,
            });
            assert_eq!(decode(&line[..line.len() - 1]), Ok((sequence, answer)));
            assert!(state.now_us <= self.now);
            if state.session != 0 {
                open.push(state.now_us);
            }
            let of = match reply {
                Reply::Identity(_) => Some(CommandKind::Identify),
                Reply::Done { command, .. } | Reply::Refused { command, .. } => Some(command),
                _ => None,
            };
            if of.is_some() {
                assert_eq!(self.unanswered.remove(&sequence), of, "{sequence}");
            }
            if matches!(reply, Reply::Taken { .. } | Reply::NotTaken { .. }) {
                assert!(!others, "a word on a report comes after another packet");
                assert!(!self.silent.contains(&sequence), "a word on {sequence}");
                let ticket = self.open[&sequence];
                assert!(ticket > self.word, "the words are out of order");
                self.word = ticket;
            } else {
                others = true;
            }
            match reply {
                Reply::Done {
                    command: CommandKind::Open | CommandKind::Attach | CommandKind::Beat,
                    received_us,
                } => self.signs.push(received_us),
                Reply::Refused { reason, .. } => {
                    self.seen.reasons.insert(reason);
                }
                Reply::Taken { taken_us } => {
                    let ticket = self.open.remove(&sequence).expect("no word on it yet");
                    assert_eq!(self.taken.get(&ticket), Some(&taken_us), "{ticket}");
                }
                Reply::NotTaken { why, .. } => {
                    self.seen.whys.insert(why);
                    let ticket = self.open.remove(&sequence).expect("no word on it yet");
                    assert!(
                        why == Why::Unacknowledged || !self.taken.contains_key(&ticket),
                        "the board took {ticket}"
                    );
                    let sent = &self.sent[&ticket];
                    match why {
                        // The board is blamed only when the bus ran all the time.
                        Why::NotAsked | Why::BusStopped => {
                            assert_eq!(sent.bus_stopped, why == Why::BusStopped);
                            assert!(state.now_us >= sent.due);
                        }
                        Why::ControllerFault => assert!(self.faulted),
                        _ => {}
                    }
                }
                Reply::Detached {
                    cause,
                    release,
                    since_us,
                } => {
                    self.seen.ends.insert((cause, release));
                    match cause {
                        Cause::Asked => {}
                        Cause::Lapse => lapses.push(since_us),
                        Cause::Fault => assert!(self.faulted),
                    }
                    if release != Release::NotConfirmed {
                        assert_eq!(self.ends[&state.now_us], KeyReport::NONE);
                    }
                    assert!(!state.pull_up);
                    assert_eq!((state.usb, state.session), (Usb::Detached, 0));
                    assert_eq!(state.frames, Frames::Stopped);
                }
                _ => {}
            }
        }
        // The host was silent for so long. A command at the time of the lapse
        // comes after it.
        for lapse in lapses {
            let mut signs = self.signs.iter();
            assert!(!signs.any(|&sign| sign < lapse && lapse < sign + LAPSE_US));
        }
        // And no session outlives its last sign of life.
        for at in open {
            let mut signs = self.signs.iter();
            assert!(signs.any(|&sign| sign <= at && at < sign + LAPSE_US));
        }
    }

    /// The host falls silent: the pull-up goes off by itself.
    fn end(&mut self) {
        let end = self.now + LAPSE_US + RELEASE_US;
        while self.now < end && !self.restarted {
            self.now += 10 * MS;
            self.give(Input::Tick);
        }
        self.read();
        if self.restarted {
            return;
        }
        assert!(!self.pull_up);
        assert_eq!(self.unanswered, BTreeMap::new());
        // Only a report that waited when the keyboard was disconnected has none.
        for sequence in self.open.keys() {
            assert!(self.silent.contains(sequence) || self.either.contains(sequence));
        }
        assert_eq!(self.injector.state(self.now).session, 0);
    }
}

#[test]
fn no_sequence_breaks_the_rules_of_the_injector() {
    let mut seen = Seen::default();
    for index in 0..SEQUENCES {
        let mut rng = Rng(SEED ^ index.wrapping_mul(0x2545_f491_4f6c_dd1d));
        let steps = 1 + rng.below(STEPS as u64);
        let mut model = Model::new(&mut rng, std::mem::take(&mut seen));
        let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            for _ in 0..steps {
                model.step(&mut rng);
                if model.restarted {
                    break;
                }
            }
            model.end();
        }));
        assert!(failed.is_ok(), "sequence {index}");
        seen = model.seen;
        seen.with_reports += u64::from(!model.sent.is_empty());
    }
    // The sequences reached the reports, and every answer.
    assert!(seen.with_reports >= WITH_REPORTS, "{}", seen.with_reports);
    assert_eq!(seen.reasons, Reason::ALL.iter().copied().collect());
    assert_eq!(seen.whys, Why::ALL.iter().copied().collect());
    assert_eq!(seen.replies, (0..7).collect());
    assert_eq!(seen.outputs, (0..5).collect());
    let causes: BTreeSet<Cause> = seen.ends.iter().map(|(cause, _)| *cause).collect();
    let releases: BTreeSet<Release> = seen.ends.iter().map(|(_, release)| *release).collect();
    assert_eq!(causes, Cause::ALL.iter().copied().collect());
    assert_eq!(releases, Release::ALL.iter().copied().collect());
}
