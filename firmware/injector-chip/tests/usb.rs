//! The USB controller: its tuning, and what became of the report that waits.

mod common;

use std::cell::RefCell;
use std::collections::VecDeque;
use std::future::Future;
use std::pin::pin;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::task::{Context, Poll, Wake, Waker};

use common::Chip;
use embassy_usb_driver::{Bus as _, EndpointAddress, Event, Unsupported};
use injector_chip::Register::{
    Abort, AbortDone, FrameNumber, KeyboardBuffer, LineStateTuning, PullDownTrim, ReceiveErrors,
    SerialStatus, StateWatchdog, TransmitErrors,
};
use injector_chip::{
    Back, Bus, FrameWatch, Heard, KEYBOARD, Keyboard, Registers, controller_faults, tune,
};
use kyto_link::{Faults, Frames};

const AVAILABLE: u32 = 1 << 10;
const STALL: u32 = 1 << 11;
const DATA1: u32 = 1 << 13;
const FULL: u32 = 1 << 15;
/// A report of eight bytes as the library writes it.
const WAITS: u32 = FULL | AVAILABLE | 8;

const SUSPENDED: u32 = 1 << 4;
const SETUP_RECEIVED: u32 = 1 << 17;
const BUS_RESET: u32 = 1 << 19;
/// SIE_STATUS, TRANS_COMPLETE.
const TRANSACTION: u32 = 1 << 18;
/// SIE_STATUS, ENDPOINT_ERROR.
const ENDPOINT_ERROR: u32 = 1 << 23;
const IN_1: u32 = 1 << 2;

// The tuning.

#[test]
fn the_tuning_that_the_library_clears_is_put_back() {
    // What `Driver::new` of the library leaves.
    let chip = Chip::new(&[(PullDownTrim, 0), (LineStateTuning, 0)]);
    assert!(controller_faults(&chip).contains(Faults::LINE_STATE));
    tune(&chip);
    assert_eq!(
        chip.writes(),
        [
            (PullDownTrim, 0x1f1f),
            (LineStateTuning, 0xf8),
            // The limit first, then the watchdog that uses it.
            (StateWatchdog, 0x13_ffff),
            (StateWatchdog, 0x07_ffff),
        ]
    );
    assert_eq!(controller_faults(&chip), Faults::NONE);
}

#[test]
fn a_controller_that_is_not_as_it_was_set_is_a_fault() {
    for (register, value, fault) in [
        (LineStateTuning, 0, Faults::LINE_STATE),
        // One of the corrections is off.
        (LineStateTuning, 0xf0, Faults::LINE_STATE),
        (PullDownTrim, 0, Faults::LINE_STATE),
        // That of one line.
        (PullDownTrim, 0x1f00, Faults::LINE_STATE),
        // The state machine hung.
        (StateWatchdog, 0x17_ffff, Faults::CONTROLLER),
        // Nobody watches it.
        (StateWatchdog, 0x03_ffff, Faults::CONTROLLER),
        (StateWatchdog, 0x04_0000, Faults::CONTROLLER),
        // Its limit is another one.
        (StateWatchdog, 0x05_ffff, Faults::CONTROLLER),
    ] {
        let chip = Chip::default();
        tune(&chip);
        chip.set(register, value);
        assert_eq!(controller_faults(&chip), fault, "{register:?}: {value:#x}");
    }
}

// The time before the keyboard was connected.

#[test]
fn what_the_controller_saw_before_the_pull_up_was_on_is_not_the_board() {
    // Both lines were low, and the library writes only zeros there.
    let before = BUS_RESET | SETUP_RECEIVED;
    let chip = Chip::new(&[(SerialStatus, before | TRANSACTION | SUSPENDED)]);
    let keyboard = Keyboard::new(&chip);
    keyboard.begin();
    // First the line had 5 us to rise, at 150 MHz: until then it is low, and the
    // controller would take that for a reset again.
    let waits = chip.waits();
    assert!(matches!(waits[..], [(None, 750..)]), "{waits:?}");
    assert_eq!(chip.get(SerialStatus), TRANSACTION | SUSPENDED);
    assert!(keyboard.will_write());
    // One that comes afterwards is the board.
    chip.set(SerialStatus, BUS_RESET);
    assert!(!keyboard.will_write());
}

