//! The simulated key injector and the reports that the board takes from it.

use std::collections::BTreeSet;

use kyto_bench_core::steps::{KEYBOARD_PAGE, MAX_HELD};

use crate::device::{
    Answer, DeviceError, Doubt, Key, KeyInjector, LinkSaid, Nanos, Report, Role, UsbState, Word,
};

use super::world::{SimWorld, World};

/// The usage page of the keys that control a device, which this injector
/// sends beside those of a keyboard.
const CONSUMER_PAGE: u16 = 0x0C;

/// A key injector. The board takes a report at once while its supply is on
/// and the keyboard is connected, unless a knob delays it or stops it.
/// [`SimWorld::key_reports`] gives the reports that the board took. A report
/// that the board has not taken when the next one is sent is replaced by it.
pub struct SimInjector {
    world: SimWorld,
}

/// Faults of the injector and of the board that polls it.
#[derive(Clone, Debug, Default)]
pub struct InjectorKnobs {
    /// How long the host takes before it sends a report or tells the injector
    /// to connect or disconnect its keyboard.
    pub sends_after: Nanos,
    /// How long the board takes to take a report that is sent while this is
    /// set.
    pub taken_after: Nanos,
    /// How long the injector still waits for a word after the time given.
    pub overruns: Nanos,
    /// The board never takes a report that is sent while this is set, as when
    /// it stopped polling.
    pub never_taken: bool,
    /// The injector cannot tell whether the board took a report that it did
    /// take.
    pub unsure: bool,
    /// The board resets the bus just before it takes a report, so that the
    /// injector cannot tell; how far it has got with the keyboard since.
    pub bus_reset: Option<UsbState>,
    /// What the injector says of a report that the board took at this time,
    /// in place of what is so.
    pub says: Option<fn(Nanos) -> Answer>,
    /// The injector does not say that it connected or disconnected its
    /// keyboard, though it does.
    pub silent: bool,
    /// How long it takes to say so.
    pub says_after: Nanos,
    /// Disconnecting the keyboard from this time on panics, as an error in a
    /// driver does.
    pub panics_from: Option<Nanos>,
    /// The injector starts again at this time: its keyboard is disconnected
    /// and its clock begins at 0.
    pub restarts_at: Option<Nanos>,
    /// The link to the injector breaks at this time.
    pub link_lost_at: Option<Nanos>,
    /// Every command fails, over a link that works.
    pub fails: bool,
}

/// The injector's part of the world.
#[derive(Default)]
pub(super) struct InjectorState {
    /// Since when the keyboard is connected.
    attached: Option<Nanos>,
    /// When it was told to connect or disconnect the keyboard last, and what
    /// it says of it.
    linked: Option<LinkSaid>,
    /// The keys of the last report.
    held: BTreeSet<Key>,
    /// The last report and the time the board takes it, if it does.
    last: Option<(Nanos, Vec<Key>)>,
    /// The reports that the board took before the last one was sent.
    taken: Vec<(Nanos, Vec<Key>)>,
}

impl InjectorState {
    /// The reports that the board has taken by `now`.
    pub(super) fn taken_by(&self, now: Nanos) -> Vec<(Nanos, Vec<Key>)> {
        let last = self.last.iter().filter(|(due, _)| *due <= now);
        self.taken.iter().chain(last).cloned().collect()
    }
}

fn input_error(detail: impl Into<String>) -> DeviceError {
    DeviceError::new(Role::Input, detail)
}

/// When the injector of `world` started again, if it did by now.
fn restarted(world: &World) -> Option<Nanos> {
    let at = world.knobs.injector.restarts_at;
    at.filter(|at| *at <= world.now)
}

/// Whether the keyboard is connected now.
fn attached(world: &World) -> bool {
    let since = world.injector.attached;
    since.is_some_and(|since| restarted(world).is_none_or(|at| at <= since))
}

/// The clock of the injector at the time `at`.
fn injector_ns(world: &World, at: Nanos) -> u64 {
    at.0 - restarted(world).unwrap_or_default().0.min(at.0)
}

impl SimInjector {
    /// The injector of `world`.
    pub fn new(world: &SimWorld) -> Self {
        Self {
            world: world.clone(),
        }
    }

    /// The error of a command that ends at `end`, and the time at which it
    /// shows, when a knob makes it fail.
    fn failure(world: &World, end: Nanos) -> Option<(Nanos, DeviceError)> {
        let knobs = &world.knobs.injector;
        if let Some(lost_at) = knobs.link_lost_at.filter(|at| *at <= end) {
            let error = input_error("the simulated link broke");
            return Some((lost_at.max(world.now), error));
        }
        let error = || input_error("the simulated injector failed");
        knobs.fails.then(|| (world.now, error()))
    }
}

