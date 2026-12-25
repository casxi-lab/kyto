//! The watchdog, without that of the library: its `start` writes the reset
//! scope of the RP2040, whose bits mean other stages here
//! (`src/watchdog.rs`, lines 74 to 79), and so does its `trigger_reset`
//! (lines 120 to 128).

use kyto_link::Faults;

use crate::{Register, Registers};

/// What a reset by the watchdog covers: every stage of the power-on sequence
/// but the first, the cold reset of the processors (section 7.4.4, WDSEL). The
/// boot ROM resets the chip with the same value.
const RESET_SCOPE: u32 = 0x01ff_fffe;

/// SYSCFG in the RESET register (section 7.5.3, bit 20).
const SYSCFG: u32 = 1 << 20;

/// Takes the clock of the power manager off the reference clock (section
/// 12.15.2, AUXCTRL, bit 0). That must be so before a reset that covers the
/// clocks.
const POWER_CLOCK: u32 = 1;

/// Section 8.5.2, WATCHDOG_CTRL.
const TICK_ENABLE: u32 = 1;
const TICK_RUNNING: u32 = 1 << 1;

/// The cycles of the reference clock in a tick: a microsecond of the 12 MHz
/// crystal. Before the crystal runs, the reference clock is an oscillator on
/// the chip that is slower, or up to twice as fast, and the watchdog with it.
const TICK_CYCLES: u32 = 12;

/// Section 12.9.7, CTRL.
const TRIGGER: u32 = 1 << 31;
const ENABLE: u32 = 1 << 30;
const PAUSES: u32 = 0b111 << 24;

/// How long to wait, in cycles of the processor, for a register block that
/// leaves its reset and for the clock of the power manager to change. The source
/// of the boot ROM names about 5 cycles of the reference clock for the second,
/// which are 63 at 150 MHz.
const SETTLE: u32 = 1000;

/// Starts the watchdog, whatever state it is in. It needs none of the clocks
/// that the library sets up, so it can run before them. It counts on while a
/// debugger holds the processor, so that nothing but the main loop keeps the
/// chip from being reset.
pub fn start(registers: &impl Registers, timeout_us: u32) {
    registers.write(Register::WatchdogControl, 0);
    registers.write(Register::TickControl, 0);
    registers.write(Register::TickCycles, TICK_CYCLES);
    registers.write(Register::TickControl, TICK_ENABLE);
    set_scope(registers);
    feed(registers, timeout_us);
    registers.write(Register::WatchdogControl, ENABLE);
}

/// Gives the main loop this much time again, at most 16 seconds.
pub fn feed(registers: &impl Registers, timeout_us: u32) {
    registers.write(Register::WatchdogLoad, timeout_us);
}

/// What the registers of the watchdog say that is not as [`start`] left it.
pub fn faults(registers: &impl Registers) -> Faults {
    let holds = |register, bits| registers.read(register) & bits == bits;
    let mut faults = Faults::NONE;
    let covers = registers.read(Register::ResetScope) == RESET_SCOPE
        && holds(Register::Auxiliary, POWER_CLOCK)
        && registers.read(Register::TickCycles) == TICK_CYCLES
        && holds(Register::TickControl, TICK_ENABLE | TICK_RUNNING)
        && holds(Register::WatchdogControl, ENABLE);
    if !covers {
        faults = faults.with(Faults::WATCHDOG_SCOPE);
    }
    if registers.read(Register::WatchdogControl) & PAUSES != 0 {
        faults = faults.with(Faults::WATCHDOG_PAUSE);
    }
    faults
}

/// Asks the watchdog to reset the chip at once (section 12.9.7, CTRL,
/// TRIGGER). The processor's own reset request would leave the peripherals as
/// they are. A reset with less than the whole scope is still better than none,
/// so what the registers read back does not count here.
pub fn reset(registers: &impl Registers) {
    set_scope(registers);
    let control = registers.read(Register::WatchdogControl);
    registers.write(Register::WatchdogControl, control | TRIGGER);
}

/// Sets what a reset by the watchdog covers. The block that holds the bit for
/// the clock starts in its reset, which the library releases later.
fn set_scope(registers: &impl Registers) {
    let reset = registers.read(Register::Reset);
    registers.write(Register::Reset, reset & !SYSCFG);
    registers.wait(SETTLE);
    let auxiliary = registers.read(Register::Auxiliary);
    registers.write(Register::Auxiliary, auxiliary | POWER_CLOCK);
    registers.write(Register::ResetScope, RESET_SCOPE);
    registers.wait(SETTLE);
}