// The report that waits.

#[test]
fn a_report_is_taken_when_the_controller_gives_its_buffer_back() {
    let chip = Chip::new(&[(KeyboardBuffer, WAITS)]);
    let keyboard = Keyboard::new(&chip);
    assert!(!keyboard.is_taken());
    chip.set(KeyboardBuffer, DATA1 | 8);
    assert!(keyboard.is_taken());
}

#[test]
fn a_buffer_that_something_else_emptied_is_not_a_report_that_was_taken() {
    // A bus reset that the library has not noticed yet.
    let chip = Chip::new(&[(KeyboardBuffer, 0), (SerialStatus, BUS_RESET)]);
    assert!(!Keyboard::new(&chip).is_taken());
    // One that comes between the two looks.
    let chip = Chip::new(&[(KeyboardBuffer, 0)]);
    chip.before(SerialStatus, |chip| chip.set(SerialStatus, BUS_RESET));
    assert!(!Keyboard::new(&chip).is_taken());
    // One that empties the buffer just before that is looked at.
    let reset = |chip: &Chip| {
        chip.set(SerialStatus, BUS_RESET);
        chip.set(KeyboardBuffer, 0);
    };
    let chip = Chip::new(&[(KeyboardBuffer, WAITS)]);
    chip.before(KeyboardBuffer, reset);
    assert!(!Keyboard::new(&chip).is_taken());
    let chip = Chip::new(&[(KeyboardBuffer, WAITS)]);
    chip.before(KeyboardBuffer, reset);
    assert_eq!(Keyboard::new(&chip).take_back(), Back::Disturbed);
    // What the library did, before the image asked for it.
    type Act = fn(&mut Bus<'_, '_, Library<'_>, Chip>);
    let acts: [Act; 4] = [
        |bus| bus.endpoint_set_enabled(keyboard(), true),
        |bus| bus.endpoint_set_enabled(keyboard(), false),
        |bus| bus.endpoint_set_stalled(keyboard(), true),
        |bus| bus.endpoint_set_stalled(keyboard(), false),
    ];
    for act in acts {
        let chip = Chip::default();
        let slot = Keyboard::new(&chip);
        let mut bus = configured(&chip, &slot);
        chip.set(KeyboardBuffer, WAITS);
        act(&mut bus);
        assert_eq!(chip.get(KeyboardBuffer) & AVAILABLE, 0);
        assert!(!slot.is_taken());
        assert_eq!(slot.take_back(), Back::Disturbed);
        // Nor may a report that comes now be written.
        assert!(!slot.will_write());
        assert!(slot.heard().is_some());
        assert_eq!(slot.heard(), None);
        assert!(slot.is_taken());
        assert!(slot.will_write());
    }
}

#[test]
fn a_report_is_taken_back_while_the_controller_leaves_it_alone() {
    for (data, next) in [(0, DATA1), (DATA1, 0)] {
        let chip = Chip::new(&[(KeyboardBuffer, WAITS | data)]);
        assert_eq!(Keyboard::new(&chip).take_back(), Back::Returned);
        // It looks at once: the interrupt waits like this as well, and a board
        // sends its next packet after a few microseconds.
        assert!(chip.waited() <= 200);
        assert_eq!(
            chip.writes(),
            [
                (AbortDone, IN_1),
                (Abort, IN_1),
                // The library flips the bit, so the next report goes out with
                // the data packet of this one.
                (KeyboardBuffer, next),
                (Abort, 0),
            ]
        );
    }
}

#[test]
fn what_the_controller_said_the_last_time_does_not_count() {
    let chip = Chip::new(&[(KeyboardBuffer, WAITS)]);
    let keyboard = Keyboard::new(&chip);
    assert_eq!(keyboard.take_back(), Back::Returned);
    chip.set(KeyboardBuffer, WAITS);
    // It is sending the next one.
    chip.busy.set(IN_1);
    assert_eq!(keyboard.take_back(), Back::Stuck);
}

#[test]
fn a_report_that_the_board_takes_at_the_last_moment_is_taken() {
    let chip = Chip::new(&[(KeyboardBuffer, WAITS)]);
    chip.before(AbortDone, |chip| chip.set(KeyboardBuffer, 8));
    assert_eq!(Keyboard::new(&chip).take_back(), Back::Taken);
    assert_eq!(chip.get(KeyboardBuffer), 8);
}

#[test]
fn a_missing_acknowledgment_counts_from_the_report_on() {
    let errors = [
        (SerialStatus, 1 << 27),
        (SerialStatus, 1 << 26),
        (SerialStatus, 1 << 25),
        (SerialStatus, 1 << 24),
        (SerialStatus, 1 << 23),
        (TransmitErrors, 1 << 2),
        (TransmitErrors, 1 << 3),
    ];
    for (register, error) in errors {
        // Also the count of another endpoint, which would keep one of the bits.
        for (counter, count) in [(TransmitErrors, 1), (ReceiveErrors, 1), (ReceiveErrors, 2)] {
            let status = TRANSACTION | SUSPENDED;
            let chip = Chip::new(&[(SerialStatus, status | ENDPOINT_ERROR), (counter, count)]);
            chip.set(register, chip.get(register) | error);
            assert!(Keyboard::new(&chip).will_write());
            assert_eq!(chip.get(TransmitErrors), 0);
            assert_eq!(chip.get(ReceiveErrors), 0);
            // Nothing else is cleared.
            assert_eq!(chip.get(SerialStatus), status);
        }
        let chip = Chip::default();
        let keyboard = Keyboard::new(&chip);
        chip.set(KeyboardBuffer, WAITS);
        assert_eq!(keyboard.take_back(), Back::Returned);
        chip.set(KeyboardBuffer, WAITS);
        chip.set(register, error);
        assert_eq!(keyboard.take_back(), Back::Unacknowledged);
        assert_eq!(chip.get(KeyboardBuffer) & AVAILABLE, 0);
    }
}

#[test]
fn no_report_is_written_after_a_bus_reset_that_the_library_has_not_seen() {
    let chip = Chip::new(&[(SerialStatus, BUS_RESET)]);
    assert!(!Keyboard::new(&chip).will_write());
}

#[test]
fn a_controller_that_does_not_leave_the_report_alone_is_stuck() {
    let chip = Chip::new(&[(KeyboardBuffer, WAITS)]);
    chip.busy.set(IN_1);
    assert_eq!(Keyboard::new(&chip).take_back(), Back::Stuck);
    assert_eq!(chip.get(KeyboardBuffer), WAITS);
    assert_eq!(chip.get(Abort), 0);
    // It waited for longer than an exchange with the endpoint takes, 0.1 ms at
    // 150 MHz, and for less than a millisecond, also when each of these cycles is
    // three.
    assert!((15_000..45_000).contains(&chip.waited()));
}

// The bus of the library.

fn keyboard() -> EndpointAddress {
    KEYBOARD.into()
}

/// The library's bus: it does to the buffer what `src/usb.rs` does, and gives
/// the events that the test wants.
struct Library<'c> {
    chip: &'c Chip,
    events: Rc<RefCell<VecDeque<Event>>>,
    calls: RefCell<Vec<(u8, bool)>>,
}

