//! The registers of the chip, for the code in `injector-chip`, which is tested
//! without them.

use embassy_rp::pac;
use injector_chip::{Register, Registers};

/// The registers themselves.
pub struct Hardware;

#[allow(
    unsafe_code,
    reason = "one place that reads and writes by address, for the tests to replace"
)]
impl Registers for Hardware {
    fn read(&self, register: Register) -> u32 {
        // SAFETY: the address is that of a register, which any code may read
        // at any time.
        unsafe { address(register).read_volatile() }
    }

    fn write(&self, register: Register, value: u32) {
        // SAFETY: as above, and no register here lets the hardware write to the
        // memory of the program.
        unsafe { address(register).write_volatile(value) }
    }

    fn wait(&self, cycles: u32) {
        cortex_m::asm::delay(cycles);
    }
}

fn address(register: Register) -> *mut u32 {
    match register {
        Register::Reset => pac::RESETS.reset().as_ptr().cast(),
        Register::ResetDone => pac::RESETS.reset_done().as_ptr().cast(),
        Register::UsbClock => pac::CLOCKS.clk_usb_ctrl().as_ptr().cast(),
        Register::UsbClockDivider => pac::CLOCKS.clk_usb_div().as_ptr().cast(),
        Register::Auxiliary => pac::SYSCFG.auxctrl().as_ptr().cast(),
        Register::ResetScope => pac::PSM.wdsel().as_ptr().cast(),
        Register::ChipReset => pac::POWMAN.chip_reset().as_ptr().cast(),
        Register::TickControl => pac::TICKS.watchdog_ctrl().as_ptr().cast(),
        Register::TickCycles => pac::TICKS.watchdog_cycles().as_ptr().cast(),
        Register::WatchdogControl => pac::WATCHDOG.ctrl().as_ptr().cast(),
        Register::WatchdogLoad => pac::WATCHDOG.load().as_ptr().cast(),
        Register::WatchdogReason => pac::WATCHDOG.reason().as_ptr().cast(),
        Register::Scratch0 => pac::WATCHDOG.scratch0().as_ptr(),
        Register::Scratch1 => pac::WATCHDOG.scratch1().as_ptr(),
        Register::FrameNumber => pac::USB.sof_rd().as_ptr().cast(),
        Register::SerialStatus => pac::USB.sie_status().as_ptr().cast(),
        Register::Abort => pac::USB.ep_abort().as_ptr().cast(),
        Register::AbortDone => pac::USB.ep_abort_done().as_ptr().cast(),
        Register::TransmitErrors => pac::USB.ep_tx_error().as_ptr().cast(),
        Register::LineStateTuning => pac::USB.linestate_tuning().as_ptr().cast(),
        Register::StateWatchdog => pac::USB.dev_sm_watchdog().as_ptr().cast(),
        Register::MainControl => pac::USB.main_ctrl().as_ptr().cast(),
        Register::SerialControl => pac::USB.sie_ctrl().as_ptr().cast(),
        Register::Muxing => pac::USB.usb_muxing().as_ptr().cast(),
        Register::PhyOverride => pac::USB.usbphy_direct_override().as_ptr().cast(),
        Register::KeyboardBuffer => pac::USB_DPRAM.ep_in_buffer_control(1).as_ptr().cast(),
    }
}