impl KeyInjector for SimInjector {
    fn sends(&self, key: Key) -> bool {
        match key.page {
            KEYBOARD_PAGE => (0x04..=0xE7).contains(&key.usage),
            CONSUMER_PAGE => (0x01..=0x3FF).contains(&key.usage),
            _ => false,
        }
    }

    fn link(&mut self, connect: bool) -> Result<Nanos, DeviceError> {
        let world = &mut *self.world.borrow_mut();
        let sent_at = world.now.saturating_add(world.knobs.injector.sends_after);
        world.now = sent_at;
        let panics = world.knobs.injector.panics_from;
        if !connect && panics.is_some_and(|from| from <= sent_at) {
            panic!("an error of the simulated injector's driver");
        }
        if let Some((_, error)) = Self::failure(world, sent_at) {
            return Err(error);
        }
        let said = LinkSaid {
            at: sent_at,
            starts: 1 + u64::from(restarted(world).is_some()),
            injector_ns: injector_ns(world, sent_at),
        };
        let state = &mut world.injector;
        (state.taken, state.last) = (state.taken_by(sent_at), None);
        state.held.clear();
        state.attached = connect.then_some(sent_at);
        state.linked = Some(said);
        Ok(sent_at)
    }

    fn linked(&mut self, deadline: Nanos) -> Result<Option<LinkSaid>, DeviceError> {
        let world = &mut *self.world.borrow_mut();
        let knobs = &world.knobs.injector;
        let limit = deadline.max(world.now).saturating_add(knobs.overruns);
        let said = world.injector.linked.filter(|_| !knobs.silent);
        let said = said.map(|said| LinkSaid {
            at: said.at.saturating_add(knobs.says_after),
            ..said
        });
        let said = said.filter(|said| said.at <= limit);
        let end = said.map_or(limit, |said| said.at).max(world.now);
        if let Some((at, error)) = Self::failure(world, end) {
            world.now = at;
            return Err(error);
        }
        world.now = end;
        Ok(said)
    }

    fn send(&mut self, report: Report) -> Result<Nanos, DeviceError> {
        let world = &mut *self.world.borrow_mut();
        let sent_at = world.now.saturating_add(world.knobs.injector.sends_after);
        if let Some((at, error)) = Self::failure(world, sent_at) {
            world.now = at;
            return Err(error);
        }
        world.now = sent_at;
        let mut held = world.injector.held.clone();
        match report {
            Report::Press(key) if !self.sends(key) => {
                return Err(input_error("it cannot send this key"));
            }
            Report::Press(key) => {
                held.insert(key);
            }
            Report::Release(key) => {
                held.remove(&key);
            }
            Report::ReleaseAll => held.clear(),
        }
        if held.iter().filter(|key| !key.is_modifier()).count() > MAX_HELD {
            let error = format!("more than {MAX_HELD} keys besides modifiers");
            return Err(input_error(error));
        }
        let polled = attached(world) && world.supply_on() && !world.knobs.injector.never_taken;
        let due = polled.then(|| sent_at.saturating_add(world.knobs.injector.taken_after));
        let state = &mut world.injector;
        state.taken = state.taken_by(sent_at);
        state.last = due.map(|due| (due, held.iter().copied().collect()));
        state.held = held;
        Ok(sent_at)
    }

