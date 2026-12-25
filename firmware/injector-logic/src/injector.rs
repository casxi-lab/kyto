//! The state of the injector and its changes.

use kyto_link::{
    Answer, BEAT_US, Cause, Command, CommandKind, Faults, Frames, Identity, KeyReport, Reason,
    Release, Reply, Reset, State, Usb, Why,
};

use crate::outbox::Outbox;

/// A session lapses when the host gave no sign of life for this long. Two beats
/// of the host can go missing: the third still comes in time.
pub const LAPSE_US: u64 = 1_000_000;
const _: () = assert!(3 * BEAT_US < LAPSE_US);

/// How long the board may take, before the pull-up goes off, to take the
/// report without keys.
pub const RELEASE_US: u64 = 250_000;

/// How long the main loop of the firmware may hang before the watchdog resets
/// the chip. A release ends before that.
pub const WATCHDOG_US: u64 = 500_000;
const _: () = assert!(RELEASE_US < WATCHDOG_US);

/// How long the pull-up stays off before it can go on again, also after a
/// start, so that the board sees that the keyboard went away.
pub const OFF_US: u64 = 500_000;

/// What the firmware knows when it starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Start {
    pub identity: Identity,
    /// How often it has started since power came on, this start included.
    pub starts: u32,
    pub reset: Reset,
    /// What the register of the pull-up says after the firmware turned it off.
    pub pull_up: bool,
}

/// What happened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Input {
    /// Time went by.
    Tick,
    /// A frame came that is dropped.
    BadFrame,
    /// A command came, with its sequence number.
    Command(u16, Command),
    /// What the register of the pull-up says.
    PullUp(bool),
    /// The board did something on the bus.
    Bus(BusEvent),
    /// What became of the report with this ticket.
    Report(u32, Outcome),
    /// The injector found a fault in itself.
    Fault(Faults),
}

/// What the board did on the bus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BusEvent {
    Reset,
    /// It configured the keyboard, for the first time or again, or asked to end a
    /// halt of its endpoint, also when there was none.
    Configured,
    /// It took the configuration away, or halted the endpoint of the keyboard.
    Deconfigured,
    /// Whether it runs the bus. After each connection it counts as stopped until
    /// this comes.
    Frames(Frames),
}

/// What became of a report.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// The board took it, at this time.
    Taken { taken_us: u64 },
    /// It still waited when it was taken back. The next one goes out in the same
    /// data packet, DATA0 or DATA1.
    Returned,
    /// It still waited when it was taken back, but it had gone out, and no
    /// acknowledgment of it arrived.
    Unacknowledged,
}

/// What the firmware has to do now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Output {
    /// Set up the USB device and turn the pull-up on.
    Connect,
    /// Give this report to the USB controller, for the board to take.
    Submit { ticket: u32, report: KeyReport },
    /// Stop the controller from sending the report with this ticket, then look
    /// whether the board took it, and take it back if not.
    TakeBack { ticket: u32 },
    /// Turn the pull-up off and give the USB device up.
    Disconnect,
    /// Restart the chip: the pull-up did not go off.
    Restart,
}

/// The state of the injector.
pub struct Injector {
    start: Start,
    phase: Phase,
    /// What the register of the pull-up said last.
    pull_up: bool,
    /// How far the board got while the keyboard was connected.
    usb: Usb,
    frames: Frames,
    faults: Faults,
    /// The report that waits to be taken.
    report: Option<Waiting>,
    /// Whether the board may hold a key.
    may_hold: bool,
    /// Whether the board may have a report that was taken back. It would then
    /// take the next one for a repetition: it acknowledges it and drops it.
    may_repeat: bool,
    /// What is known of the keys of the keyboard that was connected last.
    release: Release,
    /// The ticket of the report that was submitted last.
    ticket: u32,
    /// Since when the pull-up is off.
    off_since: u64,
    dropped: u16,
    outbox: Outbox,
}

#[derive(Debug, Clone, Copy)]
enum Phase {
    /// No session is open, and the pull-up is off.
    Idle,
    /// A session is open, and the pull-up is off.
    Ready(Session),
    /// The pull-up is on, or is to go on when the `attach` still waits for its
    /// answer.
    Attached {
        session: Session,
        attach: Option<Asked>,
    },
    /// The pull-up is on, and goes off once the board took the report without
    /// keys, or at `until`.
    Releasing { end: End, until: u64 },
    /// The pull-up is to go off, or goes off once more.
    Closing { end: End, release: Release },
    /// The pull-up did not go off, so the chip restarts.
    Restarting,
}

