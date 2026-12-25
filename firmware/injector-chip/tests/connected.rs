//! The keyboard while it is connected: which word a report gets, and in which
//! order the decisions hear of what the board did.

mod common;

use std::cell::{Cell, RefCell};
use std::future::pending;

use common::Chip;
use embassy_usb_driver::{Bus as _, EndpointAddress, EndpointIn, EndpointInfo, Event, Unsupported};
use embassy_usb_driver::{Endpoint, EndpointError, EndpointType};
use injector_chip::Register::{
    FrameNumber, KeyboardBuffer, LineStateTuning, SerialStatus, StateWatchdog,
};
use injector_chip::{Bus, Connected, KEYBOARD, Keyboard, Registers, tune};
use injector_logic::{BusEvent, Input, Outcome};
use kyto_link::{Faults, Frames, KeyReport};

const AVAILABLE: u32 = 1 << 10;
const STALL: u32 = 1 << 11;
const FULL: u32 = 1 << 15;
const BUS_RESET: u32 = 1 << 19;
/// SIE_STATUS, RX_TIMEOUT.
const NO_ACKNOWLEDGMENT: u32 = 1 << 27;

/// The time at the start of a test.
const NOW: u64 = 1_234_567;
const TICKET: u32 = 7;
const TAKEN: Input = Input::Report(TICKET, Outcome::Taken { taken_us: NOW });

thread_local! {
    static CLOCK: Cell<u64> = const { Cell::new(NOW) };
}

fn now() -> u64 {
    CLOCK.get()
}

/// The library's endpoint of the keyboard.
struct Pipe<'c> {
    chip: &'c Chip,
    info: EndpointInfo,
    writes: &'c RefCell<Vec<Vec<u8>>>,
}

impl Endpoint for Pipe<'_> {
    fn info(&self) -> &EndpointInfo {
        &self.info
    }

    async fn wait_enabled(&mut self) {}
}

impl EndpointIn for Pipe<'_> {
    async fn write(&mut self, bytes: &[u8]) -> Result<(), EndpointError> {
        if self.chip.read(KeyboardBuffer) & AVAILABLE != 0 {
            pending().await
        }
        self.writes.borrow_mut().push(bytes.to_vec());
        let length = u32::try_from(bytes.len()).unwrap();
        self.chip.write(KeyboardBuffer, FULL | AVAILABLE | length);
        Ok(())
    }
}

/// The library's bus, which only empties the buffer.
struct Wire<'c>(&'c Chip);

impl embassy_usb_driver::Bus for Wire<'_> {
    async fn enable(&mut self) {}

    async fn disable(&mut self) {}

    async fn poll(&mut self) -> Event {
        pending().await
    }

    fn endpoint_set_enabled(&mut self, _: EndpointAddress, _: bool) {
        self.0.write(KeyboardBuffer, 0);
    }

    fn endpoint_set_stalled(&mut self, _: EndpointAddress, _: bool) {}

    fn endpoint_is_stalled(&mut self, _: EndpointAddress) -> bool {
        self.0.read(KeyboardBuffer) & STALL != 0
    }

    async fn remote_wakeup(&mut self) -> Result<(), Unsupported> {
        Err(Unsupported)
    }
}

