//! What the image needs of the chip beyond the library: the watchdog with its
//! whole reset scope, and the end of a run after a fault.
//!
//! The sections named here are those of the RP2350 datasheet; the lines are
//! those of `embassy-rp` 0.10.0.

use core::panic::PanicInfo;

use embassy_rp::Peri;
use embassy_rp::pac;
use embassy_rp::pac::psm::regs::Wdsel;
use embassy_rp::peripherals::WATCHDOG;
use embassy_rp::watchdog::Watchdog;
use embassy_time::Duration;

/// What a reset by the watchdog covers: every stage of the power-on sequence
/// but the first, the cold reset of the processors (section 7.4.4, WDSEL). The
/// boot ROM resets the chip with the same value.
const RESET_SCOPE: Wdsel = Wdsel(0x01ff_fffe);

/// How long to wait, in cycles of the processor, for a register block that
/// leaves its reset and for the clock of the power manager to change. The source
/// of the boot ROM names about 5 cycles of the reference clock for the second,
/// which are 63 at 150 MHz.
const SETTLE: u32 = 1000;

/// Starts the watchdog. It counts on while a debugger holds the processor, so
/// that nothing but the main loop keeps the chip from being reset. A run whose
/// watchdog would not reset the whole chip ends here.
///
/// The watchdog does not cover `embassy_rp::init`, which waits for the crystal
/// without a limit: a chip whose crystal does not start stays there. An image
/// that can turn the USB pull-up on has to start the watchdog before that.
pub fn start_watchdog(peripheral: Peri<'static, WATCHDOG>, timeout: Duration) -> Watchdog {
    let mut watchdog = Watchdog::new(peripheral);
    watchdog.pause_on_debug(false);
    watchdog.start(timeout);
    // `start` writes the reset scope of the RP2040, whose bits mean other
    // stages here (`src/watchdog.rs`, lines 74 to 79), so it is written after.
    assert!(set_reset_scope(), "the reset scope does not read back");
    watchdog
}

/// Sets what a reset by the watchdog covers, and says whether both registers
/// read back as written. The clock of the power manager must leave the
/// reference clock before a reset that covers the clocks (section 12.15.2,
/// AUXCTRL, bit 0). The block that holds that bit starts in its reset (section
/// 7.5.3, RESET, bit 20). `embassy_rp::init` releases it; after a fault before
/// that it is released here.
fn set_reset_scope() -> bool {
    pac::RESETS.reset().modify(|value| value.set_syscfg(false));
    cortex_m::asm::delay(SETTLE);
    pac::SYSCFG
        .auxctrl()
        .modify(|value| value.set_auxctrl(value.auxctrl() | 1));
    pac::PSM.wdsel().write_value(RESET_SCOPE);
    cortex_m::asm::delay(SETTLE);
    pac::SYSCFG.auxctrl().read().auxctrl() & 1 == 1 && pac::PSM.wdsel().read() == RESET_SCOPE
}

/// Ends a run after a fault: the watchdog resets the chip at once. The
/// processor's own reset request would leave the peripherals as they are. The
/// bit that asks for the reset is TRIGGER (section 12.9.7, CTRL). It is written
/// here and not by the library's `trigger_reset`, which puts the reset scope of
/// the RP2040 back first (`src/watchdog.rs`, lines 120 to 128). A reset with less
/// than the whole scope is still better than none, so what the registers read
/// back does not count here.
fn reset() -> ! {
    cortex_m::interrupt::disable();
    set_reset_scope();
    pac::WATCHDOG.ctrl().modify(|value| value.set_trigger(true));
    loop {
        cortex_m::asm::nop();
    }
}

#[panic_handler]
fn panic(_: &PanicInfo) -> ! {
    reset()
}

/// The handlers of the exceptions and of every interrupt that no driver took.
/// The default ones would stop in an endless loop.
#[allow(
    unsafe_code,
    reason = "the attributes of `cortex-m-rt` take only unsafe functions here"
)]
mod faults {
    use cortex_m_rt::exception;

    // SAFETY: the handler reads and writes no memory of the interrupted code,
    // and never returns to it.
    #[exception(trampoline = false)]
    unsafe fn HardFault() -> ! {
        super::reset()
    }

    // SAFETY: as above.
    #[exception]
    unsafe fn DefaultHandler(_: i16) -> ! {
        super::reset()
    }
}
