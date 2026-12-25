//! The watch on the main loop of the firmware. It comes before the watchdog of
//! the chip, which cannot turn the pull-up off first.

use core::sync::atomic::{AtomicU32, Ordering};

use crate::WATCHDOG_US;

/// How often a timer looks at the main loop, in a second.
pub const LOOKS: u32 = 100;

/// How many looks in a row may find that the main loop did not run: 100 ms. A
/// pass of it takes less than 1 ms.
const PATIENCE: u32 = 10;

/// The longest time from the last run of a main loop that hangs to the look that
/// says so.
pub const HANG_US: u64 = (PATIENCE as u64 + 1) * 1_000_000 / LOOKS as u64;
const _: () = assert!(HANG_US < WATCHDOG_US);

/// What the main loop and the interrupt of the timer share.
pub struct MainLoop {
    /// The looks since the main loop ran.
    unseen: AtomicU32,
}

impl MainLoop {
    pub const fn new() -> MainLoop {
        MainLoop {
            unseen: AtomicU32::new(0),
        }
    }

    /// The main loop calls this in each pass.
    pub fn runs(&self) {
        self.unseen.store(0, Ordering::Relaxed);
    }

    /// The timer calls this [`LOOKS`] times a second. Once it says that the main
    /// loop hangs, the pull-up has to go off and the chip to restart.
    #[must_use = "the firmware has to end the run"]
    pub fn hangs(&self) -> bool {
        self.unseen.fetch_add(1, Ordering::Relaxed) >= PATIENCE
    }
}

impl Default for MainLoop {
    fn default() -> MainLoop {
        MainLoop::new()
    }
}