impl<'c> Library<'c> {
    fn new(chip: &'c Chip) -> Library<'c> {
        Library {
            chip,
            events: Rc::default(),
            calls: RefCell::default(),
        }
    }
}

impl embassy_usb_driver::Bus for Library<'_> {
    async fn enable(&mut self) {}

    async fn disable(&mut self) {}

    async fn poll(&mut self) -> Event {
        std::future::poll_fn(|_| match self.events.borrow_mut().pop_front() {
            Some(event) => Poll::Ready(event),
            None => Poll::Pending,
        })
        .await
    }

    fn endpoint_set_enabled(&mut self, endpoint: EndpointAddress, enabled: bool) {
        self.calls.borrow_mut().push((endpoint.into(), enabled));
        if endpoint == keyboard() {
            self.chip.write(KeyboardBuffer, DATA1);
        }
    }

    fn endpoint_set_stalled(&mut self, endpoint: EndpointAddress, stalled: bool) {
        self.calls.borrow_mut().push((endpoint.into(), stalled));
        if endpoint == keyboard() {
            let buffer = self.chip.read(KeyboardBuffer) & !STALL;
            let stall = if stalled { STALL } else { 0 };
            self.chip.write(KeyboardBuffer, buffer | stall);
        }
    }

    fn endpoint_is_stalled(&mut self, _: EndpointAddress) -> bool {
        self.chip.read(KeyboardBuffer) & STALL != 0
    }

