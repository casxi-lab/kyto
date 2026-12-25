//! The pull-up on `D+`: [`off`] turns it off, [`Driver`] turns it on when it
//! starts, and nothing else in the image touches it.
//!
//! Between the registers of the USB controller and the resistor are latches
//! (sections 9.7 and 12.7.2.2.1). While they are closed, the resistor stays as
//! it was, whatever the registers say. The bit that closes them is set at its
//! reset (section 12.7.5), and only a loss of power, the RUN pin and a debugger
//! that resets the whole chip clear the latches themselves (section 9.7). The
//! manual does not say whether a reset by the watchdog closes them on a pull-up
//! that is still on or already off. This takes the worse of the two: the
//! registers say that it is off, and it is still on.

use embassy_usb_driver::{self as driver, EndpointAddress, EndpointAllocError, EndpointType};

use crate::{Bus, Control, Keyboard, Register, Registers};

/// USBCTRL in RESET and RESET_DONE (section 7.5.3, bit 28).
const CONTROLLER: u32 = 1 << 28;

/// Section 12.7.5, MAIN_CTRL, PHY_ISO: the latches are closed.
const CLOSED: u32 = 1 << 2;

/// Section 12.7.5, SIE_CTRL: software drives the pins, the pull-up, and the
/// pull-downs.
const DIRECT: u32 = 1 << 26;
const PULL_UP: u32 = 1 << 16;
const PULL_DOWNS: u32 = 1 << 15;

/// Section 12.7.5, USBPHY_DIRECT_OVERRIDE: every override that it has.
const OVERRIDES: u32 = 0x0007_9fff;

/// Section 12.7.5, USB_MUXING.
const AS_GPIO: u32 = 1 << 4;
const SOFTCON: u32 = 1 << 3;
const TO_PHY: u32 = 1;

/// Section 8.1.7, CLK_USB_CTRL: the clock runs, it is asked to run, both, and
/// its source is the ring oscillator.
const RUNS: u32 = 1 << 28;
const ENABLE: u32 = 1 << 11;
const GOES_ON: u32 = RUNS | ENABLE;
const RING: u32 = 2 << 5;

/// Section 8.1.7, CLK_USB_DIV: a quarter of the ring oscillator, which the boot
/// ROM leaves at up to 96 MHz (section 8.3.1). A half could be all of the 48 MHz
/// that the controller is made for.
const QUARTER: u32 = 4 << 16;

/// What [`off`] leaves in CLK_USB_DIV when the clock that it started carried the
/// registers to the latches, before it stopped it again. Nothing else leaves
/// this: a reset sets 1, and the library sets 4 at most, before it starts the
/// clock (`src/clocks.rs`, lines 1226 and 1242).
const CARRIED: u32 = 5 << 16;

/// How often to look again whether the controller left its reset, and the cycles
/// of the processor between two looks.
const LOOKS: u32 = 100;
const BETWEEN_LOOKS: u32 = 100;

/// How long to wait, in cycles of the processor, until the clock of the
/// controller started, until it stopped, or until it carried a register to the
/// latches. Each takes up to three cycles of that clock (sections 8.1.3.2,
/// 8.1.6.1, and 12.7.3.9), so each gets a wait of its own. At 150 MHz this is
/// more than three cycles of the slowest clock that is started here, a quarter
/// of 2.3 MHz: the ring oscillator gives at least 4.6 MHz with the divider of
/// its reset, 8 (sections 8.3.1 and 8.3.7), and the library's `init` sets 16
/// (`src/clocks.rs`, line 353).
pub const SETTLE: u32 = 1000;

