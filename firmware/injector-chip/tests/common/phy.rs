//! The way from the registers of the USB controller to the pull-up on `D+`.
//! Where the manual leaves something open, the worse of the two is taken.

use std::cell::{Cell, RefCell};

use injector_chip::Register::{
    self, MainControl, Muxing, PhyOverride, Reset, ResetDone, SerialControl, UsbClock,
    UsbClockDivider,
};

use super::Chip;

/// USBCTRL in RESET and RESET_DONE (section 7.5.3).
const CONTROLLER: u32 = 1 << 28;

/// CLK_USB_CTRL (section 8.1.7).
const RUNS: u32 = 1 << 28;
const ENABLE: u32 = 1 << 11;

/// The cycles of the processor until a register is at the latches, or the clock
/// stopped: three cycles of the slowest clock that the package starts.
const LATE: u32 = 400;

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
        self.set(Reset, 0x1fff_ffff);
        self.set(UsbClock, 0);
        self.set(UsbClockDivider, 1 << 16);
        self.reset_controller();
    }

    /// A reset that clears the latches as well.
    pub fn lose_power(&self) {
        self.phy.on.set(false);
        self.reset();
    }
}

impl Chip {
    /// The latches close before the registers get their reset values (section
    /// 12.7.5), so they keep the pull-up.
    pub(super) fn reset_controller(&self) {
        self.phy.closed.set(true);
        self.phy.released.set(0);
        self.phy.coming.take();
        self.phy.asked.set(false);
        self.phy.direct.set(0);
        self.set(ResetDone, 0);
        self.set(MainControl, 1 << 2);
        self.set(SerialControl, 1 << 15);
        self.set(Muxing, 1);
        self.set(PhyOverride, 0);
    }

    /// Whether a write gets to the register: none does in a controller that is
    /// in its reset.
    pub(super) fn arrives(&self, register: Register) -> bool {
        !matches!(register, MainControl | SerialControl | Muxing | PhyOverride)
            || self.get(ResetDone) & CONTROLLER != 0
    }

    /// What CLK_USB_CTRL holds after a write. The source must not change while
    /// the clock runs (section 8.1.3.2), and the ring oscillator is at 96 MHz.
    pub(super) fn clock(&self, value: u32) -> u32 {
        let source = |control: u32| control >> 5 & 0b111;
        let old = self.get(UsbClock);
        let value = value & !RUNS;
        assert!(old & RUNS == 0 || source(old) == source(value), "a glitch");
        if value & ENABLE == 0 {
            return value | old & RUNS;
        }
        let ring = source(value) == 2;
        assert!(!ring || self.get(UsbClockDivider) >> 16 != 1, "too fast");
        if self.phy.stopped.get() == Some(source(value)) {
            value
        } else {
            value | RUNS
        }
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
        let swapped = muxing & 1 << 31 != 0;
        let pull_up = if swapped { minus } else { plus };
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

    /// To be called when this many cycles of the processor went by.
    pub(super) fn clock_goes_on(&self, cycles: u32) {
        let clock = self.get(UsbClock);
        if clock & RUNS == 0 {
            return;
        }
        if clock & ENABLE == 0 {
            if cycles >= LATE {
                self.set(UsbClock, clock & !RUNS);
            }
            return;
        }
        if self.get(Reset) & CONTROLLER == 0 {
            let released = self.phy.released.get() + cycles;
            self.phy.released.set(released);
            if released >= RELEASED {
                self.set(ResetDone, CONTROLLER);
            }
        }
        if cycles >= LATE {
            for step in self.phy.coming.take() {
                self.step(step);
            }
        }
    }
}