    async fn remote_wakeup(&mut self) -> Result<(), Unsupported> {
        Err(Unsupported)
    }
}

/// The bus of a keyboard that the board configured.
fn configured<'c>(
    chip: &'c Chip,
    keyboard: &'c Keyboard<'c, Chip>,
) -> Bus<'c, 'c, Library<'c>, Chip> {
    let mut bus = Bus::new(Library::new(chip), keyboard);
    bus.endpoint_set_enabled(KEYBOARD.into(), true);
    assert_eq!(keyboard.heard(), Some(Heard::Configured));
    assert_eq!(keyboard.heard(), None);
    chip.writes();
    bus
}

/// Polls a future once.
fn once<F: Future>(future: F) -> Poll<F::Output> {
    pin!(future).poll(&mut Context::from_waker(Waker::noop()))
}

#[test]
fn a_halt_drops_the_report_and_begins_again_with_data0() {
    for data in [0, DATA1] {
        let chip = Chip::default();
        let slot = Keyboard::new(&chip);
        let mut bus = configured(&chip, &slot);
        chip.set(KeyboardBuffer, WAITS | data);
        bus.endpoint_set_stalled(keyboard(), true);
        assert_eq!(chip.get(KeyboardBuffer), STALL);
        assert!(bus.endpoint_is_stalled(keyboard()));
        // The report is gone before the library touches the buffer, while the
        // controller leaves the endpoint alone.
        assert_eq!(
            chip.writes(),
            [
                (AbortDone, IN_1),
                (Abort, IN_1),
                (KeyboardBuffer, STALL),
                (Abort, 0),
                (KeyboardBuffer, STALL),
            ]
        );
        // The keyboard sends as little as one without a configuration.
        assert_eq!(slot.heard(), Some(Heard::Deconfigured));
        bus.endpoint_set_stalled(keyboard(), false);
        // The library flips the bit before it writes, so this gives DATA0.
        assert_eq!(chip.get(KeyboardBuffer), DATA1);
        assert_eq!(
            chip.writes(),
            [
                (AbortDone, IN_1),
                (Abort, IN_1),
                (KeyboardBuffer, DATA1),
                (Abort, 0),
                (KeyboardBuffer, DATA1),
            ]
        );
        assert!(!bus.endpoint_is_stalled(keyboard()));
        assert_eq!(slot.heard(), Some(Heard::Configured));
        assert_eq!(slot.heard(), None);
    }
}

#[test]
fn the_end_of_a_halt_configures_no_keyboard_that_has_no_configuration() {
    type Act = fn(&mut Bus<'_, '_, Library<'_>, Chip>);
    // Taken away, by a request or by a bus reset.
    let acts: [Act; 2] = [
        |bus| bus.endpoint_set_enabled(keyboard(), false),
        |bus| assert_eq!(once(bus.poll()), Poll::Ready(Event::Reset)),
    ];
    for act in acts {
        let chip = Chip::default();
        let slot = Keyboard::new(&chip);
        let library = Library::new(&chip);
        library.events.replace([Event::Reset].into());
        let mut bus = Bus::new(library, &slot);
        let halt_and_end = |bus: &mut Bus<'_, '_, Library<'_>, Chip>| {
            bus.endpoint_set_stalled(keyboard(), true);
            assert_eq!(slot.heard(), None);
            bus.endpoint_set_stalled(keyboard(), false);
            assert_eq!(slot.heard(), None);
        };
        halt_and_end(&mut bus);
        bus.endpoint_set_enabled(keyboard(), true);
        assert_eq!(slot.heard(), Some(Heard::Configured));
        act(&mut bus);
        assert!(slot.heard().is_some());
        halt_and_end(&mut bus);
    }
}

