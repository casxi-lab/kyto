//! Where the registers are.

use injector_chip::Register;

// The base addresses (RP2350 datasheet, sections 2.2.4 and 2.2.5).
const SYSCFG: usize = 0x4000_8000;
const CLOCKS: usize = 0x4001_0000;
const PSM: usize = 0x4001_8000;
const RESETS: usize = 0x4002_0000;
const WATCHDOG: usize = 0x400d_8000;
const POWMAN: usize = 0x4010_0000;
const TICKS: usize = 0x4010_8000;
const USB_MEMORY: usize = 0x5010_0000;
const USB: usize = 0x5011_0000;

/// The offsets in the lists of registers of the datasheet.
fn datasheet(register: Register) -> usize {
    match register {
        Register::Reset => RESETS,
        Register::ResetDone => RESETS + 0x8,
        Register::UsbClock => CLOCKS + 0x60,
        Register::UsbClockDivider => CLOCKS + 0x64,
        Register::Auxiliary => SYSCFG + 0x14,
        Register::ResetScope => PSM + 0x8,
        Register::ChipReset => POWMAN + 0x2c,
        Register::TickControl => TICKS + 0x30,
        Register::TickCycles => TICKS + 0x34,
        Register::WatchdogControl => WATCHDOG,
        Register::WatchdogLoad => WATCHDOG + 0x4,
        Register::WatchdogReason => WATCHDOG + 0x8,
        Register::Scratch0 => WATCHDOG + 0xc,
        Register::Scratch1 => WATCHDOG + 0x10,
        Register::MainControl => USB + 0x40,
        Register::FrameNumber => USB + 0x48,
        Register::SerialControl => USB + 0x4c,
        Register::SerialStatus => USB + 0x50,
        Register::Abort => USB + 0x60,
        Register::AbortDone => USB + 0x64,
        Register::Muxing => USB + 0x74,
        Register::PhyOverride => USB + 0x80,
        Register::PullDownTrim => USB + 0x84,
        Register::LineStateTuning => USB + 0x88,
        Register::InterruptEnable => USB + 0x90,
        Register::TransmitErrors => USB + 0x10c,
        Register::ReceiveErrors => USB + 0x110,
        Register::StateWatchdog => USB + 0x114,
        // Four bytes for each direction of each endpoint, IN before OUT.
        Register::ControlIn => USB_MEMORY + 0x80,
        Register::ControlOut => USB_MEMORY + 0x80 + 4,
        Register::KeyboardBuffer => USB_MEMORY + 0x80 + 8,
    }
}

#[test]
fn every_register_is_at_its_address() {
    // One that is added has to go into the list above and into this one.
    for register in [
        Register::Reset,
        Register::ResetDone,
        Register::UsbClock,
        Register::UsbClockDivider,
        Register::Auxiliary,
        Register::ResetScope,
        Register::ChipReset,
        Register::TickControl,
        Register::TickCycles,
        Register::WatchdogControl,
        Register::WatchdogLoad,
        Register::WatchdogReason,
        Register::Scratch0,
        Register::Scratch1,
        Register::FrameNumber,
        Register::SerialStatus,
        Register::Abort,
        Register::AbortDone,
        Register::InterruptEnable,
        Register::TransmitErrors,
        Register::ReceiveErrors,
        Register::PullDownTrim,
        Register::LineStateTuning,
        Register::StateWatchdog,
        Register::MainControl,
        Register::SerialControl,
        Register::Muxing,
        Register::PhyOverride,
        Register::ControlIn,
        Register::ControlOut,
        Register::KeyboardBuffer,
    ] {
        assert_eq!(register.address(), datasheet(register), "{register:?}");
    }
}
