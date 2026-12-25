//! The way from the registers of the USB controller to the pull-up on `D+`.
//! Where the manual leaves something open, the worse of the two is taken, but for
//! writes that follow each other closely: they get to the latches in their order.

use std::cell::{Cell, RefCell};

use injector_chip::Register::{
    self, MainControl, Muxing, PhyOverride, Reset, ResetDone, SerialControl, UsbClock,
    UsbClockDivider,
};

use super::Chip;

/// USBCTRL in RESET and RESET_DONE (section 7.5.3).
const CONTROLLER: u32 = 1 << 28;
/// PADS_QSPI there. A program that runs from the flash needs it, so it is never in
/// its reset.
const FLASH: u32 = 1 << 10;

/// CLK_USB_CTRL (section 8.1.7).
const RUNS: u32 = 1 << 28;
const ENABLE: u32 = 1 << 11;
/// Its source: the ring oscillator. The others stand for the PLL.
const RING: u32 = 2;

/// The processor and each source in kHz. The ring oscillator is at 2.3 MHz at
/// least: half of the 4.6 MHz of section 8.3.1, since the library doubles its
/// divider.
const PROCESSOR: u32 = 150_000;
const SLOWEST_RING: u32 = 2_300;
const PLL: u32 = 48_000;

/// The cycles of the clock in which it starts or stops (section 8.1.6.1), and in
/// which a register gets to the latches (section 12.7.3.9).
const TO_START: u32 = 3;
const TO_CARRY: u32 = 2;

/// The cycles of the processor until the controller left its reset.
const RELEASED: u32 = 3000;

#[derive(Default)]
pub struct Phy {
    /// USBPHY_DIRECT, which the package leaves alone.
    pub direct: Cell<u32>,
    /// Whether the latches too move only with the clock.
    pub slow_latches: Cell<bool>,
    /// The source in CLK_USB_CTRL that was stopped.
    pub stopped: Cell<Option<u32>>,
    /// How much longer than `RELEASED` the controller stays in its reset.
    pub lingers: Cell<u32>,
    started: Cell<u32>,
    released: Cell<u32>,
    coming: RefCell<Vec<Step>>,
    asked: Cell<bool>,
    closed: Cell<bool>,
    on: Cell<bool>,
    rises: Cell<u32>,
}

/// What gets from the registers to the latches.
#[derive(Clone, Copy)]
enum Step {
    Asked(bool),
    Closed(bool),
}

/// AUXSRC in CLK_USB_CTRL.
fn source(clock: u32) -> u32 {
    clock >> 5 & 0b111
}

/// Spends what is `left` on something that takes `needed` cycles, and says
/// whether it is `done`.
fn is_done(done: &Cell<u32>, needed: u32, left: &mut u32) -> bool {
    let spent = needed.saturating_sub(done.get()).min(*left);
    done.set(done.get() + spent);
    *left -= spent;
    done.get() >= needed
}

#[allow(dead_code, reason = "each test file uses a part")]
impl Chip {
    /// Whether `D+` is pulled up, or something else can hold it high.
    pub fn is_pulled_up(&self) -> bool {
        self.phy.on.get()
    }

    /// How often that began since the last call.
    pub fn rises(&self) -> u32 {
        self.phy.rises.take()
    }

    /// A reset of all but the latches, as by the watchdog (section 9.7).
    pub fn reset(&self) {
        self.set(Reset, 0x1fff_ffff & !FLASH);
        self.set(UsbClock, 0);
        self.set(UsbClockDivider, 1 << 16);
        self.phy.started.set(0);
        self.reset_controller();
    }

    /// A reset that clears the latches as well.
    pub fn lose_power(&self) {
        self.phy.on.set(false);
        self.phy.asked.set(false);
        self.reset();
    }
}

impl Chip {
    /// The latches close before the registers get their reset values (section
    /// 12.7.5), so they keep the pull-up. Those values too need the clock to get to
    /// the latches.
    pub(super) fn reset_controller(&self) {
        self.phy.closed.set(true);
        self.phy.released.set(0);
        self.phy.coming.replace(vec![Step::Asked(false)]);
        self.phy.direct.set(0);
        self.set(ResetDone, FLASH);
        self.set(MainControl, 1 << 2);
        self.set(SerialControl, 1 << 15);
        self.set(Muxing, 1);
        self.set(PhyOverride, 0);
    }

    /// Whether a read or a write gets to the register. The manual does not say
    /// what either does in a controller that is in its reset: here a write is
    /// lost, and a read fails the test.
    pub(super) fn arrives(&self, register: Register) -> bool {
        !matches!(register, MainControl | SerialControl | Muxing | PhyOverride)
            || self.get(ResetDone) & CONTROLLER != 0
    }

