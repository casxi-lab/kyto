//! What the library's USB driver leaves out: the tuning of the controller that
//! it clears, a halt of the endpoint as USB defines it, a suspended bus that it
//! would wait on, and what became of the one report that waits.
//!
//! Nothing here turns the pull-up on or off: [`crate::pullup`] does.

use core::cell::Cell;
use core::future::poll_fn;
use core::task::Poll;

use embassy_usb_driver::{self as driver, EndpointAddress, Event, Unsupported};
use kyto_link::{Faults, Frames};

use crate::{Register, Registers};

/// The endpoint of the keyboard: 1 IN.
pub const KEYBOARD: u8 = 0x81;

/// The reset value of LINESTATE_TUNING (section 12.7.5): five corrections of
/// the controller are on. Software should not clear it (section 12.7.2), but
/// the library's `Driver::new` does (`src/usb.rs`, lines 115 to 121).
const LINE_STATE_TUNING: u32 = 0xf8;

/// The reset value of USBPHY_TRIM (section 12.7.5), which `Driver::new` clears
/// as well: the trim of the pull-downs of D- and D+, which hold the lines while
/// the pull-up is off.
const PULL_DOWN_TRIM: u32 = 0x1f1f;

/// Section 12.7.5, DEV_SM_WATCHDOG: it fires when the state machine of the
/// controller stays in one state for longer than the limit. The limit is the
/// largest one; at the 48 MHz of the controller it is 5 ms, and the longest
/// packet takes less than 0.1 ms.
const STATE_LIMIT: u32 = 0x3_ffff;
const STATE_ENABLE: u32 = 1 << 18;
const STATE_FIRED: u32 = 1 << 20;

/// Section 12.7.5, SIE_STATUS.
const SUSPENDED: u32 = 1 << 4;
pub(crate) const SETUP_RECEIVED: u32 = 1 << 17;
pub(crate) const BUS_RESET: u32 = 1 << 19;

/// Section 12.7.5, SIE_STATUS, bits 23 to 27: no acknowledgment came in time,
/// what came was damaged, or an endpoint counted an error. The manual does not
/// say which of them an acknowledgment with an error sets, so each counts.
const LINE_ERRORS: u32 = 0x1f << 23;

/// Section 12.7.5, EP_TX_ERROR: the count of the endpoint 1.
const KEYBOARD_ERRORS: u32 = 0b11 << 2;
/// The counts of all endpoints in EP_TX_ERROR and in EP_RX_ERROR.
const ALL_ERRORS: u32 = !0;

/// The endpoint 1 IN in EP_ABORT and EP_ABORT_DONE (section 12.7.5).
const KEYBOARD_ABORT: u32 = 1 << 2;

/// Section 12.7.3.7.4, for the first of the two buffers.
pub(crate) const AVAILABLE: u32 = 1 << 10;
const STALL: u32 = 1 << 11;
const DATA1: u32 = 1 << 13;

/// How often to look whether the controller left an endpoint alone, and the
/// cycles of the processor between two looks. All of them are at least 0.13 ms
/// at 150 MHz, and the longest exchange with an endpoint takes less than 0.1 ms.
/// On the chip they are 0.4 ms, since a turn of the loop that waits takes three
/// cycles and not one (section 3.7.4.9.7).
const LOOKS: u32 = 200;
const BETWEEN_LOOKS: u32 = 100;

/// How long D+ needs to rise once the pull-up is on, in cycles of the processor:
/// at least 6 us at 150 MHz.
const RISES: u32 = 1000;

/// Puts back what the library's `Driver::new` clears, and starts the watchdog
/// on the state machine of the controller. To be called after each
/// `Driver::new` and before the pull-up goes on.
pub fn tune(registers: &impl Registers) {
    registers.write(Register::PullDownTrim, PULL_DOWN_TRIM);
    registers.write(Register::LineStateTuning, LINE_STATE_TUNING);
    // The limit is set while the watchdog is off.
    registers.write(Register::StateWatchdog, STATE_FIRED | STATE_LIMIT);
    registers.write(Register::StateWatchdog, STATE_LIMIT | STATE_ENABLE);
}

