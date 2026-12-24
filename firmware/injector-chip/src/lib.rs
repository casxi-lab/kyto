//! What the image of the key injector does to the registers of the RP2350 that
//! its library leaves out or gets wrong: the watchdog with its whole reset
//! scope, why the chip started, the tuning of the USB controller, the pull-up
//! that connects it, and the one report that waits in it.
//!
//! The registers are behind [`Registers`]. The image gives those of the chip,
//! and the tests give their own, which keep every read and write in its order.
//!
//! The sections named here are those of the RP2350 datasheet; the lines are
//! those of `embassy-rp` 0.10.0.

#![no_std]

mod control;
pub mod device;
pub mod pullup;
mod start;
mod usb;
pub mod watchdog;

pub use control::Control;
pub use start::{Started, restart, started};
pub use usb::{Back, Bus, FrameWatch, Heard, KEYBOARD, Keyboard, controller_faults, tune};

/// The registers of the chip.
pub trait Registers {
    fn read(&self, register: Register) -> u32;
    fn write(&self, register: Register, value: u32);
    /// Lets at least this many cycles of the processor go by.
    fn wait(&self, cycles: u32);
}

/// A register that this package reads or writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Register {
    /// RESETS: RESET and RESET_DONE (section 7.5.3).
    Reset,
    ResetDone,
    /// CLOCKS: CLK_USB_CTRL and CLK_USB_DIV (section 8.1.7).
    UsbClock,
    UsbClockDivider,
    /// SYSCFG: AUXCTRL (section 12.15.2).
    Auxiliary,
    /// PSM: WDSEL (section 7.4.4).
    ResetScope,
    /// POWMAN: CHIP_RESET (section 6.4).
    ChipReset,
    /// TICKS: WATCHDOG_CTRL and WATCHDOG_CYCLES (section 8.5.2).
    TickControl,
    TickCycles,
    /// WATCHDOG: CTRL, LOAD, REASON, SCRATCH0 and SCRATCH1 (section 12.9.7).
    WatchdogControl,
    WatchdogLoad,
    WatchdogReason,
    Scratch0,
    Scratch1,
    /// USB: SOF_RD, SIE_STATUS, EP_ABORT, EP_ABORT_DONE, EP_TX_ERROR,
    /// LINESTATE_TUNING and DEV_SM_WATCHDOG (section 12.7.5).
    FrameNumber,
    SerialStatus,
    Abort,
    AbortDone,
    TransmitErrors,
    LineStateTuning,
    StateWatchdog,
    /// USB: MAIN_CTRL, SIE_CTRL, USB_MUXING and USBPHY_DIRECT_OVERRIDE (section
    /// 12.7.5).
    MainControl,
    SerialControl,
    Muxing,
    PhyOverride,
    /// The buffer control of the endpoint 1 IN in the memory of the USB
    /// controller (section 12.7.3.7.4).
    KeyboardBuffer,
}
