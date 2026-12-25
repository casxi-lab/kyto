//! An injector with the time and what it did so far.

use injector_logic::{BusEvent, Injector, Input, Outcome, Output, Start};
use kyto_link::{Answer, Chip, Command, Frames, Identity, KeyReport, Product, Reply, Reset, State};

pub const MS: u64 = 1_000;
pub const SESSION: u32 = 0x5e55_1041;

/// The key A.
pub const A: KeyReport = KeyReport {
    modifiers: 0,
    keys: [0x04, 0, 0, 0, 0, 0],
};

pub fn start(starts: u32, reset: Reset) -> Start {
    Start {
        identity: Identity {
            link: kyto_link::VERSION,
            product: Product::KeyInjector,
            version: [0, 1, 0],
            chip: Chip::Rp2350,
            stepping: 2,
            length: 1234,
            image: [0x5a; 32],
        },
        starts,
        reset,
        pull_up: false,
    }
}

pub struct Bench {
    pub injector: Injector,
    pub now: u64,
}

#[allow(dead_code, reason = "each test file uses a part")]
impl Bench {
    /// An injector whose power came on, before its first command.
    pub fn new() -> Bench {
        Bench::started(1, Reset::PowerOn)
    }

    pub fn started(starts: u32, reset: Reset) -> Bench {
        let mut bench = Bench {
            injector: Injector::new(start(starts, reset)),
            now: 0,
        };
        assert_eq!(bench.replies(), [(0, Reply::Started)]);
        bench
    }

    /// One whose keyboard the board configured, by the commands 1 and 2.
    pub fn configured() -> Bench {
        let mut bench = Bench::new();
        bench.now = 500 * MS;
        assert_eq!(bench.command(1, Command::Open { session: SESSION }), None);
        assert_eq!(
            bench.command(2, Command::Attach { session: SESSION }),
            Some(Output::Connect)
        );
        assert_eq!(bench.give(Input::PullUp(true)), None);
        for event in [
            BusEvent::Reset,
            BusEvent::Frames(Frames::Running),
            BusEvent::Configured,
        ] {
            assert_eq!(bench.give(Input::Bus(event)), None);
        }
        assert_eq!(bench.replies().len(), 2);
        bench
    }

    pub fn give(&mut self, input: Input) -> Option<Output> {
        self.injector.handle(self.now, input)
    }

    pub fn command(&mut self, sequence: u16, command: Command) -> Option<Output> {
        self.give(Input::Command(sequence, command))
    }

    /// Sends a report; returns its ticket.
    pub fn keys(&mut self, sequence: u16, within_ms: u16, report: KeyReport) -> u32 {
        let keys = Command::Keys {
            session: SESSION,
            within_ms,
            report,
        };
        match self.command(sequence, keys) {
            Some(Output::Submit { ticket, report: r }) if r == report => ticket,
            other => panic!("{other:?} instead of the report"),
        }
    }

    pub fn taken(&mut self, ticket: u32) -> Option<Output> {
        let taken_us = self.now;
        self.give(Input::Report(ticket, Outcome::Taken { taken_us }))
    }

    /// Lets `time` pass, millisecond by millisecond, until there is something
    /// to do.
    pub fn wait(&mut self, time: u64) -> Option<Output> {
        let end = self.now + time;
        while self.now < end {
            self.now += MS;
            let output = self.give(Input::Tick);
            if output.is_some() {
                return output;
            }
        }
        None
    }

    pub fn answers(&mut self) -> Vec<(u16, Answer)> {
        std::iter::from_fn(|| self.injector.next_answer()).collect()
    }

    pub fn replies(&mut self) -> Vec<(u16, Reply)> {
        let answers = self.answers().into_iter();
        answers
            .map(|(sequence, answer)| (sequence, answer.reply))
            .collect()
    }

    pub fn state(&self) -> State {
        self.injector.state(self.now)
    }
}