/// What the registers of the controller say that is not as [`tune`] left it.
pub fn controller_faults(registers: &impl Registers) -> Faults {
    let mut faults = Faults::NONE;
    if registers.read(Register::LineStateTuning) != LINE_STATE_TUNING
        || registers.read(Register::PullDownTrim) != PULL_DOWN_TRIM
    {
        faults = faults.with(Faults::LINE_STATE);
    }
    let watchdog = registers.read(Register::StateWatchdog);
    if watchdog & (STATE_FIRED | STATE_ENABLE | STATE_LIMIT) != STATE_ENABLE | STATE_LIMIT {
        faults = faults.with(Faults::CONTROLLER);
    }
    faults
}

/// What the board did on the bus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Heard {
    Reset,
    /// It configured the keyboard, for the first time or again, or ended a halt
    /// of its endpoint.
    Configured,
    /// It took the configuration away, or halted the endpoint of the keyboard.
    Deconfigured,
}

/// What the image has not yet asked for. After a bus reset, what came before
/// it does not count any more.
#[derive(Debug, Clone, Copy, Default)]
struct Pending {
    reset: bool,
    configured: Option<bool>,
}

/// What became of a report that was taken back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Back {
    /// The board had taken it.
    Taken,
    /// It still waited, and every packet that went out was acknowledged or
    /// asked for by nobody.
    Returned,
    /// It still waited, and an acknowledgment of a packet did not arrive.
    Unacknowledged,
    /// The board did something in between that [`Keyboard::heard`] gives, so that
    /// nothing can be told.
    Disturbed,
    /// The controller did not leave the endpoint alone in time.
    Stuck,
}

/// The endpoint of the keyboard, with the one report that waits in it.
pub struct Keyboard<'r, R> {
    registers: &'r R,
    /// Whether the board gave the keyboard a configuration, also during a halt.
    has_configuration: Cell<bool>,
    pending: Cell<Pending>,
    /// Whether the controller once did not leave the endpoint alone when the
    /// board configured or halted it.
    is_stuck: Cell<bool>,
}

impl<'r, R: Registers> Keyboard<'r, R> {
    pub const fn new(registers: &'r R) -> Self {
        Keyboard {
            registers,
            has_configuration: Cell::new(false),
            pending: Cell::new(Pending {
                reset: false,
                configured: None,
            }),
            is_stuck: Cell::new(false),
        }
    }

    /// Clears what the controller took for a bus reset before the pull-up was
    /// on: both lines are low then for longer than the 2.5 us of a reset, and the
    /// library's `Driver::new` does not clear it, since only a one does. To be
    /// called just after the pull-up went on. The board resets the bus 100 ms
    /// after it saw the keyboard at the earliest (USB 2.0, section 7.1.7.3), so
    /// nothing that it did is lost.
    pub fn begin(&self) {
        self.registers.wait(RISES);
        self.registers
            .write(Register::SerialStatus, BUS_RESET | SETUP_RECEIVED);
    }

    /// What the controller did wrong; see also [`controller_faults`].
    pub fn faults(&self) -> Faults {
        if self.is_stuck.get() {
            Faults::CONTROLLER
        } else {
            Faults::NONE
        }
    }

    /// The next thing that the board did, in an order that leaves the last
    /// state at the end.
    pub fn heard(&self) -> Option<Heard> {
        let mut pending = self.pending.get();
        let heard = if core::mem::take(&mut pending.reset) {
            Heard::Reset
        } else if pending.configured.take()? {
            Heard::Configured
        } else {
            Heard::Deconfigured
        };
        self.pending.set(pending);
        Some(heard)
    }

    fn hear(&self, heard: Heard) {
        let before = self.pending.get();
        self.pending.set(match heard {
            Heard::Reset => Pending {
                reset: true,
                configured: None,
            },
            Heard::Configured => Pending {
                configured: Some(true),
                ..before
            },
            Heard::Deconfigured => Pending {
                configured: Some(false),
                ..before
            },
        });
    }

    /// Whether something that is not the board taking the report may have
    /// emptied the buffer. The library notices a bus reset only later.
    fn is_disturbed(&self) -> bool {
        let Pending { reset, configured } = self.pending.get();
        reset
            || configured.is_some()
            || self.registers.read(Register::SerialStatus) & BUS_RESET != 0
    }