    /// What CLK_USB_CTRL holds after a write. The source must not change while
    /// the clock runs or is enabled (section 8.1.3.2). The ring oscillator is at
    /// up to 96 MHz, and the controller must get less than 48 MHz from it.
    pub(super) fn clock(&self, value: u32) -> u32 {
        let old = self.get(UsbClock);
        let value = value & !RUNS;
        let stands_still = old & (RUNS | ENABLE) == 0;
        assert!(stands_still || source(old) == source(value), "a glitch");
        if value & ENABLE == 0 {
            self.phy.started.set(0);
        } else {
            let ring = source(value) == RING;
            assert!(!ring || self.divider() > 2, "too fast");
        }
        value | old & RUNS
    }

    /// To be called when one of the registers was written.
    pub(super) fn ask(&self) {
        let phy = &self.phy;
        let closed = self.get(MainControl) & 1 << 2 != 0;
        if self.get(UsbClock) & RUNS == 0 {
            // Only the last value is there when the clock starts.
            phy.coming.take();
        }
        phy.coming.borrow_mut().push(Step::Asked(self.asks()));
        if phy.slow_latches.get() {
            phy.coming.borrow_mut().push(Step::Closed(closed));
        } else {
            self.step(Step::Closed(closed));
        }
    }

    /// Whether the registers ask for the pull-up, or let something else than
    /// the controller drive the pin (section 12.7.5).
    fn asks(&self) -> bool {
        let control = self.get(SerialControl);
        let muxing = self.get(Muxing);
        let overrides = self.get(PhyOverride);
        let direct = self.phy.direct.get();
        let plus = if overrides & 1 << 2 != 0 {
            direct & 1 << 1
        } else {
            control & 1 << 16
        };
        let minus = if overrides & 1 << 12 != 0 {
            direct & 1 << 5
        } else {
            0
        };
        // TX_DP and TX_DP_OE, each with its override.
        let driven = u32::from(direct & 0x500 == 0x500 && overrides & 0xa0 == 0xa0);
        let swapped = muxing & 1 << 31 != 0;
        let pull_up = if swapped { minus } else { plus | driven };
        pull_up != 0 || control & 1 << 26 != 0 || muxing & 1 << 4 != 0
    }

    fn step(&self, step: Step) {
        let phy = &self.phy;
        match step {
            Step::Asked(asked) => phy.asked.set(asked),
            Step::Closed(closed) => phy.closed.set(closed),
        }
        if !phy.closed.get() {
            if phy.asked.get() && !phy.on.get() {
                phy.rises.set(phy.rises.get() + 1);
            }
            phy.on.set(phy.asked.get());
        }
    }

    /// INT in CLK_USB_DIV: 0 divides by one more than its maximum (section 8.1.7).
    fn divider(&self) -> u32 {
        match self.get(UsbClockDivider) >> 16 & 0xf {
            0 => 16,
            divider => divider,
        }
    }

    /// The cycles of the processor in so many of the clock, behind its divider.
    fn late(&self, cycles: u32) -> u32 {
        let ring = source(self.get(UsbClock)) == RING;
        let khz = if ring { SLOWEST_RING } else { PLL };
        (PROCESSOR * cycles * self.divider()).div_ceil(khz)
    }

    /// To be called when this many cycles of the processor went by. One thing
    /// waits for the other: the clock starts, the controller leaves its reset,
    /// and only what is left then carries the registers.
    pub(super) fn clock_goes_on(&self, cycles: u32) {
        let phy = &self.phy;
        let clock = self.get(UsbClock);
        if phy.stopped.get() == Some(source(clock)) {
            return;
        }
        if clock & ENABLE == 0 {
            if cycles >= self.late(TO_START) {
                self.set(UsbClock, clock & !RUNS);
            }
            return;
        }
        let mut left = cycles;
        if clock & RUNS == 0 {
            if !is_done(&phy.started, self.late(TO_START), &mut left) {
                return;
            }
            self.set(UsbClock, clock | RUNS);
        }
        let released = RELEASED.saturating_add(phy.lingers.get());
        if self.get(Reset) & CONTROLLER != 0 || !is_done(&phy.released, released, &mut left) {
            return;
        }
        self.set(ResetDone, FLASH | CONTROLLER);
        if left >= self.late(TO_CARRY) {
            for step in phy.coming.take() {
                self.step(step);
            }
        }
    }
}