/// An open session.
#[derive(Debug, Clone, Copy)]
struct Session {
    number: u32,
    /// When the host gave its last sign of life.
    alive_at: u64,
}

/// A command that waits for its answer.
#[derive(Debug, Clone, Copy)]
struct Asked {
    sequence: u16,
    at: u64,
}

/// Why the keyboard is disconnected.
#[derive(Debug, Clone, Copy)]
struct End {
    cause: Cause,
    /// The sequence number of the last `detach`, or zero.
    sequence: u16,
    /// When that came, or when the lapse or the fault was seen.
    since: u64,
}

/// A report that the USB controller has.
#[derive(Debug, Clone, Copy)]
struct Waiting {
    ticket: u32,
    report: KeyReport,
    /// The sequence number of its command, and the time by which the board has
    /// to take it. The last report of a session has none.
    asked: Option<Asked>,
    taking_back: bool,
    /// Whether the bus did not run at some time since then.
    bus_stopped: bool,
}

impl Injector {
    /// The injector after a start at time zero: without a session, and with the
    /// word that it started.
    pub fn new(start: Start) -> Injector {
        let faults = if start.pull_up {
            Faults::PULL_UP
        } else {
            Faults::NONE
        };
        let mut injector = Injector {
            start,
            phase: Phase::Idle,
            pull_up: start.pull_up,
            usb: Usb::Detached,
            frames: Frames::Stopped,
            faults,
            report: None,
            may_hold: false,
            may_repeat: false,
            release: Release::NoneHeld,
            ticket: 0,
            off_since: 0,
            dropped: 0,
            outbox: Outbox::new(),
        };
        injector.say(0, 0, Reply::Started);
        injector
    }

    /// Takes what happened at `now`, a time of the injector's clock in
    /// microseconds, and says what to do. The limits that `now` reaches count
    /// first.
    #[must_use = "the firmware has to carry it out"]
    pub fn handle(&mut self, now: u64, input: Input) -> Option<Output> {
        let limit = self.limits(now);
        let output = match input {
            Input::Tick => None,
            Input::BadFrame => {
                self.dropped = self.dropped.saturating_add(1);
                None
            }
            Input::Command(sequence, command) => self.command(now, sequence, command),
            // Read before the pull-up is to go off.
            Input::PullUp(_) if limit == Some(Output::Disconnect) => None,
            Input::PullUp(on) => self.pull_up(now, on),
            Input::Bus(event) => self.bus(now, event),
            Input::Report(ticket, outcome) => self.outcome(now, ticket, outcome),
            Input::Fault(faults) => self.fault(now, faults),
        };
        // What the input asks for takes the place of what the limit asked for:
        // after a limit only a disconnection can follow. And there is nothing to
        // take back when the input was the word on that report.
        let waits = |ticket| self.report.is_some_and(|waiting| waiting.ticket == ticket);
        output.or(limit.filter(|limit| match *limit {
            Output::TakeBack { ticket } => waits(ticket),
            _ => true,
        }))
    }

    /// The next packet for the host, with its sequence number.
    pub fn next_answer(&mut self) -> Option<(u16, Answer)> {
        self.outbox.take()
    }

    /// The state for the host.
    pub fn state(&self, now: u64) -> State {
        State {
            now_us: now,
            starts: self.start.starts,
            reset: self.start.reset,
            session: match self.phase {
                Phase::Ready(session) | Phase::Attached { session, .. } => session.number,
                _ => 0,
            },
            pull_up: self.pull_up,
            usb: self.usb,
            frames: self.frames,
            faults: self.faults,
            waiting: self.report.is_some(),
            dropped: self.dropped,
        }
    }

    fn say(&mut self, now: u64, sequence: u16, reply: Reply) {
        let state = self.state(now);
        self.outbox.put(sequence, Answer { reply, state });
    }

    /// What is due at `now`.
    fn limits(&mut self, now: u64) -> Option<Output> {
        match self.phase {
            // The pull-up did not go off at the start.
            Phase::Idle if self.pull_up => self.fault(now, Faults::PULL_UP),
            Phase::Ready(session) if lapsed(session, now) => {
                self.phase = Phase::Idle;
                None
            }
            Phase::Attached { session, .. } if lapsed(session, now) => self.release(
                now,
                End {
                    cause: Cause::Lapse,
                    sequence: 0,
                    since: now,
                },
            ),
            Phase::Attached { .. } => {
                let waiting = self.report.as_mut()?;
                let due = waiting.asked.is_some_and(|asked| now >= asked.at);
                if !due || waiting.taking_back {
                    return None;
                }
                waiting.taking_back = true;
                Some(Output::TakeBack {
                    ticket: waiting.ticket,
                })
            }
            Phase::Releasing { end, until } if now >= until => {
                self.close(end, Release::NotConfirmed)
            }
            Phase::Restarting => Some(Output::Restart),
            _ => None,
        }
    }