    /// To be called just before a report is written: from now on a missing
    /// acknowledgment counts. `false` when the board did something that
    /// [`Keyboard::heard`] has not given yet. The report must not be written then:
    /// it would wait on after what is the word on it, and the library would end a
    /// halt with it (`src/usb.rs`, lines 635 to 646).
    #[must_use]
    pub fn will_write(&self) -> bool {
        if self.is_disturbed() {
            return false;
        }
        // Writing ones clears these bits, and nothing else. The counts go first,
        // those of the endpoint 0 as well: the manual does not say whether the
        // bit for all of them (23) can be cleared while one is not zero.
        self.registers.write(Register::TransmitErrors, ALL_ERRORS);
        self.registers.write(Register::ReceiveErrors, ALL_ERRORS);
        self.registers.write(Register::SerialStatus, LINE_ERRORS);
        true
    }

    /// Whether no packet since [`Keyboard::will_write`] went without its
    /// acknowledgment. Errors of other endpoints count too.
    fn is_acknowledged(&self) -> bool {
        self.registers.read(Register::SerialStatus) & LINE_ERRORS == 0
            && self.registers.read(Register::TransmitErrors) & KEYBOARD_ERRORS == 0
    }

    /// Whether the board took the report that was written last. The buffer is
    /// read before the status, so that a bus reset that emptied it is seen.
    pub fn is_taken(&self) -> bool {
        self.registers.read(Register::KeyboardBuffer) & AVAILABLE == 0 && !self.is_disturbed()
    }

    /// Looks once more whether the board took the report, and takes it back if
    /// not.
    pub fn take_back(&self) -> Back {
        // The endpoint may be off by now: see `change`.
        if self.is_disturbed() {
            return Back::Disturbed;
        }
        let back = alone(self.registers, KEYBOARD_ABORT, |registers| {
            let buffer = registers.read(Register::KeyboardBuffer);
            if self.is_disturbed() {
                return Back::Disturbed;
            }
            if buffer & AVAILABLE == 0 {
                return Back::Taken;
            }
            // The library gives the next report the other data packet of the one
            // that it finds here (`src/usb.rs`, line 634). The board still
            // expects this one.
            registers.write(Register::KeyboardBuffer, !buffer & DATA1);
            if self.is_acknowledged() {
                Back::Returned
            } else {
                Back::Unacknowledged
            }
        });
        back.unwrap_or(Back::Stuck)
    }

    /// Halts the endpoint or ends a halt. The library only sets or clears one
    /// bit (`src/usb.rs`, line 450): a report would still go out during a halt,
    /// and after it the board, which begins again with DATA0, would drop the
    /// next one as a repetition.
    fn halt(&self, halted: bool) {
        // The library flips the data packet before it writes a report.
        let buffer = if halted { STALL } else { DATA1 };
        self.change(|| self.registers.write(Register::KeyboardBuffer, buffer));
        // Without a configuration no report goes out, halted or not.
        if self.has_configuration.get() {
            self.hear(if halted {
                Heard::Deconfigured
            } else {
                Heard::Configured
            });
        }
    }

    /// Carries out what the board asked for at the endpoint. When the controller
    /// does not leave it alone that is a fault, and better at once than not at
    /// all.
    fn change(&self, mut change: impl FnMut()) {
        // Without a configuration the endpoint is off, so that nothing is on its
        // way, and the manual does not say whether the controller ever calls such
        // an endpoint left alone.
        if !self.has_configuration.get() {
            change();
            return;
        }
        if alone(self.registers, KEYBOARD_ABORT, |_| change()).is_none() {
            change();
            self.is_stuck.set(true);
        }
    }
}

/// Carries out `change` while the controller leaves these endpoints alone and
/// answers the board that they have nothing (section 12.7.5, EP_ABORT and
/// EP_ABORT_DONE). `None` if the controller does not leave them. An interrupt
/// may do the same in between, and puts EP_ABORT back. With the same endpoints it
/// makes the same change, and this one may then wait in vain for their bits.
pub(crate) fn alone<R: Registers, T>(
    registers: &R,
    endpoints: u32,
    change: impl FnOnce(&R) -> T,
) -> Option<T> {
    // Writing ones clears what is left from the time before.
    registers.write(Register::AbortDone, endpoints);
    let others = registers.read(Register::Abort);
    registers.write(Register::Abort, others | endpoints);
    let mut looks = 0..LOOKS;
    let left = looks.any(|_| {
        registers.wait(BETWEEN_LOOKS);
        registers.read(Register::AbortDone) & endpoints == endpoints
    });
    let changed = left.then(|| change(registers));
    registers.write(Register::Abort, others);
    changed
}

