//! The end of a run: after a fault, or when the main loop hangs, the pull-up
//! goes off and the chip starts again.
//!
//! `injector-logic` says when the main loop hangs, and `injector-chip` what ends
//! a run. What is here has no test on the host: the timer, the interrupt, and
//! that nothing runs on afterwards.

use core::panic::PanicInfo;

use cortex_m::peripheral::SYST;
use cortex_m::peripheral::syst::SystClkSource;
use embassy_rp::clocks::clk_sys_freq;
use injector_logic::{LOOKS, MainLoop};
use kyto_link::Reset;

use crate::registers::Hardware;

pub static MAIN_LOOP: MainLoop = MainLoop::new();

/// Starts the watch on the main loop. To be called when the clocks are set up.
pub fn watch_main_loop(mut timer: SYST) {
    timer.set_clock_source(SystClkSource::Core);
    timer.set_reload(clk_sys_freq() / LOOKS - 1);
    timer.clear_current();
    timer.enable_interrupt();
    timer.enable_counter();
}

/// Turns the pull-up off and restarts the chip; the next start says why.
pub fn restart(why: Reset) -> ! {
    cortex_m::interrupt::disable();
    injector_chip::restart(&Hardware, why);
    loop {
        cortex_m::asm::nop();
    }
}

#[panic_handler]
fn panic(_: &PanicInfo) -> ! {
    restart(Reset::Fault)
}

/// The handlers of the exceptions and of every interrupt that no driver took.
/// The default ones would stop in an endless loop.
#[allow(
    unsafe_code,
    reason = "the attributes of `cortex-m-rt` take only unsafe functions for two of these"
)]
mod handlers {
    use cortex_m_rt::exception;
    use kyto_link::Reset;

    use super::{MAIN_LOOP, restart};

    #[exception]
    fn SysTick() {
        if MAIN_LOOP.hangs() {
            restart(Reset::Hang);
        }
    }

    // SAFETY: the handler reads and writes no memory of the interrupted code,
    // and never returns to it.
    #[exception(trampoline = false)]
    unsafe fn HardFault() -> ! {
        restart(Reset::Fault)
    }

    // SAFETY: as above.
    #[exception]
    unsafe fn DefaultHandler(_: i16) -> ! {
        restart(Reset::Fault)
    }
}