/// Turns the pull-up off, whatever ran before and however it ended. It can be
/// called at any time and any number of times: before the library sets up the
/// clocks, while the USB device runs, and in an exception. The device does not
/// work afterwards, but the library may go on with it.
///
/// It asks [`Registers::wait`] for 15,000 cycles of the processor at most. On the
/// chip they are three times as many, 0.3 ms at 150 MHz, since a turn of the loop
/// that waits takes three cycles and not one (section 3.7.4.9.7). [`is_on`] says
/// whether it worked.
pub fn off(registers: &impl Registers) {
    let resets = registers.read(Register::Reset);
    if resets & CONTROLLER != 0 {
        // Section 7.5.3, RESET: only out of its reset can the controller open
        // the latches. The reset left registers that ask for no pull-up
        // (section 12.7.5). The bit is set only until the library's `init`, so
        // nobody else changes the register in between.
        registers.write(Register::Reset, resets & !CONTROLLER);
    } else if registers.read(Register::ResetDone) & CONTROLLER != 0 {
        // Before the clock may start below: it would carry on what was asked
        // for while it stood still. A controller that has not left its reset
        // yet asks for nothing.
        ask_for_none(registers);
    }
    let clock = registers.read(Register::UsbClock);
    if clock & GOES_ON == GOES_ON {
        open_latches(registers);
        return;
    }
    // It may be about to start or to stop, and its source must not change before
    // it stands still (section 8.1.3.2). A clock whose source is gone never does.
    registers.write(Register::UsbClock, clock & !ENABLE);
    registers.wait(SETTLE);
    if registers.read(Register::UsbClock) & RUNS != 0 {
        return;
    }
    // The controller requires its clock (section 12.7.3.1), perhaps also to
    // leave its reset. The ring oscillator runs from the reset on (section
    // 8.3.1).
    registers.write(Register::UsbClockDivider, QUARTER);
    registers.write(Register::UsbClock, RING | ENABLE);
    registers.wait(SETTLE);
    let carried = open_latches(registers);
    // Back to what was there, but for the divider, which the library sets first.
    // It sets the source and starts the clock with one write (`src/clocks.rs`,
    // lines 1226 to 1231), which is safe only when the clock stands still
    // (section 8.1.3.2).
    registers.write(Register::UsbClock, RING);
    registers.wait(SETTLE);
    if carried {
        registers.write(Register::UsbClockDivider, CARRIED);
    }
    registers.write(Register::UsbClock, clock);
}

/// Takes back all that can turn the pull-up on (section 12.7.5), in an order
/// that does not turn it on in between, if the writes get to the pins in it. The
/// manual does not say that they do: it only asks for two cycles of the clock
/// between two writes to SIE_CTRL (section 12.7.3.9). The order matters only after
/// another program, which set an override or moved the pins, when nothing but the
/// processor was reset since. This image does neither.
fn ask_for_none(registers: &impl Registers) {
    // SIE_CTRL comes first: an override may hold back the pull-up that it asks
    // for. This also ends a drive of the pins by software or as a host. The
    // pull-downs are on as after a reset, so that the pins do not float
    // (section 12.7.2.2.1).
    registers.write(Register::SerialControl, PULL_DOWNS);
    // USBPHY_DIRECT has pull-ups for both pins. It does nothing without
    // USBPHY_DIRECT_OVERRIDE.
    registers.write(Register::PhyOverride, 0);
    // USB_MUXING comes last: it can swap the pins, with a pull-up on the other
    // one, or give them to the GPIO functions. This is the value of the
    // library's `Driver::new` (`src/usb.rs`, lines 130 to 133) and of the
    // example in section 12.7.4.2.1.
    registers.write(Register::Muxing, TO_PHY | SOFTCON);
}

/// Lets the registers through to the resistor, and says whether they got there:
/// not from a controller that stays in its reset, and not without its clock.
fn open_latches(registers: &impl Registers) -> bool {
    let mut looks = 0;
    while registers.read(Register::ResetDone) & CONTROLLER == 0 {
        if looks == LOOKS {
            // The manual does not say what a read or a write does in the reset.
            return false;
        }
        looks += 1;
        registers.wait(BETWEEN_LOOKS);
    }
    // The latches must not open on what the registers said before.
    registers.wait(SETTLE);
    let carried = registers.read(Register::UsbClock) & RUNS != 0;
    if carried {
        // Section 12.7.5, MAIN_CTRL, PHY_ISO. A controller that runs goes on, as
        // when somebody pulls the cable: stopped amid a packet, it could look as
        // if it hung.
        let control = registers.read(Register::MainControl);
        registers.write(Register::MainControl, control & !CLOSED);
    }
    registers.wait(SETTLE);
    carried
}

