//! Fuzz tests of the injector's decisions: a fixed number of sequences of
//! commands, bus events, faults and waits, from a fixed seed, against a model
//! of the chip and of the board. A sequence that fails is named by its index.

mod common;

use std::collections::{BTreeMap, BTreeSet};

use common::{A, MS, start};
use injector_logic::{BusEvent, Injector, Input, LAPSE_US, Outcome, Output, RELEASE_US};
use kyto_link::{
    Answer, Cause, Command, Faults, Frames, KeyReport, MAX_FRAME, Reason, Release, Reply, Reset,
    Usb, Why, decode, encode,
};

const SEED: u64 = 0x6b79_746f_2d69_6e6a;

/// The number of sequences, and the most steps of one.
const SEQUENCES: u64 = 200_000;
const STEPS: usize = 64;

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

/// The chip and the board, as the firmware would see them.
struct Model {
    injector: Injector,
    now: u64,
    /// Whether the pull-up is on, and whether it does what it is told.
    pull_up: bool,
    stuck: bool,
    /// The report in the buffer of the USB controller.
    buffer: Option<(u32, KeyReport)>,
    /// The report that the board took last.
    held: KeyReport,
    /// Whether the board has a report whose acknowledgment got lost: it drops
    /// the next one that it gets.
    ahead: bool,
    /// What the board held when the pull-up went off, by the time.
    ends: BTreeMap<u64, KeyReport>,
    /// The session that the injector opened last.
    session: u32,
    /// The `keys` commands whose reports have no word yet, with their tickets.
    open: BTreeMap<u16, u32>,
    /// How often the host read that the keyboard is disconnected.
    detached: usize,
    /// The tickets that the board took.
    taken: Vec<u32>,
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
}

impl Model {
    fn new(rng: &mut Rng, seen: Seen) -> Model {
        let mut model = Model {
            injector: Injector::new(start(1, rng.of(Reset::ALL))),
            now: 0,
            pull_up: false,
            stuck: false,
            buffer: None,
            held: KeyReport::NONE,
            ahead: false,
            ends: BTreeMap::new(),
            session: 0,
            open: BTreeMap::new(),
            detached: 0,
            taken: Vec::new(),
            sequence: 0,
            restarted: false,
            seen,
        };
        model.read();
        model
    }