#[test]
fn a_configuration_begins_with_data0_also_while_a_report_goes_out() {
    for enabled in [true, false] {
        let chip = Chip::default();
        let slot = Keyboard::new(&chip);
        let mut bus = configured(&chip, &slot);
        chip.set(KeyboardBuffer, WAITS);
        // The controller writes the buffer when the report is out.
        chip.before(AbortDone, |chip| chip.set(KeyboardBuffer, 8));
        bus.endpoint_set_enabled(keyboard(), enabled);
        assert_eq!(chip.get(KeyboardBuffer), DATA1);
        assert_eq!(
            chip.writes(),
            [
                (AbortDone, IN_1),
                (Abort, IN_1),
                (KeyboardBuffer, DATA1),
                (Abort, 0),
            ]
        );
        assert_eq!(slot.faults(), Faults::NONE);
    }
}

#[test]
fn what_the_board_asks_for_is_done_even_when_the_controller_is_stuck() {
    type Act = fn(&mut Bus<'_, '_, Library<'_>, Chip>);
    let acts: [(Act, u32); 2] = [
        (|bus| bus.endpoint_set_stalled(keyboard(), true), STALL),
        (|bus| bus.endpoint_set_enabled(keyboard(), true), DATA1),
    ];
    for (act, buffer) in acts {
        let chip = Chip::default();
        let slot = Keyboard::new(&chip);
        let mut bus = configured(&chip, &slot);
        chip.set(KeyboardBuffer, WAITS);
        chip.busy.set(IN_1);
        assert_eq!(slot.faults(), Faults::NONE);
        act(&mut bus);
        assert_eq!(chip.get(KeyboardBuffer), buffer);
        // It may have written the buffer afterwards.
        assert_eq!(slot.faults(), Faults::CONTROLLER);
    }
}

#[test]
fn nothing_is_waited_for_at_an_endpoint_that_is_off() {
    // The manual does not say that the controller ever calls it left alone.
    let chip = Chip::new(&[(KeyboardBuffer, 0)]);
    chip.busy.set(IN_1);
    let slot = Keyboard::new(&chip);
    let mut bus = Bus::new(Library::new(&chip), &slot);
    bus.endpoint_set_stalled(keyboard(), true);
    bus.endpoint_set_stalled(keyboard(), false);
    bus.endpoint_set_enabled(keyboard(), true);
    assert_eq!(chip.get(KeyboardBuffer), DATA1);
    assert_eq!((slot.faults(), chip.waited()), (Faults::NONE, 0));
}

#[test]
fn only_the_endpoint_of_the_keyboard_is_watched() {
    let chip = Chip::new(&[(KeyboardBuffer, WAITS)]);
    let slot = Keyboard::new(&chip);
    let library = Library::new(&chip);
    let mut bus = Bus::new(library, &slot);
    for other in [0x00, 0x80, 0x01, 0x82] {
        bus.endpoint_set_stalled(other.into(), true);
        bus.endpoint_set_enabled(other.into(), true);
    }
    assert_eq!(slot.heard(), None);
    assert_eq!(chip.writes(), []);
}

#[test]
fn a_suspended_bus_does_not_reach_the_usb_stack() {
    let chip = Chip::default();
    let slot = Keyboard::new(&chip);
    let library = Library::new(&chip);
    // A suspension from before the reset comes after it.
    library
        .events
        .replace([Event::PowerDetected, Event::Reset, Event::Suspend].into());
    let mut bus = Bus::new(library, &slot);
    assert_eq!(once(bus.poll()), Poll::Ready(Event::PowerDetected));
    assert_eq!(slot.heard(), None);
    assert_eq!(once(bus.poll()), Poll::Ready(Event::Reset));
    assert_eq!(slot.heard(), Some(Heard::Reset));
    assert_eq!(once(bus.poll()), Poll::Pending);
}

#[test]
fn a_driver_that_reports_a_suspension_forever_lets_the_others_run() {
    let chip = Chip::default();
    let slot = Keyboard::new(&chip);
    let library = Library::new(&chip);
    let events = library.events.clone();
    events.replace([Event::Suspend, Event::Resume].repeat(50).into());
    let mut bus = Bus::new(library, &slot);
    let mut poll = pin!(bus.poll());
    let wakes = Arc::new(Wakes::default());
    let waker = wakes.clone().into();
    let mut context = Context::from_waker(&waker);
    // One at a time, and it asks to be called again.
    for seen in 1..=100 {
        assert_eq!(poll.as_mut().poll(&mut context), Poll::Pending);
        assert_eq!(events.borrow().len(), 100 - seen);
        assert_eq!(wakes.0.load(Ordering::Relaxed), seen as u32);
    }
}

/// Counts how often a task is to be called again.
#[derive(Default)]
struct Wakes(AtomicU32);

impl Wake for Wakes {
    fn wake(self: Arc<Self>) {
        self.0.fetch_add(1, Ordering::Relaxed);
    }
}

#[test]
fn a_bus_reset_ends_what_came_before_it() {
    let chip = Chip::default();
    let slot = Keyboard::new(&chip);
    let library = Library::new(&chip);
    library.events.replace([Event::Reset, Event::Reset].into());
    let mut bus = Bus::new(library, &slot);
    for (enabled, last) in [(true, Heard::Configured), (false, Heard::Deconfigured)] {
        bus.endpoint_set_enabled(keyboard(), true);
        bus.endpoint_set_stalled(keyboard(), true);
        assert_eq!(once(bus.poll()), Poll::Ready(Event::Reset));
        bus.endpoint_set_enabled(keyboard(), true);
        bus.endpoint_set_enabled(keyboard(), enabled);
        // The last state comes last.
        assert_eq!(slot.heard(), Some(Heard::Reset));
        assert_eq!(slot.heard(), Some(last));
        assert_eq!(slot.heard(), None);
    }
}

#[test]
fn a_bus_reset_that_the_image_has_not_heard_of_disturbs_the_report() {
    let chip = Chip::default();
    let slot = Keyboard::new(&chip);
    let library = Library::new(&chip);
    library.events.replace([Event::Reset].into());
    let mut bus = Bus::new(library, &slot);
    bus.endpoint_set_enabled(keyboard(), true);
    // The library has cleared the bit of the controller, and the configuration
    // from before the reset is over.
    assert_eq!(once(bus.poll()), Poll::Ready(Event::Reset));
    assert_eq!(chip.get(SerialStatus) & BUS_RESET, 0);
    assert!(!slot.is_taken());
    // The endpoint is off, and nothing is waited for.
    chip.busy.set(IN_1);
    assert_eq!((slot.take_back(), chip.waited()), (Back::Disturbed, 0));
    assert!(!slot.will_write());
    assert_eq!(slot.heard(), Some(Heard::Reset));
    assert_eq!(slot.heard(), None);
    assert!(slot.will_write());
}

// The frames.

#[test]
fn the_bus_runs_while_its_frames_are_counted() {
    let chip = Chip::default();
    // The number of a frame from before the keyboard was connected.
    chip.set(FrameNumber, 700);
    let mut frames = FrameWatch::new(&chip);
    assert_eq!(frames.look(&chip, 0), Frames::Stopped);
    assert_eq!(frames.look(&chip, 10_000), Frames::Stopped);
    chip.set(FrameNumber, 1);
    assert_eq!(frames.look(&chip, 11_000), Frames::Running);
    assert_eq!(frames.look(&chip, 15_999), Frames::Running);
    assert_eq!(frames.look(&chip, 16_000), Frames::Stopped);
    // The number goes from 2047 to 0.
    chip.set(FrameNumber, 0);
    assert_eq!(frames.look(&chip, 17_000), Frames::Running);
    chip.set(SerialStatus, SUSPENDED);
    assert_eq!(frames.look(&chip, 17_001), Frames::Suspended);
}