/// Whether the pull-up is on, or could be: `false` only when the registers of
/// the controller reach the resistor and none of them asks for it.
///
/// It does not notice that they do not reach it when
///
/// - the clock says that it runs while its source has stopped. After a reset of
///   the processor alone, the library's `init` stops the source for a moment
///   (`src/clocks.rs`, lines 1003 to 1008), but the pull-up is off by then, and
///   [`begin`](crate::begin) looks only after `init`;
/// - WAKE_EN1 keeps the clock from the controller (section 8.1.3.5). Neither the
///   library nor this package writes that register;
/// - the clock stands still with the divider that [`off`] leaves, but the
///   registers were changed since. Here only `off` stops the clock, and before
///   anything writes the registers, the library's `init` sets another divider and
///   starts the clock.
pub fn is_on(registers: &impl Registers) -> bool {
    let has = |register, bits| registers.read(register) & bits != 0;
    // A clock that stands still or stops carries nothing, but may have done so in
    // `off`.
    let carried = registers.read(Register::UsbClock) & GOES_ON == GOES_ON
        || registers.read(Register::UsbClockDivider) == CARRIED;
    // RESET_DONE comes before the registers of the controller: the manual does
    // not say what a read of them does in the reset, and a fault here would
    // restart the chip at every start.
    !carried
        || !has(Register::ResetDone, CONTROLLER)
        || has(Register::MainControl, CLOSED)
        || has(Register::SerialControl, PULL_UP | DIRECT)
        || has(Register::PhyOverride, OVERRIDES)
        || has(Register::Muxing, AS_GPIO)
        || !has(Register::Muxing, TO_PHY)
}

/// The library's driver, with the [`Bus`] and the [`Control`] of this package.
/// Its `start` is the only thing in the image that turns the pull-up on. The
/// USB stack calls it when the device is built (`embassy-usb` 0.6.0,
/// `src/lib.rs`, line 228).
pub struct Driver<'k, 'r, D, R> {
    library: D,
    keyboard: &'k Keyboard<'r, R>,
    registers: &'r R,
}

impl<'k, 'r, D, R> Driver<'k, 'r, D, R> {
    pub const fn new(library: D, keyboard: &'k Keyboard<'r, R>, registers: &'r R) -> Self {
        Driver {
            library,
            keyboard,
            registers,
        }
    }
}

impl<'d, 'k: 'd, 'r: 'd, D, R> driver::Driver<'d> for Driver<'k, 'r, D, R>
where
    D: driver::Driver<'d>,
    R: Registers,
{
    type EndpointOut = D::EndpointOut;
    type EndpointIn = D::EndpointIn;
    type ControlPipe = Control<'r, D::ControlPipe, R>;
    type Bus = Bus<'k, 'r, D::Bus, R>;

    fn alloc_endpoint_out(
        &mut self,
        kind: EndpointType,
        address: Option<EndpointAddress>,
        max_packet_size: u16,
        interval_ms: u8,
    ) -> Result<Self::EndpointOut, EndpointAllocError> {
        self.library
            .alloc_endpoint_out(kind, address, max_packet_size, interval_ms)
    }

    fn alloc_endpoint_in(
        &mut self,
        kind: EndpointType,
        address: Option<EndpointAddress>,
        max_packet_size: u16,
        interval_ms: u8,
    ) -> Result<Self::EndpointIn, EndpointAllocError> {
        self.library
            .alloc_endpoint_in(kind, address, max_packet_size, interval_ms)
    }

    fn start(self, control_max_packet_size: u16) -> (Self::Bus, Self::ControlPipe) {
        // The last register that the library writes here is SIE_CTRL, with the
        // pull-up (`src/usb.rs`, lines 345 to 348). Its `Driver::new` left the
        // latches open and the pins on the controller (lines 115 to 140).
        let (bus, control) = self.library.start(control_max_packet_size);
        (
            Bus::new(bus, self.keyboard),
            Control::new(control, self.registers),
        )
    }
}
