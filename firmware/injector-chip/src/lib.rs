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

mod connected;
mod control;
pub mod device;
pub mod pullup;
mod start;
mod usb;
pub mod watchdog;

pub use connected::Connected;
pub use control::{Control, board_went_on};
pub use start::{begin, restart};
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
    /// USB: SOF_RD, SIE_STATUS, EP_ABORT, EP_ABORT_DONE, INTE, EP_TX_ERROR,
    /// EP_RX_ERROR, USBPHY_TRIM, LINESTATE_TUNING and DEV_SM_WATCHDOG (section
    /// 12.7.5).
    FrameNumber,
    SerialStatus,
    Abort,
    AbortDone,
    InterruptEnable,
    TransmitErrors,
    ReceiveErrors,
    PullDownTrim,
    LineStateTuning,
    StateWatchdog,
    /// USB: MAIN_CTRL, SIE_CTRL, USB_MUXING and USBPHY_DIRECT_OVERRIDE (section
    /// 12.7.5).
    MainControl,
    SerialControl,
    Muxing,
    PhyOverride,
    /// The buffer controls of the endpoints 0 IN, 0 OUT and 1 IN in the memory
    /// of the USB controller (section 12.7.3.7.4).
    ControlIn,
    ControlOut,
    KeyboardBuffer,
}

impl Register {
    /// Where the register is in the memory of the chip.
    pub const fn address(self) -> usize {
        match self {
            Register::Auxiliary => 0x4000_8014,
            Register::UsbClock => 0x4001_0060,
            Register::UsbClockDivider => 0x4001_0064,
            Register::ResetScope => 0x4001_8008,
            Register::Reset => 0x4002_0000,
            Register::ResetDone => 0x4002_0008,
            Register::WatchdogControl => 0x400d_8000,
            Register::WatchdogLoad => 0x400d_8004,
            Register::WatchdogReason => 0x400d_8008,
            Register::Scratch0 => 0x400d_800c,
            Register::Scratch1 => 0x400d_8010,
            Register::ChipReset => 0x4010_002c,
            Register::TickControl => 0x4010_8030,
            Register::TickCycles => 0x4010_8034,
            Register::ControlIn => 0x5010_0080,
            Register::ControlOut => 0x5010_0084,
            Register::KeyboardBuffer => 0x5010_0088,
            Register::MainControl => 0x5011_0040,
            Register::FrameNumber => 0x5011_0048,
            Register::SerialControl => 0x5011_004c,
            Register::SerialStatus => 0x5011_0050,
            Register::Abort => 0x5011_0060,
            Register::AbortDone => 0x5011_0064,
            Register::Muxing => 0x5011_0074,
            Register::PhyOverride => 0x5011_0080,
            Register::PullDownTrim => 0x5011_0084,
            Register::LineStateTuning => 0x5011_0088,
            Register::InterruptEnable => 0x5011_0090,
            Register::TransmitErrors => 0x5011_010c,
            Register::ReceiveErrors => 0x5011_0110,
            Register::StateWatchdog => 0x5011_0114,
        }
    }
}