    fn command(&mut self, now: u64, sequence: u16, command: Command) -> Option<Output> {
        // A `detach` is always carried out; its answer has a place.
        if command != Command::Detach && !self.outbox.has_room_for_a_command() {
            self.dropped = self.dropped.saturating_add(1);
            return None;
        }
        let kind = command.kind();
        let output = match command {
            Command::Identify if self.report.is_some() => Err(Reason::Busy),
            Command::Identify => {
                self.say(now, sequence, Reply::Identity(self.start.identity));
                return None;
            }
            Command::Status => Ok(None),
            Command::Open { session } => self.open(now, session),
            Command::Attach { session } => match self.attach(now, sequence, session) {
                // Answered when the pull-up was read back.
                Ok(output) => return Some(output),
                Err(reason) => Err(reason),
            },
            Command::Keys {
                session,
                within_ms,
                report,
            } => {
                let asked = Asked {
                    sequence,
                    at: now + u64::from(within_ms) * 1_000,
                };
                self.keys(now, session, asked, report).map(Some)
            }
            Command::Beat { session } => self.beat(now, session),
            Command::Detach => return self.detach(now, sequence),
        };
        match output {
            Ok(output) => {
                self.done(now, sequence, kind, now);
                output
            }
            Err(reason) => {
                self.refuse(now, sequence, kind, reason);
                None
            }
        }
    }

    fn done(&mut self, now: u64, sequence: u16, command: CommandKind, received_us: u64) {
        let reply = Reply::Done {
            command,
            received_us,
        };
        self.say(now, sequence, reply);
    }

    fn refuse(&mut self, now: u64, sequence: u16, command: CommandKind, reason: Reason) {
        self.say(now, sequence, Reply::Refused { command, reason });
    }

    /// Whether `number` is the open session.
    fn is_session(&self, number: u32) -> Result<(), Reason> {
        match self.phase {
            Phase::Ready(session) | Phase::Attached { session, .. } if session.number == number => {
                Ok(())
            }
            Phase::Ready(_) | Phase::Attached { .. } => Err(Reason::OtherSession),
            Phase::Idle => Err(Reason::NoSession),
            Phase::Releasing { .. } | Phase::Closing { .. } | Phase::Restarting => {
                Err(Reason::Releasing)
            }
        }
    }

    /// Counts a command of the open session as a sign of life. A refused one is
    /// none.
    fn accept(&mut self, now: u64) {
        if let Phase::Ready(session) | Phase::Attached { session, .. } = &mut self.phase {
            session.alive_at = now;
        }
    }

    fn beat(&mut self, now: u64, number: u32) -> Result<Option<Output>, Reason> {
        self.is_session(number)?;
        self.accept(now);
        Ok(None)
    }

    fn open(&mut self, now: u64, number: u32) -> Result<Option<Output>, Reason> {
        match self.phase {
            Phase::Attached { .. } => Err(Reason::Attached),
            Phase::Releasing { .. } | Phase::Closing { .. } | Phase::Restarting => {
                Err(Reason::Releasing)
            }
            Phase::Idle | Phase::Ready(_) if number == 0 => Err(Reason::BadSession),
            Phase::Idle | Phase::Ready(_) => {
                self.phase = Phase::Ready(Session {
                    number,
                    alive_at: now,
                });
                Ok(None)
            }
        }
    }

    fn attach(&mut self, now: u64, sequence: u16, number: u32) -> Result<Output, Reason> {
        self.is_session(number)?;
        if matches!(self.phase, Phase::Attached { .. }) {
            return Err(Reason::Attached);
        }
        if !self.faults.is_none() {
            return Err(Reason::Fault);
        }
        if now < self.off_since + OFF_US {
            return Err(Reason::TooSoon);
        }
        self.phase = Phase::Attached {
            session: Session {
                number,
                alive_at: now,
            },
            attach: Some(Asked { sequence, at: now }),
        };
        self.usb = Usb::Attached;
        self.release = Release::NoneHeld;
        Ok(Output::Connect)
    }

