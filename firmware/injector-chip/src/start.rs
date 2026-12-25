//! The first steps of the firmware, why the chip started, and how often since
//! power came on.
//!
//! The scratch registers 0 and 1 of the watchdog keep the number of starts and
//! a mark across a reset by the watchdog and one of the processor alone. The
//! boot ROM and the library use neither. A loss of power, the RUN pin and a
//! debugger that resets the whole chip clear them (sections 7.3.1 and 12.9.5).

use injector_logic::Start;
use kyto_link::{Identity, Reset};

use crate::{Register, Registers, pullup, watchdog};

/// The mark in all but the lowest byte, which says why the firmware restarts
/// the chip.
const MARK: u32 = 0x6b79_7400;

/// Section 12.9.7, REASON: the watchdog ran out, or was asked to reset.
const BY_WATCHDOG: u32 = 0b11;

/// Section 6.4, CHIP_RESET: what the last reset of the whole chip was.
const CHIP_RESETS: [(u32, Reset); 6] = [
    (16, Reset::PowerOn),
    (17, Reset::BrownOut),
    (18, Reset::RunPin),
    // A request on the debug port, a rescue, and the hazard debugger.
    (19, Reset::Debugger),
    (21, Reset::Debugger),
    (27, Reset::Debugger),
];

/// What the firmware does first after every start. It turns the pull-up off,
/// which may still be on from the run before, and starts the watchdog. Then
/// `library` sets the chip up: it waits for the crystal without a limit, so the
/// watchdog has to run before it. The pull-up is looked at last.
///
/// The decisions begin only with the [`Start`] that this gives, so the injector
/// cannot say `started` before the pull-up was turned off. A host that knows when
/// a reset began takes the time until `started` as the longest that the pull-up
/// can have stayed on.
pub fn begin<T>(
    registers: &impl Registers,
    timeout_us: u32,
    library: impl FnOnce() -> (T, Identity),
) -> (T, Start) {
    pullup::off(registers);
    watchdog::start(registers, timeout_us);
    let (starts, reset) = count(registers);
    let (chip, identity) = library();
    let start = Start {
        identity,
        starts,
        reset,
        pull_up: pullup::is_on(registers),
    };
    (chip, start)
}

/// How often the chip has started, this start included, and why it did.
fn count(registers: &impl Registers) -> (u32, Reset) {
    let word = registers.read(Register::Scratch1);
    let marked = word & !0xff == MARK;
    let by_watchdog = registers.read(Register::WatchdogReason) & BY_WATCHDOG != 0;
    let reset = match (marked, by_watchdog) {
        (true, true) => match Reset::from_code(word as u8) {
            Some(why @ (Reset::Fault | Reset::Hang)) => why,
            _ => Reset::Watchdog,
        },
        // Such a reset clears the reason and leaves the scratch registers.
        (true, false) => Reset::Debugger,
        // The boot ROM starts a program by the watchdog as well.
        (false, true) => Reset::BootRom,
        (false, false) => chip_reset(registers.read(Register::ChipReset)),
    };
    let starts = if marked {
        registers.read(Register::Scratch0).saturating_add(1)
    } else {
        1
    };
    registers.write(Register::Scratch0, starts);
    registers.write(Register::Scratch1, MARK);
    (starts, reset)
}

/// Turns the pull-up off and restarts the chip; the next start says why. To be
/// called with the interrupts off, and what it interrupts must not go on: that
/// may be turning the pull-up on.
pub fn restart(registers: &impl Registers, why: Reset) {
    // The latches of the pins could keep the pull-up on over the reset.
    pullup::off(registers);
    registers.write(Register::Scratch1, MARK | u32::from(why.code()));
    watchdog::reset(registers);
}

fn chip_reset(register: u32) -> Reset {
    CHIP_RESETS
        .iter()
        .find(|(bit, _)| register & 1 << bit != 0)
        .map_or(Reset::Unknown, |(_, reset)| *reset)
}