/// The library's bus, with what it leaves out for the endpoint of the
/// keyboard. Everything else goes to the library as it is.
pub struct Bus<'k, 'r, B, R> {
    library: B,
    keyboard: &'k Keyboard<'r, R>,
}

impl<'k, 'r, B, R> Bus<'k, 'r, B, R> {
    pub const fn new(library: B, keyboard: &'k Keyboard<'r, R>) -> Self {
        Bus { library, keyboard }
    }
}

impl<B: driver::Bus, R: Registers> driver::Bus for Bus<'_, '_, B, R> {
    async fn enable(&mut self) {
        self.library.enable().await;
    }

    async fn disable(&mut self) {
        self.library.disable().await;
    }

    /// Keeps a suspended bus to itself. The USB stack answers no request while
    /// it takes the bus for suspended, and the library's driver can report a
    /// suspension from before a bus reset after it, with nothing to end it
    /// (`src/usb.rs`, lines 374 to 418). [`FrameWatch`] says whether the bus
    /// runs.
    async fn poll(&mut self) -> Event {
        loop {
            match self.library.poll().await {
                Event::Suspend | Event::Resume => give_way().await,
                Event::Reset => {
                    self.keyboard.has_configuration.set(false);
                    self.keyboard.hear(Heard::Reset);
                    return Event::Reset;
                }
                event => return event,
            }
        }
    }

    /// The library writes the buffer, also while the controller sends it. What the
    /// controller writes there afterwards would undo that the next report goes out
    /// with DATA0.
    fn endpoint_set_enabled(&mut self, endpoint: EndpointAddress, enabled: bool) {
        let library = &mut self.library;
        if u8::from(endpoint) != KEYBOARD {
            library.endpoint_set_enabled(endpoint, enabled);
            return;
        }
        self.keyboard
            .change(|| library.endpoint_set_enabled(endpoint, enabled));
        self.keyboard.has_configuration.set(enabled);
        self.keyboard.hear(if enabled {
            Heard::Configured
        } else {
            Heard::Deconfigured
        });
    }

    fn endpoint_set_stalled(&mut self, endpoint: EndpointAddress, stalled: bool) {
        if u8::from(endpoint) == KEYBOARD {
            self.keyboard.halt(stalled);
        }
        // For the keyboard this writes the same bit again, and wakes the
        // library's waiting tasks.
        self.library.endpoint_set_stalled(endpoint, stalled);
    }

    fn endpoint_is_stalled(&mut self, endpoint: EndpointAddress) -> bool {
        self.library.endpoint_is_stalled(endpoint)
    }

    fn force_reset(&mut self) -> Result<(), Unsupported> {
        self.library.force_reset()
    }

    async fn remote_wakeup(&mut self) -> Result<(), Unsupported> {
        self.library.remote_wakeup().await
    }
}

/// Lets the other tasks run once.
async fn give_way() {
    let mut gave_way = false;
    poll_fn(|context| {
        if gave_way {
            return Poll::Ready(());
        }
        gave_way = true;
        context.waker().wake_by_ref();
        Poll::Pending
    })
    .await;
}

/// How long the bus may be without a frame, in microseconds, before it counts
/// as stopped. A board that runs it sends one every millisecond.
const FRAMES_US: u64 = 5_000;

/// Whether the board runs the bus, by the numbers of its frames.
#[derive(Debug, Clone, Copy)]
pub struct FrameWatch {
    number: u32,
    /// When the number changed last.
    changed: Option<u64>,
}

impl FrameWatch {
    /// The controller keeps the number of the last frame, also from the time
    /// before the keyboard was connected.
    pub fn new(registers: &impl Registers) -> FrameWatch {
        FrameWatch {
            number: registers.read(Register::FrameNumber),
            changed: None,
        }
    }

    /// To be called at least every millisecond, from the time that the pull-up
    /// went on.
    pub fn look(&mut self, registers: &impl Registers, now: u64) -> Frames {
        let number = registers.read(Register::FrameNumber);
        if number != self.number {
            self.number = number;
            self.changed = Some(now);
        }
        if registers.read(Register::SerialStatus) & SUSPENDED != 0 {
            Frames::Suspended
        } else if self.changed.is_some_and(|at| now < at + FRAMES_US) {
            Frames::Running
        } else {
            Frames::Stopped
        }
    }
}