/// Lets `test` have a keyboard that the board configured, with the number of
/// reports that were written.
fn connected(
    test: impl FnOnce(&Chip, &mut Connected<'_, '_, Pipe<'_>, Chip>, &mut dyn FnMut(Act)),
) {
    CLOCK.set(NOW);
    let chip = Chip::default();
    let writes = RefCell::default();
    tune(&chip);
    let keyboard = Keyboard::new(&chip);
    let pipe = Pipe {
        chip: &chip,
        info: EndpointInfo {
            addr: KEYBOARD.into(),
            ep_type: EndpointType::Interrupt,
            max_packet_size: 8,
            interval_ms: 1,
        },
        writes: &writes,
    };
    let mut connected = Connected::new(&keyboard, &chip, pipe, now);
    let mut bus = Bus::new(Wire(&chip), &keyboard);
    let mut board = |act| match act {
        Act::Configure(on) => bus.endpoint_set_enabled(KEYBOARD.into(), on),
        Act::Halt(on) => bus.endpoint_set_stalled(KEYBOARD.into(), on),
        Act::Written(reports) => assert_eq!(*writes.borrow(), reports),
    };
    board(Act::Configure(true));
    assert_eq!(connected.event(), Some(Input::Bus(BusEvent::Configured)));
    assert_eq!(connected.event(), None);
    test(&chip, &mut connected, &mut board);
}

/// What the board does, or which reports were written until now.
enum Act {
    Configure(bool),
    Halt(bool),
    Written(&'static [[u8; 8]]),
}

const KEYS: KeyReport = KeyReport {
    modifiers: 2,
    keys: [4, 5, 6, 7, 8, 9],
};

#[test]
fn a_report_that_the_board_takes_gets_its_time() {
    connected(|chip, connected, _| {
        assert_eq!(connected.submit(TICKET, KeyReport::NONE), None);
        assert_eq!(chip.get(KeyboardBuffer), FULL | AVAILABLE | 8);
        assert_eq!(connected.event(), None);
        chip.set(KeyboardBuffer, 8);
        assert_eq!(connected.event(), Some(TAKEN));
        // Only once.
        assert_eq!(connected.event(), None);
        // At the last moment.
        assert_eq!(connected.submit(TICKET, KeyReport::NONE), None);
        chip.set(KeyboardBuffer, 8);
        assert_eq!(connected.take_back(TICKET), Some(TAKEN));
        assert_eq!(connected.event(), None);
    });
}

#[test]
fn a_report_that_is_taken_back_was_not_taken() {
    for (status, outcome) in [
        (0, Outcome::Returned),
        (NO_ACKNOWLEDGMENT, Outcome::Unacknowledged),
    ] {
        connected(|chip, connected, _| {
            assert_eq!(connected.submit(TICKET, KeyReport::NONE), None);
            chip.set(SerialStatus, status);
            let word = Input::Report(TICKET, outcome);
            assert_eq!(connected.take_back(TICKET), Some(word));
            // The empty buffer is not a report that was taken.
            assert_eq!(chip.get(KeyboardBuffer) & AVAILABLE, 0);
            assert_eq!(connected.event(), None);
        });
    }
}

#[test]
fn what_the_board_does_ends_the_report_without_a_word_on_it() {
    let acts = [
        (Act::Configure(true), BusEvent::Configured),
        (Act::Configure(false), BusEvent::Deconfigured),
        (Act::Halt(true), BusEvent::Deconfigured),
        (Act::Halt(false), BusEvent::Configured),
    ];
    for (act, event) in acts {
        connected(|_, connected, board| {
            assert_eq!(connected.submit(TICKET, KeyReport::NONE), None);
            board(act);
            assert_eq!(connected.take_back(TICKET), None);
            // A report that comes before the event is not written.
            assert_eq!(connected.submit(TICKET + 1, KeyReport::NONE), None);
            board(Act::Written(&[[0; 8]]));
            assert_eq!(connected.event(), Some(Input::Bus(event)));
            assert_eq!(connected.event(), None);
            assert_eq!(connected.submit(TICKET + 2, KEYS), None);
            board(Act::Written(&[[0; 8], [2, 0, 4, 5, 6, 7, 8, 9]]));
        });
    }
}

#[test]
fn a_report_that_was_taken_before_the_board_went_on_is_not_known_to_be_taken() {
    connected(|chip, connected, board| {
        assert_eq!(connected.submit(TICKET, KeyReport::NONE), None);
        chip.set(KeyboardBuffer, 8);
        board(Act::Configure(true));
        let event = Input::Bus(BusEvent::Configured);
        assert_eq!(connected.event(), Some(event));
        assert_eq!(connected.event(), None);
    });
}

#[test]
fn a_controller_that_does_not_do_its_part_is_a_fault() {
    let fault = Input::Fault(Faults::CONTROLLER);
    connected(|chip, connected, board| {
        // The buffer is not free.
        chip.set(KeyboardBuffer, FULL | AVAILABLE | 8);
        assert_eq!(connected.submit(TICKET, KeyReport::NONE), Some(fault));
        assert_eq!(connected.look()[1], Input::Fault(Faults::NONE));
        chip.busy.set(u32::MAX);
        assert_eq!(connected.take_back(TICKET), Some(fault));
        assert_eq!(connected.look()[1], Input::Fault(Faults::NONE));
        board(Act::Configure(true));
        assert_eq!(connected.look()[0], fault);
        chip.set(LineStateTuning, 0);
        let both = Faults::CONTROLLER.with(Faults::LINE_STATE);
        assert_eq!(connected.look()[0], Input::Fault(both));
    });
    connected(|chip, connected, _| {
        chip.set(StateWatchdog, 0);
        assert_eq!(connected.look()[0], fault);
    });
}

#[test]
fn the_time_before_the_connection_does_not_count() {
    CLOCK.set(NOW);
    let chip = Chip::new(&[(SerialStatus, BUS_RESET), (FrameNumber, 700)]);
    tune(&chip);
    let keyboard = Keyboard::new(&chip);
    let writes = RefCell::default();
    let pipe = Pipe {
        chip: &chip,
        info: EndpointInfo {
            addr: KEYBOARD.into(),
            ep_type: EndpointType::Interrupt,
            max_packet_size: 8,
            interval_ms: 1,
        },
        writes: &writes,
    };
    let mut connected = Connected::new(&keyboard, &chip, pipe, now);
    assert_eq!(chip.get(SerialStatus), 0);
    let frames = |frames| Input::Bus(BusEvent::Frames(frames));
    // It comes before the word that there is no fault.
    assert_eq!(connected.look()[0], frames(Frames::Stopped));
    chip.set(FrameNumber, 701);
    assert_eq!(connected.look()[0], frames(Frames::Running));
    assert_eq!(connected.event(), None);
    // The board stops the bus, and nothing but the time shows it.
    CLOCK.set(NOW + 4_999);
    assert_eq!(connected.look()[0], frames(Frames::Running));
    CLOCK.set(NOW + 5_000);
    assert_eq!(connected.look()[0], frames(Frames::Stopped));
}
