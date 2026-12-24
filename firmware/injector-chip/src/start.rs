//! Why the chip started, and how often since power came on.
//!
//! The scratch registers 0 and 1 of the watchdog keep the number of starts and
//! a mark across a reset by the watchdog and one of the processor alone. The
//! boot ROM and the library use neither. A loss of power, the RUN pin and a
//! debugger that resets the whole chip clear them (section 12.9.5).

use kyto_link::Reset;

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

/// How the chip started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Started {
    /// This start included.
    pub starts: u32,
    pub reset: Reset,
}

/// Says how the chip started, and counts it. To be called once after each
/// start.
pub fn started(registers: &impl Registers) -> Started {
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
    Started { starts, reset }
}

/// Turns the pull-up off and restarts the chip; the next start says why. To be
/// called with the interrupts off, and what it interrupts must not go on: that
/// may be turning the pull-up on.
pub fn restart(registers: &impl Registers, why: Reset) {
    // The latches of the pins would keep the pull-up on over the reset.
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
