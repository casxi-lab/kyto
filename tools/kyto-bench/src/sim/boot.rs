//! The simulated devices that choose how the board boots: the one that sets
//! its signals and the loader that hands it a payload over USB.

use kyto_bench_core::board::Level;
use kyto_bench_core::names::GenerationName;

use crate::device::{DeviceError, Loading, Nanos, Role, SignalControl, UsbLoader};

use super::world::SimWorld;

/// The device that sets the signals of the board. [`SimWorld::signals_set`]
/// gives its commands; what the simulated board does with a level is up to
/// the script of its console.
pub struct SimSignals {
    world: SimWorld,
}

/// Faults of the device that sets the signals.
#[derive(Clone, Debug, Default)]
pub struct SignalKnobs {
    /// Every command from this one on, counted from 0, fails before it is
    /// sent.
    pub fails_from: Option<usize>,
    /// How long it takes to send a command.
    pub takes: Nanos,
}

impl SimSignals {
    /// The device that sets the signals of `world`.
    pub fn new(world: &SimWorld) -> Self {
        let world = world.clone();
        Self { world }
    }
}

impl SignalControl for SimSignals {
    fn set(&mut self, signal: &str, level: Level) -> Result<Nanos, DeviceError> {
        let mut world = self.world.borrow_mut();
        let fails = world.knobs.signals.fails_from;
        if fails.is_some_and(|from| world.signals.len() >= from) {
            return Err(DeviceError::new(
                Role::BootControl,
                "the simulated device could not send the command",
            ));
        }
        let at = world.now.saturating_add(world.knobs.signals.takes);
        world.now = at;
        world.signals.push((at, signal.into(), level));
        Ok(at)
    }
}

/// The loader. A board whose supply is on waits for a payload and takes it at
/// once, unless a knob changes that; [`SimWorld::loaded`] gives what it took.
pub struct SimUsbLoader {
    world: SimWorld,
    /// When the board asked for the first file.
    asked_at: Option<Nanos>,
    /// Whether it handed the payload over since it was stopped last.
    complete: bool,
}

/// Faults of the loader and of the board that it serves.
#[derive(Clone, Debug, Default)]
pub struct LoaderKnobs {
    /// The board does not wait for a payload over USB.
    pub no_board: bool,
    /// How long it takes to hand the payload over.
    pub takes: Nanos,
    /// Every hand-over fails.
    pub fails: bool,
    /// It does not stop.
    pub stop_fails: bool,
    /// How long it takes to stop.
    pub stop_takes: Nanos,
}

impl SimUsbLoader {
    /// The loader of `world`.
    pub fn new(world: &SimWorld) -> Self {
        let (world, asked_at, complete) = (world.clone(), None, false);
        Self {
            world,
            asked_at,
            complete,
        }
    }
}

impl UsbLoader for SimUsbLoader {
    fn load(&mut self, generation: &GenerationName, until: Nanos) -> Result<Loading, DeviceError> {
        let mut world = self.world.borrow_mut();
        let knobs = world.knobs.loader.clone();
        if knobs.fails {
            let detail = "the simulated loader failed";
            return Err(DeviceError::new(Role::UsbLoader, detail));
        }
        if self.complete {
            return Ok(Loading::Complete);
        }
        let until = until.max(world.now);
        if knobs.no_board || !world.supply_on() {
            world.now = until;
            return Ok(Loading::NoBoard);
        }
        let asked_at = *self.asked_at.get_or_insert(world.now);
        let done = asked_at.saturating_add(knobs.takes);
        if done > until {
            world.now = until;
            return Ok(Loading::Underway);
        }
        world.now = world.now.max(done);
        world.loaded.push((done, *generation));
        self.complete = true;
        Ok(Loading::Complete)
    }

    fn stop(&mut self) -> Result<(), DeviceError> {
        (self.asked_at, self.complete) = (None, false);
        let mut world = self.world.borrow_mut();
        world.now = world.now.saturating_add(world.knobs.loader.stop_takes);
        match world.knobs.loader.stop_fails {
            true => Err(DeviceError::new(
                Role::UsbLoader,
                "the simulated loader does not stop",
            )),
            false => Ok(()),
        }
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

    #[test]
    fn a_signal_is_set_when_its_command_is_sent() {
        let world = SimWorld::new();
        let mut signals = SimSignals::new(&world);
        world.knobs().signals.fails_from = Some(1);
        world.wait_until(ms(5));
        assert_eq!(signals.set("usb_boot", Level::Low), Ok(ms(5)));
        let error = signals.set("usb_boot", Level::High).unwrap_err();
        assert_eq!(error.role, Role::BootControl);
        let set = (ms(5), "usb_boot".to_string(), Level::Low);
        assert_eq!(world.signals_set(), [set]);
    }

    #[test]
    fn the_loader_hands_a_payload_only_to_a_board_that_waits_for_it() {
        let (world, generation) = (SimWorld::new(), GenerationName::new(1).unwrap());
        let mut loader = SimUsbLoader::new(&world);
        assert_eq!(loader.load(&generation, ms(5)), Ok(Loading::NoBoard));
        assert_eq!(world.now(), ms(5));
        SimRelay::new(&world).command(PowerState::On).unwrap();
        world.knobs().loader.no_board = true;
        assert_eq!(loader.load(&generation, ms(10)), Ok(Loading::NoBoard));
        world.knobs().loader = LoaderKnobs {
            takes: ms(7),
            ..Default::default()
        };
        // It goes on where it was, and a time that has passed does not wait.
        assert_eq!(loader.load(&generation, ms(15)), Ok(Loading::Underway));
        assert_eq!(loader.load(&generation, ms(12)), Ok(Loading::Underway));
        assert_eq!(world.now(), ms(15));
        assert_eq!(loader.load(&generation, ms(30)), Ok(Loading::Complete));
        assert_eq!(
            (world.now(), world.loaded()),
            (ms(17), vec![(ms(17), generation)])
        );
        // It stays complete until it is stopped, and then begins again.
        assert_eq!(loader.load(&generation, ms(20)), Ok(Loading::Complete));
        assert_eq!((world.now(), world.loaded().len()), (ms(17), 1));
        assert_eq!(loader.stop(), Ok(()));
        assert_eq!(loader.load(&generation, ms(20)), Ok(Loading::Underway));
        assert_eq!(loader.stop(), Ok(()));
        assert_eq!(loader.load(&generation, ms(25)), Ok(Loading::Underway));
        assert_eq!(loader.load(&generation, ms(30)), Ok(Loading::Complete));
        assert_eq!(world.now(), ms(27));
        world.knobs().loader.fails = true;
        let error = loader.load(&generation, ms(40)).unwrap_err();
        assert_eq!(error.role, Role::UsbLoader);
    }
}