    fn taken(&mut self, deadline: Nanos) -> Result<Answer, DeviceError> {
        let world = &mut *self.world.borrow_mut();
        let overruns = world.knobs.injector.overruns;
        let limit = deadline.saturating_add(overruns).max(world.now);
        let due = world.injector.last.as_ref().map(|(due, _)| *due);
        let taken_at = due.filter(|due| *due <= limit);
        let end = taken_at.unwrap_or(limit).max(world.now);
        // The injector says over its link what the board took, so a link that
        // breaks during the wait ends it, whatever the board did.
        if let Some((at, error)) = Self::failure(world, end) {
            world.now = at;
            return Err(error);
        }
        world.now = end;
        let knobs = &world.knobs.injector;
        if let (Some(says), Some(at)) = (knobs.says, taken_at) {
            return Ok(says(at));
        }
        let reset = knobs.bus_reset.filter(|_| taken_at.is_some());
        let usb = match (attached(world), world.supply_on()) {
            (false, _) => UsbState::Detached,
            (true, false) => UsbState::Attached,
            (true, true) => reset.unwrap_or(UsbState::Configured),
        };
        let word = match taken_at {
            Some(_) if reset.is_some() => Word::Unknown(Doubt::BusReset),
            Some(_) if knobs.unsure => {
                let detail = "the simulated injector cannot tell what the board took";
                Word::Unknown(Doubt::Other(detail.into()))
            }
            Some(at) => Word::Taken(at),
            None => Word::None,
        };
        let injector_ns = match word {
            Word::Taken(at) => Some(injector_ns(world, at)),
            Word::None | Word::Unknown(_) => None,
        };
        Ok(Answer {
            word,
            usb: Some(usb),
            injector_ns,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::device::{Clock, PowerState, PowerSwitch};
    use crate::sim::SimRelay;

    const fn ms(ms: u64) -> Nanos {
        Nanos::from_millis(ms)
    }

    fn key(usage: u16) -> Key {
        Key {
            page: KEYBOARD_PAGE,
            usage,
        }
    }

    /// An injector whose keyboard is connected to a board that is on.
    fn bench() -> (SimWorld, SimInjector) {
        let world = SimWorld::new();
        SimRelay::new(&world).command(PowerState::On).unwrap();
        let mut injector = SimInjector::new(&world);
        assert!(told(&mut injector, true, 0).1.is_some());
        (world, injector)
    }

    /// When the injector was told to connect its keyboard, or to disconnect
    /// it, and what it said of it by `deadline` ms.
    fn told(injector: &mut SimInjector, connect: bool, deadline: u64) -> (Nanos, Option<LinkSaid>) {
        let sent_at = injector.link(connect).unwrap();
        (sent_at, injector.linked(ms(deadline)).unwrap())
    }

    /// What a report that the board took at `at` ms gives.
    fn taken(at: u64) -> Result<Answer, DeviceError> {
        Ok(Answer {
            word: Word::Taken(ms(at)),
            usb: Some(UsbState::Configured),
            injector_ns: Some(ms(at).0),
        })
    }

    fn untaken(usb: UsbState) -> Result<Answer, DeviceError> {
        Ok(Answer {
            usb: Some(usb),
            ..Answer::default()
        })
    }

    #[test]
    fn the_host_sees_each_report_in_order() {
        let (world, mut injector) = bench();
        let (control, c) = (key(0xE0), key(0x06));
        world.knobs().injector.taken_after = ms(8);
        let reports = [
            Report::Press(control),
            Report::Press(c),
            Report::Release(c),
            Report::Press(c),
            Report::ReleaseAll,
        ];
        for (report, at) in reports.into_iter().zip([0, 8, 16, 24, 32]) {
            assert_eq!(injector.send(report), Ok(ms(at)));
            assert_eq!(world.now(), ms(at), "sending does not wait");
            assert_eq!(injector.taken(ms(at + 100)), taken(at + 8));
        }
        let held = [
            (ms(8), vec![control]),
            (ms(16), vec![c, control]),
            (ms(24), vec![control]),
            (ms(32), vec![c, control]),
            (ms(40), vec![]),
        ];
        assert_eq!(world.key_reports(), held);
        // Asked again, it gives the same answer.
        assert_eq!(injector.taken(ms(0)), taken(40));
    }

    #[test]
    fn a_report_that_the_board_does_not_take_is_told_with_the_state_of_the_link() {
        let (world, mut injector) = bench();
        let a = key(0x04);
        world.knobs().injector.taken_after = ms(20);
        injector.send(Report::Press(a)).unwrap();
        assert_eq!(injector.taken(ms(10)), untaken(UsbState::Configured));
        assert_eq!(world.now(), ms(10));
        // The wait goes on, or the next report replaces it.
        assert_eq!(injector.taken(ms(30)), taken(20));
        injector.send(Report::Release(a)).unwrap();
        world.wait_until(ms(39));
        injector.send(Report::Press(a)).unwrap();
        world.wait_until(ms(100));
        assert_eq!(world.key_reports().len(), 2);
        world.knobs().injector.never_taken = true;
        injector.send(Report::ReleaseAll).unwrap();
        assert_eq!(injector.taken(ms(150)), untaken(UsbState::Configured));
        world.knobs().injector.never_taken = false;
        SimRelay::new(&world).command(PowerState::Off).unwrap();
        injector.send(Report::ReleaseAll).unwrap();
        assert_eq!(injector.taken(ms(160)), untaken(UsbState::Attached));
        assert!(told(&mut injector, false, 200).1.is_some());
        injector.send(Report::ReleaseAll).unwrap();
        assert_eq!(injector.taken(ms(170)), untaken(UsbState::Detached));
        assert_eq!(world.key_reports().len(), 2);
    }

    #[test]
    fn an_injector_that_started_again_is_told_by_its_starts_and_its_clock() {
        let (world, mut injector) = bench();
        world.wait_until(ms(50));
        let said = |at, starts, clock: u64| {
            Some(LinkSaid {
                at: ms(at),
                starts,
                injector_ns: ms(clock).0,
            })
        };
        assert_eq!(told(&mut injector, true, 60), (ms(50), said(50, 1, 50)));
        world.knobs().injector.restarts_at = Some(ms(70));
        world.wait_until(ms(75));
        injector.send(Report::Press(key(0x04))).unwrap();
        assert_eq!(injector.taken(ms(80)), untaken(UsbState::Detached));
        assert_eq!(told(&mut injector, false, 90), (ms(80), said(80, 2, 10)));
        // One that takes its time is asked again.
        world.knobs().injector.says_after = ms(5);
        assert_eq!(told(&mut injector, false, 84), (ms(80), None));
        assert_eq!(injector.linked(ms(90)), Ok(said(85, 2, 10)));
        assert_eq!(world.now(), ms(85));
        // One that does not say so did it all the same.
        world.knobs().injector.silent = true;
        assert_eq!(told(&mut injector, true, 95), (ms(85), None));
        assert_eq!(world.now(), ms(95));
        injector.send(Report::Press(key(0x04))).unwrap();
        let answer = injector.taken(ms(100)).unwrap();
        assert!(matches!(answer.word, Word::Taken(_)));
    }

    #[test]
    fn an_injector_that_cannot_tell_says_so_when_the_board_took_the_report() {
        let (world, mut injector) = bench();
        world.knobs().injector.taken_after = ms(20);
        world.knobs().injector.unsure = true;
        injector.send(Report::Press(key(0x04))).unwrap();
        assert_eq!(injector.taken(ms(10)), untaken(UsbState::Configured));
        let answer = injector.taken(ms(100)).unwrap();
        assert!(matches!(answer.word, Word::Unknown(Doubt::Other(_))));
        assert_eq!((world.now(), world.key_reports().len()), (ms(20), 1));
        world.knobs().injector.unsure = false;
        world.knobs().injector.bus_reset = Some(UsbState::Reset);
        injector.send(Report::ReleaseAll).unwrap();
        assert_eq!(injector.taken(ms(30)), untaken(UsbState::Configured));
        let reset = Answer {
            word: Word::Unknown(Doubt::BusReset),
            usb: Some(UsbState::Reset),
            injector_ns: None,
        };
        assert_eq!(injector.taken(ms(100)), Ok(reset));
        // The next report is told again.
        world.knobs().injector.bus_reset = None;
        injector.send(Report::ReleaseAll).unwrap();
        assert_eq!(injector.taken(ms(100)), taken(60));
    }

    #[test]
    fn a_broken_link_is_told_from_an_untaken_report() {
        let (world, mut injector) = bench();
        let a = Report::Press(key(0x04));
        world.knobs().injector.taken_after = ms(70);
        world.knobs().injector.link_lost_at = Some(ms(60));
        injector.send(a).unwrap();
        // The link breaks during the wait, before the board takes the report.
        let error = injector.taken(ms(100)).unwrap_err();
        assert_eq!((error.role, world.now()), (Role::Input, ms(60)));
        // Once it is broken, every command says so at once.
        assert!(injector.send(a).is_err());
        assert!(injector.link(false).is_err() && injector.linked(ms(100)).is_err());
        assert_eq!(world.now(), ms(60));
        // The board can have taken the report all the same.
        world.wait_until(ms(70));
        assert_eq!(world.key_reports().len(), 1);
        world.knobs().injector = InjectorKnobs {
            fails: true,
            ..Default::default()
        };
        let error = injector.link(true).unwrap_err();
        assert!(error.detail.contains("failed"), "{error}");
    }

    #[test]
    fn it_sends_keys_of_two_pages_and_no_seventh() {
        let (world, mut injector) = bench();
        let sends = |page, usage| injector.sends(Key { page, usage });
        assert!(sends(7, 0x04) && sends(7, 0xE7) && sends(0x0C, 0x223));
        assert!(!sends(7, 0x03) && !sends(7, 0xE8) && !sends(1, 0x04));
        assert!(injector.send(Report::Press(key(0x03))).is_err());
        // Modifiers do not count, nor does a key that is held already.
        for usage in [0xE0, 0xE7, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x09] {
            injector.send(Report::Press(key(usage))).unwrap();
        }
        let reports = world.key_reports();
        assert_eq!(reports.last().unwrap().1.len(), 8);
        assert!(injector.send(Report::Press(key(0x0A))).is_err());
        assert_eq!(world.key_reports(), reports);
        // The refused key is not held either.
        injector.send(Report::Release(key(0x04))).unwrap();
        assert!(!world.key_reports().pop().unwrap().1.contains(&key(0x0A)));
        assert!(injector.send(Report::Press(key(0x0A))).is_ok());
    }
}
