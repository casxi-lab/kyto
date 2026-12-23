//! The simulated key injector and the reports that the board takes from it.

use std::collections::BTreeSet;

use crate::device::{Clock, Held, InjectError, Injected, Key, KeyInjector, Nanos, Taken};

use super::world::SimWorld;

/// A key injector whose reports the board takes at once, unless a knob delays
/// it or stops it. [`SimWorld::key_reports`] gives the reports that the board
/// took. A report that the board has not taken when the next one is sent is
/// replaced by it. When the link breaks, the keys stay as they are: an
/// injector that then releases them by itself is not simulated.
pub struct SimInjector {
    world: SimWorld,
}

/// Faults of the injector and of the board that polls it.
#[derive(Clone, Debug, Default)]
pub struct InjectorKnobs {
    /// How long the board takes to take a report that is sent while this is
    /// set.
    pub taken_after: Nanos,
    /// The board never takes a report that is sent while this is set, as when
    /// it stopped polling.
    pub never_taken: bool,
    /// The injector cannot tell when the board takes a report.
    pub cannot_tell: bool,
    /// The link to the injector breaks at this time.
    pub link_lost_at: Option<Nanos>,
    /// Every command fails, over a link that works.
    pub fails: bool,
}

/// The injector's part of the world.
#[derive(Default)]
pub(super) struct InjectorState {
    /// The keys of the last report.
    held: BTreeSet<Key>,
    /// The last report and the time the board takes it; none once it is
    /// among `taken`, or when the board never takes it.
    pending: Option<(Nanos, Vec<Key>)>,
    /// The reports that the board took before the last one was sent.
    taken: Vec<(Nanos, Vec<Key>)>,
}

impl InjectorState {
    /// The injector sends a report of `held` at `now`, which the board takes
    /// at `due`, if it does. A report that the board has not taken by `now`
    /// is replaced.
    fn send(&mut self, now: Nanos, due: Option<Nanos>, held: BTreeSet<Key>) {
        self.taken = self.taken_by(now);
        self.pending = due.map(|due| (due, held.iter().copied().collect()));
        self.held = held;
    }

    /// The reports that the board has taken by `now`.
    pub(super) fn taken_by(&self, now: Nanos) -> Vec<(Nanos, Vec<Key>)> {
        let last = self.pending.iter().filter(|(due, _)| *due <= now);
        self.taken.iter().chain(last).cloned().collect()
    }
}

fn link_lost() -> InjectError {
    InjectError::LinkLost {
        detail: "the simulated link broke".to_owned(),
    }
}

impl SimInjector {
    /// The injector of `world`.
    pub fn new(world: &SimWorld) -> Self {
        Self {
            world: world.clone(),
        }
    }

    /// Sends a report of the held keys after `change`, and waits for the
    /// board to take it.
    fn send(
        &mut self,
        within: Nanos,
        change: impl FnOnce(&mut BTreeSet<Key>),
    ) -> Result<Injected, InjectError> {
        let mut guard = self.world.borrow_mut();
        let world = &mut *guard;
        let knobs = world.knobs.injector.clone();
        let sent_at = world.now;
        let lost_by = |time| knobs.link_lost_at.filter(|lost_at| *lost_at <= time);
        if lost_by(sent_at).is_some() {
            return Err(link_lost());
        }
        if knobs.fails {
            return Err(InjectError::Device {
                detail: "the simulated injector failed".to_owned(),
            });
        }
        let mut held = world.injector.held.clone();
        change(&mut held);
        if held.iter().filter(|key| !key.is_modifier()).count() > Key::MAX_HELD {
            return Err(InjectError::Refused {
                detail: format!("more than {} keys besides modifiers", Key::MAX_HELD),
            });
        }
        let due = (!knobs.never_taken).then(|| sent_at.saturating_add(knobs.taken_after));
        world.injector.send(sent_at, due, held);
        if knobs.cannot_tell {
            let taken = Taken::Unknown;
            return Ok(Injected { sent_at, taken });
        }
        let limit = sent_at.saturating_add(within);
        let (end, taken) = match due {
            Some(due) if due <= limit => (due, Taken::At(due)),
            _ => (limit, Taken::NotBy(limit)),
        };
        // The injector says over its link what the board took, so a link that
        // breaks during the wait ends it, whatever the board did.
        if let Some(lost_at) = lost_by(end) {
            world.now = lost_at;
            return Err(link_lost());
        }
        world.now = end;
        Ok(Injected { sent_at, taken })
    }
}

impl KeyInjector for SimInjector {
    fn press(&mut self, key: Key, within: Nanos) -> Result<Injected, InjectError> {
        self.send(within, |held| {
            held.insert(key);
        })
    }