    fn keys(
        &mut self,
        now: u64,
        number: u32,
        asked: Asked,
        report: KeyReport,
    ) -> Result<Output, Reason> {
        self.is_session(number)?;
        if !matches!(self.phase, Phase::Attached { .. }) {
            return Err(Reason::Detached);
        }
        if !report.is_valid() {
            return Err(Reason::BadKeys);
        }
        if self.usb != Usb::Configured {
            return Err(Reason::NotConfigured);
        }
        if self.report.is_some() {
            return Err(Reason::Busy);
        }
        self.accept(now);
        Ok(self.submit(Some(asked), report))
    }

    fn submit(&mut self, asked: Option<Asked>, report: KeyReport) -> Output {
        self.ticket = self.ticket.wrapping_add(1);
        self.may_hold |= report != KeyReport::NONE;
        self.report = Some(Waiting {
            ticket: self.ticket,
            report,
            asked,
            taking_back: false,
            bus_stopped: self.frames != Frames::Running,
        });
        Output::Submit {
            ticket: self.ticket,
            report,
        }
    }

    fn detach(&mut self, now: u64, sequence: u16) -> Option<Output> {
        let end = End {
            cause: Cause::Asked,
            sequence,
            since: now,
        };
        match &mut self.phase {
            // Turns the pull-up off once more, so that the answer says what its
            // register holds now.
            Phase::Idle | Phase::Ready(_) => self.close(end, self.release),
            Phase::Attached { .. } => self.release(now, end),
            // The keyboard is being disconnected: only the answer changes. A
            // lapse and a fault keep the time at which they were seen.
            Phase::Releasing { end: old, .. } | Phase::Closing { end: old, .. } => {
                old.sequence = sequence;
                if old.cause == Cause::Asked {
                    old.since = now;
                }
                None
            }
            Phase::Restarting => None,
        }
    }

    /// Begins to disconnect the keyboard: first the report without keys, then
    /// the pull-up.
    fn release(&mut self, now: u64, end: End) -> Option<Output> {
        self.answer_attach(now, Reason::Releasing);
        if self.report.is_none() && !self.may_hold {
            return self.close(end, Release::NoneHeld);
        }
        if self.usb != Usb::Configured {
            return self.close(end, Release::NotConfirmed);
        }
        self.phase = Phase::Releasing {
            end,
            until: now + RELEASE_US,
        };
        // A report that still waits goes first: were another written now, the
        // word on the first would pass for that on the second.
        match self.report {
            Some(_) => None,
            None => Some(self.submit(None, KeyReport::NONE)),
        }
    }

    /// Turns the pull-up off.
    fn close(&mut self, end: End, release: Release) -> Option<Output> {
        self.report = None;
        self.phase = Phase::Closing { end, release };
        Some(Output::Disconnect)
    }

    /// Refuses an `attach` that still waits for its answer.
    fn answer_attach(&mut self, now: u64, reason: Reason) {
        if let Phase::Attached { attach, .. } = &mut self.phase
            && let Some(asked) = attach.take()
        {
            self.refuse(now, asked.sequence, CommandKind::Attach, reason);
        }
    }

    fn pull_up(&mut self, now: u64, on: bool) -> Option<Output> {
        self.pull_up = on;
        match self.phase {
            Phase::Attached {
                session,
                attach: Some(asked),
            } if on => {
                self.phase = Phase::Attached {
                    session,
                    attach: None,
                };
                self.done(now, asked.sequence, CommandKind::Attach, asked.at);
                None
            }
            Phase::Attached { .. } | Phase::Releasing { .. } if on => None,
            Phase::Idle | Phase::Ready(_) if !on => None,
            Phase::Idle | Phase::Ready(_) | Phase::Attached { .. } | Phase::Releasing { .. } => {
                self.fault(now, Faults::PULL_UP)
            }
            Phase::Closing { .. } if on => {
                self.phase = Phase::Restarting;
                Some(Output::Restart)
            }
            Phase::Closing { end, release } => {
                if self.usb != Usb::Detached {
                    self.off_since = now;
                }
                self.usb = Usb::Detached;
                self.frames = Frames::Stopped;
                self.may_hold = false;
                self.release = release;
                self.phase = Phase::Idle;
                let reply = Reply::Detached {
                    cause: end.cause,
                    release,
                    since_us: end.since,
                };
                self.say(now, end.sequence, reply);
                None
            }
            Phase::Restarting => Some(Output::Restart),
        }
    }