    /// Gives an input and carries out what comes back.
    fn give(&mut self, input: Input) {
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
                    self.pull_up = !self.stuck;
                    self.ahead = false;
                    Some(Input::PullUp(self.pull_up))
                }
                Output::Submit { ticket, report } => {
                    assert!(self.pull_up);
                    assert_eq!(self.buffer, None, "a report is still in the buffer");
                    self.buffer = Some((ticket, report));
                    if let Input::Command(sequence, Command::Keys { .. }) = input {
                        self.open.insert(sequence, ticket);
                    } else {
                        assert_eq!(report, KeyReport::NONE);
                    }
                    None
                }
                Output::TakeBack { ticket } => {
                    let buffer = self.buffer.take();
                    assert_eq!(buffer.map(|(ticket, _)| ticket), Some(ticket));
                    // Now and then the board took it at the last moment, or
                    // it or its acknowledgment got lost.
                    Some(match ticket % 6 {
                        0 | 3 => self.take(buffer.unwrap()),
                        1 => {
                            self.get(buffer.unwrap());
                            Input::Report(ticket, Outcome::Unacknowledged)
                        }
                        2 => Input::Report(ticket, Outcome::Unacknowledged),
                        _ => Input::Report(ticket, Outcome::Returned),
                    })
                }
                Output::Disconnect => {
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

    /// The board gets a report, and drops it when it takes it for the one
    /// before.
    fn get(&mut self, (ticket, report): (u32, KeyReport)) {
        if !self.ahead {
            self.held = report;
            self.taken.push(ticket);
        }
        self.ahead = true;
    }

    /// The board gets a report, and its acknowledgment arrives.
    fn take(&mut self, buffer: (u32, KeyReport)) -> Input {
        self.get(buffer);
        self.ahead = false;
        Input::Report(buffer.0, Outcome::Taken { taken_us: self.now })
    }

    /// One step: something happens after some time.
    fn step(&mut self, rng: &mut Rng) {
        self.now += match rng.below(8) {
            0..5 => rng.below(20) * MS,
            5 | 6 => rng.below(300) * MS,
            _ => rng.below(1_200) * MS,
        };
        if rng.one_in(3) {
            self.give(Input::Tick);
        }
        if self.restarted {
            return;
        }
        let connected = self.pull_up;
        let input = match rng.below(16) {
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
                let ticket = rng.of(&self.taken);
                Input::Report(ticket, Outcome::Taken { taken_us: self.now })
            }
            11 | 12 => {
                let event = rng.of(&[
                    BusEvent::Reset,
                    BusEvent::Configured,
                    BusEvent::Configured,
                    BusEvent::Deconfigured,
                    BusEvent::Frames(Frames::Running),
                    BusEvent::Frames(Frames::Stopped),
                    BusEvent::Frames(Frames::Suspended),
                ]);
                // A bus reset and a new configuration empty the buffer.
                if connected && !matches!(event, BusEvent::Frames(_)) {
                    self.buffer = None;
                    self.ahead = false;
                }
                Input::Bus(event)
            }
            // The register says that the pull-up is on while it is not.
            10 if rng.one_in(64) && !self.pull_up => Input::PullUp(true),
            13 if rng.one_in(8) => match self.buffer.take() {
                Some((ticket, _)) => {
                    self.ahead = false;
                    Input::Report(ticket, Outcome::Lost)
                }
                None => Input::PullUp(self.pull_up),
            },
            14 if rng.one_in(16) => {
                let fault = rng.of(&[Faults::NONE, Faults::CONTROLLER, Faults::LINE_STATE]);
                Input::Fault(fault)
            }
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
            if self.sequence.is_multiple_of(64) {
                assert_eq!(decode(&line[..line.len() - 1]), Ok((sequence, answer)));
            }
            assert!(state.now_us <= self.now);
            match reply {
                Reply::Refused { reason, .. } => {
                    self.seen.reasons.insert(reason);
                }
                Reply::Taken { .. } => {
                    let ticket = self.open.remove(&sequence).expect("no word on it yet");
                    assert!(self.taken.contains(&ticket), "the board took no {ticket}");
                }
                Reply::NotTaken { why, .. } => {
                    self.seen.whys.insert(why);
                    let ticket = self.open.remove(&sequence).expect("no word on it yet");
                    assert!(
                        why == Why::Unacknowledged || !self.taken.contains(&ticket),
                        "the board took {ticket}"
                    );
                }
                Reply::Detached { cause, release, .. } => {
                    self.seen.ends.insert((cause, release));
                    if release != Release::NotConfirmed {
                        assert_eq!(self.ends[&state.now_us], KeyReport::NONE);
                    }
                    assert!(!state.pull_up);
                    assert_eq!((state.usb, state.session), (Usb::Detached, 0));
                    self.detached += 1;
                }
                _ => {}
            }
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
        // Only a report that waited when the keyboard was disconnected has none.
        assert!(self.open.len() <= self.detached);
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
    }
    // The sequences reached every answer.
    assert_eq!(seen.reasons, Reason::ALL.iter().copied().collect());
    assert_eq!(seen.whys, Why::ALL.iter().copied().collect());
    assert_eq!(seen.replies, (0..7).collect());
    assert_eq!(seen.outputs, (0..5).collect());
    let causes: BTreeSet<Cause> = seen.ends.iter().map(|(cause, _)| *cause).collect();
    let releases: BTreeSet<Release> = seen.ends.iter().map(|(_, release)| *release).collect();
    assert_eq!(causes, Cause::ALL.iter().copied().collect());
    assert_eq!(releases, Release::ALL.iter().copied().collect());
}