    fn release(&mut self, key: Key, within: Nanos) -> Result<Injected, InjectError> {
        self.send(within, |held| {
            held.remove(&key);
        })
    }

    fn hold(&mut self, key: Key, duration: Nanos, within: Nanos) -> Result<Held, InjectError> {
        let press = self.press(key, within.min(duration))?;
        self.world
            .wait_until(press.sent_at.saturating_add(duration));
        let release = self.release(key, within);
        Ok(Held { press, release })
    }

    fn release_all(&mut self, within: Nanos) -> Result<Injected, InjectError> {
        self.send(within, BTreeSet::clear)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn ms(ms: u64) -> Nanos {
        Nanos::from_millis(ms)
    }

    fn key(usage: u8) -> Key {
        Key::new(usage).unwrap()
    }

    fn bench() -> (SimWorld, SimInjector) {
        let world = SimWorld::new();
        let injector = SimInjector::new(&world);
        (world, injector)
    }

    #[test]
    fn the_host_sees_each_press_and_release_in_order() {
        let (world, mut injector) = bench();
        let (control, c) = (key(0xE0), key(0x06));
        world.knobs().injector.taken_after = ms(8);
        let sent = |at| {
            Ok(Injected {
                sent_at: ms(at),
                taken: Taken::At(ms(at + 8)),
            })
        };
        assert_eq!(injector.press(control, ms(100)), sent(0));
        assert_eq!(injector.press(c, ms(100)), sent(8));
        assert_eq!(injector.release(c, ms(100)), sent(16));
        assert_eq!(injector.press(c, ms(100)), sent(24));
        assert_eq!(injector.release_all(ms(100)), sent(32));
        assert_eq!(world.now(), ms(40));
        assert_eq!(
            world.key_reports(),
            [
                (ms(8), vec![control]),
                (ms(16), vec![c, control]),
                (ms(24), vec![control]),
                (ms(32), vec![c, control]),
                (ms(40), vec![]),
            ]
        );
    }

    #[test]
    fn a_two_second_hold_releases_two_seconds_later() {
        let (world, mut injector) = bench();
        let enter = key(0x28);
        world.wait_until(ms(500));
        world.knobs().injector.taken_after = ms(8);
        let held = injector.hold(enter, ms(2_000), ms(100)).unwrap();
        assert_eq!(
            held,
            Held {
                press: Injected {
                    sent_at: ms(500),
                    taken: Taken::At(ms(508)),
                },
                release: Ok(Injected {
                    sent_at: ms(2_500),
                    taken: Taken::At(ms(2_508)),
                }),
            }
        );
        assert_eq!(world.now(), ms(2_508));
        // The board saw one press and one release, and nothing in between.
        assert_eq!(
            world.key_reports(),
            [(ms(508), vec![enter]), (ms(2_508), vec![])]
        );
    }

    #[test]
    fn an_untaken_report_is_reported_as_not_taken() {
        let (world, mut injector) = bench();
        let a = key(0x04);
        world.knobs().injector.never_taken = true;
        assert_eq!(
            injector.press(a, ms(100)),
            Ok(Injected {
                sent_at: ms(0),
                taken: Taken::NotBy(ms(100)),
            })
        );
        assert_eq!(world.now(), ms(100));
        // The release of a hold is due after its duration all the same, which
        // also ends a longer wait for the press.
        let held = injector.hold(a, ms(50), ms(80)).unwrap();
        assert_eq!(held.press.taken, Taken::NotBy(ms(150)));
        let released = Injected {
            sent_at: ms(150),
            taken: Taken::NotBy(ms(230)),
        };
        assert_eq!(held.release, Ok(released));
        assert_eq!(world.key_reports(), []);
        // A board that polls late takes the report after the wait ended,
        // unless another one replaced it by then.
        world.knobs().injector.never_taken = false;
        world.knobs().injector.taken_after = ms(20);
        let late = injector.press(a, ms(10)).unwrap();
        assert_eq!(late.taken, Taken::NotBy(ms(240)));
        assert_eq!(world.key_reports(), []);
        let replaced = injector.release(a, ms(10)).unwrap();
        assert_eq!(replaced.taken, Taken::NotBy(ms(250)));
        world.wait_until(ms(1_000));
        assert_eq!(world.key_reports(), [(ms(260), vec![])]);
    }

    #[test]
    fn a_broken_control_link_is_told_from_an_untaken_report() {
        let (world, mut injector) = bench();
        let a = key(0x04);
        // The link breaks during the wait for a report that the board does
        // not take.
        world.knobs().injector.never_taken = true;
        world.knobs().injector.link_lost_at = Some(ms(60));
        let error = injector.press(a, ms(100)).unwrap_err();
        assert!(matches!(error, InjectError::LinkLost { .. }), "{error}");
        assert_eq!(world.now(), ms(60));
        // Once it is broken, every command says so at once.
        let error = injector.release_all(ms(100)).unwrap_err();
        assert!(matches!(error, InjectError::LinkLost { .. }), "{error}");
        assert_eq!(world.now(), ms(60));
        // One that breaks during a hold is noticed when the release is due:
        // the press is not forgotten, and the board still sees the key as
        // held.
        world.knobs().injector = InjectorKnobs {
            link_lost_at: Some(ms(1_000)),
            ..Default::default()
        };
        let held = injector.hold(a, ms(2_000), ms(100)).unwrap();
        assert_eq!(held.press.taken, Taken::At(ms(60)));
        let error = held.release.unwrap_err();
        assert!(matches!(error, InjectError::LinkLost { .. }), "{error}");
        assert_eq!(world.now(), ms(2_060));
        assert_eq!(world.key_reports(), [(ms(60), vec![a])]);
        // A report that the board takes after the break does not hide it, and
        // one that it took before the break is still reported as taken.
        world.knobs().injector = InjectorKnobs {
            taken_after: ms(50),
            link_lost_at: Some(ms(2_090)),
            ..Default::default()
        };
        let error = injector.release(a, ms(100)).unwrap_err();
        assert!(matches!(error, InjectError::LinkLost { .. }), "{error}");
        assert_eq!(world.now(), ms(2_090));
        world.wait_until(ms(2_110));
        assert_eq!(world.key_reports().last(), Some(&(ms(2_110), vec![])));
        world.knobs().injector.link_lost_at = Some(ms(2_200));
        let pressed = injector.press(a, ms(100)).unwrap();
        assert_eq!(pressed.taken, Taken::At(ms(2_160)));
        world.knobs().injector.link_lost_at = Some(ms(2_210));
        let error = injector.release(a, ms(100)).unwrap_err();
        assert!(matches!(error, InjectError::LinkLost { .. }), "{error}");
        // Nor is an injector that fails over a working link one that lost it.
        world.knobs().injector = InjectorKnobs {
            fails: true,
            ..Default::default()
        };
        let error = injector.release_all(ms(100)).unwrap_err();
        assert!(matches!(error, InjectError::Device { .. }), "{error}");
    }

    #[test]
    fn a_device_that_cannot_tell_reports_the_time_as_unknown() {
        let (world, mut injector) = bench();
        let a = key(0x04);
        world.knobs().injector.cannot_tell = true;
        for never_taken in [false, true] {
            world.knobs().injector.never_taken = never_taken;
            let sent_at = world.now();
            let taken = Taken::Unknown;
            let sent = Ok(Injected { sent_at, taken });
            assert_eq!(injector.press(a, ms(100)), sent);
            assert_eq!(world.now(), sent_at, "it does not wait");
        }
        let held = injector.hold(a, ms(2_000), ms(100)).unwrap();
        assert_eq!(held.release.unwrap().sent_at, ms(2_000));
    }

    #[test]
    fn release_all_sends_one_report_with_no_key_down() {
        let (world, mut injector) = bench();
        for usage in [0xE1, 0x04, 0x05] {
            injector.press(key(usage), ms(0)).unwrap();
        }
        world.wait_until(ms(10));
        let released = Injected {
            sent_at: ms(10),
            taken: Taken::At(ms(10)),
        };
        assert_eq!(injector.release_all(ms(0)), Ok(released));
        let reports = world.key_reports();
        assert_eq!(reports.len(), 4);
        assert_eq!(reports[2].1, [key(0x04), key(0x05), key(0xE1)]);
        assert_eq!(reports[3], (ms(10), vec![]));
    }

    #[test]
    fn a_seventh_key_is_refused_without_a_report() {
        let (world, mut injector) = bench();
        assert_eq!(Key::new(0x03), None);
        assert_eq!(Key::new(0xE8), None);
        // Modifiers do not count, nor does a key that is held already.
        for usage in [0xE0, 0xE7, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x09] {
            injector.press(key(usage), ms(0)).unwrap();
        }
        let reports = world.key_reports();
        assert_eq!(reports.last().unwrap().1.len(), 8);
        let error = injector.press(key(0x0A), ms(0)).unwrap_err();
        assert!(matches!(error, InjectError::Refused { .. }), "{error}");
        assert_eq!(world.key_reports(), reports);
        // The refused key is not held either.
        injector.release(key(0x04), ms(0)).unwrap();
        let held = world.key_reports().pop().unwrap().1;
        assert!(!held.contains(&key(0x0A)));
        assert!(injector.press(key(0x0A), ms(0)).is_ok());
    }
}