    fn bus(&mut self, now: u64, event: BusEvent) -> Option<Output> {
        // While the pull-up is off the controller may say anything.
        if !matches!(self.phase, Phase::Attached { .. } | Phase::Releasing { .. }) {
            return None;
        }
        let why = match event {
            BusEvent::Frames(frames) => {
                self.frames = frames;
                if let Some(waiting) = &mut self.report {
                    waiting.bus_stopped |= frames != Frames::Running;
                }
                return None;
            }
            BusEvent::Reset => {
                self.usb = Usb::Reset;
                Why::BusReset
            }
            // Only after a bus reset can the board have configured this
            // keyboard, and not one that was connected before.
            BusEvent::Configured | BusEvent::Deconfigured if self.usb == Usb::Attached => {
                return None;
            }
            BusEvent::Configured => {
                self.usb = Usb::Configured;
                Why::Reconfigured
            }
            BusEvent::Deconfigured => {
                self.usb = Usb::Reset;
                Why::Reconfigured
            }
        };
        self.disturbed(now, why)
    }

    /// The word on a report that waits is lost.
    fn disturbed(&mut self, now: u64, why: Why) -> Option<Output> {
        // The next report goes out only once the board configured the keyboard or
        // ended a halt, and both ends begin with DATA0 again then. No keyboard is
        // configured without a bus reset, so this holds for a new one too.
        self.may_repeat = false;
        if let Phase::Releasing { end, .. } = self.phase {
            return self.close(end, Release::NotConfirmed);
        }
        self.not_taken(now, why);
        None
    }

    fn not_taken(&mut self, now: u64, why: Why) {
        if let Some(waiting) = self.report.take()
            && let Some(asked) = waiting.asked
        {
            let usb = self.usb;
            self.say(now, asked.sequence, Reply::NotTaken { why, usb });
        }
    }

    fn outcome(&mut self, now: u64, ticket: u32, outcome: Outcome) -> Option<Output> {
        // Only the report that waits counts, not one from before.
        let waiting = self.report.filter(|waiting| waiting.ticket == ticket)?;
        let repeated = self.may_repeat;
        self.may_repeat = match outcome {
            Outcome::Unacknowledged => true,
            Outcome::Returned => repeated,
            Outcome::Taken { .. } => false,
        };
        let outcome = match outcome {
            Outcome::Taken { .. } if repeated => Outcome::Unacknowledged,
            outcome => outcome,
        };
        let taken = matches!(outcome, Outcome::Taken { .. });
        if taken && waiting.report == KeyReport::NONE {
            self.may_hold = false;
        }
        if let Phase::Releasing { end, .. } = self.phase {
            self.report = None;
            return match waiting.asked {
                // The report from before; now the one without keys.
                Some(_) => Some(self.submit(None, KeyReport::NONE)),
                None if taken => self.close(end, Release::Confirmed),
                None => self.close(end, Release::NotConfirmed),
            };
        }
        match outcome {
            Outcome::Taken { taken_us } => {
                self.report = None;
                if let Some(asked) = waiting.asked {
                    self.say(now, asked.sequence, Reply::Taken { taken_us });
                }
            }
            Outcome::Unacknowledged => self.not_taken(now, Why::Unacknowledged),
            _ if waiting.bus_stopped => self.not_taken(now, Why::BusStopped),
            _ => self.not_taken(now, Why::NotAsked),
        }
        None
    }

    fn fault(&mut self, now: u64, faults: Faults) -> Option<Output> {
        self.faults = self.faults.with(faults);
        if faults.is_none() {
            return None;
        }
        let pull_up = faults.contains(Faults::PULL_UP);
        let end = match self.phase {
            Phase::Releasing { end, .. } => end,
            Phase::Attached { .. } => End {
                cause: Cause::Fault,
                sequence: 0,
                since: now,
            },
            // The pull-up is on without a reason.
            Phase::Idle | Phase::Ready(_) if pull_up => End {
                cause: Cause::Fault,
                sequence: 0,
                since: now,
            },
            _ => return None,
        };
        self.answer_attach(now, Reason::Fault);
        let release = if self.may_hold || self.report.is_some() {
            Release::NotConfirmed
        } else {
            self.release
        };
        // While the keyboard is being disconnected the report that waits has no
        // word of its own, whatever happens to it.
        if matches!(self.phase, Phase::Attached { .. }) {
            self.not_taken(now, Why::ControllerFault);
        }
        self.close(end, release)
    }
}

fn lapsed(session: Session, now: u64) -> bool {
    now >= session.alive_at + LAPSE_US
}
