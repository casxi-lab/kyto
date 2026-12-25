//! The watchdog: what it resets, and in which order that is set.

mod common;

use common::Chip;
use injector_chip::Register::{
    Auxiliary, Reset, ResetScope, TickControl, TickCycles, WatchdogControl, WatchdogLoad,
};
use injector_chip::{Register, Registers, watchdog};
use kyto_link::Faults;

const ENABLE: u32 = 1 << 30;
const TRIGGER: u32 = 1 << 31;
/// What the registers hold after a reset (sections 7.5.3 and 12.9.7).
const AFTER_RESET: [(Register, u32); 2] = [(Reset, 0x1fff_ffff), (WatchdogControl, 0x0700_0000)];
/// Every stage but the cold reset of the processors (section 7.4.4).
const SCOPE: u32 = 0x01ff_fffe;
/// The least cycles of the processor, at 150 MHz, in which the clock of the power
/// manager has changed: 5 of the reference clock at 12 MHz.
const SETTLED: u32 = 63;
/// What the library writes there: the bits of the RP2040.
const SCOPE_OF_THE_LIBRARY: u32 = 0x0001_fffc;

/// Checks that the block with the bit for the clock had time to leave its reset,
/// and the clock to change, before anything could reset the chip.
fn assert_settled(chip: &Chip) {
    let waits = chip.waits();
    let after: Vec<_> = waits.iter().map(|(last, _)| *last).collect();
    assert_eq!(after, [Some(Reset), Some(ResetScope)]);
    assert!(waits.iter().all(|(_, cycles)| *cycles >= SETTLED));
}

#[test]
fn the_watchdog_runs_only_with_its_whole_scope() {
    let chip = Chip::new(&AFTER_RESET);
    watchdog::start(&chip, 500_000);
    assert_settled(&chip);
    assert_eq!(
        chip.writes(),
        [
            (WatchdogControl, 0),
            (TickControl, 0),
            (TickCycles, 12),
            (TickControl, 1),
            (Reset, 0x1fef_ffff),
            (Auxiliary, 1),
            (ResetScope, SCOPE),
            (WatchdogLoad, 500_000),
            (WatchdogControl, ENABLE),
        ]
    );
    assert_eq!(watchdog::faults(&chip), Faults::NONE);
}

#[test]
fn feeding_only_loads_the_counter() {
    let chip = Chip::new(&AFTER_RESET);
    watchdog::start(&chip, 500_000);
    chip.writes();
    watchdog::feed(&chip, 400_000);
    assert_eq!(chip.writes(), [(WatchdogLoad, 400_000)]);
}

#[test]
fn a_watchdog_that_is_not_as_it_was_set_is_a_fault() {
    for (register, value, fault) in [
        // The library's `start` and `trigger_reset`.
        (ResetScope, SCOPE_OF_THE_LIBRARY, Faults::WATCHDOG_SCOPE),
        // The cold reset of the processors as well.
        (ResetScope, SCOPE | 1, Faults::WATCHDOG_SCOPE),
        (Auxiliary, 0, Faults::WATCHDOG_SCOPE),
        (WatchdogControl, 0, Faults::WATCHDOG_SCOPE),
        (TickControl, 0, Faults::WATCHDOG_SCOPE),
        (TickCycles, 13, Faults::WATCHDOG_SCOPE),
        // One for each of the two processors and one for JTAG.
        (WatchdogControl, ENABLE | 1 << 24, Faults::WATCHDOG_PAUSE),
        (WatchdogControl, ENABLE | 1 << 25, Faults::WATCHDOG_PAUSE),
        (WatchdogControl, ENABLE | 1 << 26, Faults::WATCHDOG_PAUSE),
    ] {
        let chip = Chip::new(&AFTER_RESET);
        watchdog::start(&chip, 500_000);
        chip.write(register, value);
        assert_eq!(watchdog::faults(&chip), fault, "{register:?}: {value:#x}");
    }
    // Enabled, but its tick stands still, or is about to.
    for tick in [1, 2] {
        let chip = Chip::new(&AFTER_RESET);
        watchdog::start(&chip, 500_000);
        chip.set(TickControl, tick);
        assert_eq!(watchdog::faults(&chip), Faults::WATCHDOG_SCOPE);
    }
    // As a reset leaves it.
    let both = Faults::WATCHDOG_SCOPE.with(Faults::WATCHDOG_PAUSE);
    assert_eq!(watchdog::faults(&Chip::new(&AFTER_RESET)), both);
}

#[test]
fn a_reset_that_is_asked_for_has_the_whole_scope() {
    let chip = Chip::new(&AFTER_RESET);
    watchdog::start(&chip, 500_000);
    chip.write(ResetScope, SCOPE_OF_THE_LIBRARY);
    // The register has two more bits, which stay as they are.
    chip.write(Auxiliary, 0b110);
    chip.waits();
    chip.writes();
    watchdog::reset(&chip);
    assert_settled(&chip);
    assert_eq!(
        chip.writes(),
        [
            (Reset, 0x1fef_ffff),
            (Auxiliary, 0b111),
            (ResetScope, SCOPE),
            (WatchdogControl, ENABLE | TRIGGER),
        ]
    );
    // While other parts run, and before the watchdog was started. What is asked
    // for is only this reset, and no part goes back into its own.
    let chip = Chip::new(&[(Reset, 0x0000_00ff), (WatchdogControl, 0x0700_0000)]);
    watchdog::reset(&chip);
    let writes = chip.writes();
    assert_eq!(writes[0], (Reset, 0x0000_00ff));
    assert_eq!(writes[3], (WatchdogControl, 0x0700_0000 | TRIGGER));
}
