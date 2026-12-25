//! A control transfer that the board gives up.

mod common;

use std::cell::{Cell, RefCell};
use std::future::{Future, poll_fn};
use std::pin::pin;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

use common::Chip;
use embassy_usb_driver::{ControlPipe, EndpointError};
use injector_chip::Register::{
    Abort, AbortDone, ControlIn, ControlOut, InterruptEnable, SerialStatus,
};
use injector_chip::{Control, Registers, board_went_on};

const SETUP_RECEIVED: u32 = 1 << 17;
const BUS_RESET: u32 = 1 << 19;

const AVAILABLE: u32 = 1 << 10;
const FULL: u32 = 1 << 15;
/// The answer to a request, 18 bytes, as the library writes it.
const ANSWER: u32 = FULL | AVAILABLE | 18;

/// The interrupts that the library has on, and the one that says that a SETUP
/// packet came.
const OTHERS: u32 = 0xd010;
const SETUP_INTERRUPT: u32 = 1 << 16;

/// Whether the board would get what waits, and whether it could send something.
fn waits(chip: &Chip) -> (bool, bool) {
    let state = |register| chip.get(register) & (AVAILABLE | FULL);
    (
        state(ControlIn) == AVAILABLE | FULL,
        state(ControlOut) == AVAILABLE,
    )
}

/// The library's control pipe: each part of a transfer hands the controller
/// something, and waits for the board.
#[derive(Clone)]
struct Library<'c> {
    chip: &'c Chip,
    board_went_on: Rc<Cell<bool>>,
    calls: Rc<RefCell<Vec<&'static str>>>,
    /// What the last part was called with.
    given: Rc<RefCell<String>>,
}

impl<'c> Library<'c> {
    fn new(chip: &'c Chip) -> Library<'c> {
        Library {
            chip,
            board_went_on: Rc::default(),
            calls: Rc::default(),
            given: Rc::default(),
        }
    }

    async fn part(&self, name: &'static str) {
        match name {
            "data_out" => self.chip.write(ControlOut, AVAILABLE),
            _ => self.chip.write(ControlIn, ANSWER),
        }
        poll_fn(|_| match self.board_went_on.get() {
            true => Poll::Ready(()),
            false => Poll::Pending,
        })
        .await;
        self.calls.borrow_mut().push(name);
    }
}

impl ControlPipe for Library<'_> {
    fn max_packet_size(&self) -> usize {
        64
    }

    async fn setup(&mut self) -> [u8; 8] {
        // Its handler of the interrupt did this just before.
        let enabled = self.chip.get(InterruptEnable);
        self.chip.set(InterruptEnable, enabled & !SETUP_INTERRUPT);
        self.calls.borrow_mut().push("setup");
        [1; 8]
    }

    async fn data_out(
        &mut self,
        buffer: &mut [u8],
        first: bool,
        last: bool,
    ) -> Result<usize, EndpointError> {
        self.given.replace(format!("{buffer:?} {first} {last}"));
        self.part("data_out").await;
        Ok(5)
    }

    async fn data_in(&mut self, data: &[u8], first: bool, last: bool) -> Result<(), EndpointError> {
        self.given.replace(format!("{data:?} {first} {last}"));
        self.part("data_in").await;
        Ok(())
    }

    async fn accept(&mut self) {
        self.part("accept").await;
    }

    async fn reject(&mut self) {
        self.calls.borrow_mut().push("reject");
    }

    async fn accept_set_address(&mut self, address: u8) {
        self.given.replace(address.to_string());
        self.part("accept_set_address").await;
    }
}

/// Every part of a transfer that waits for the board.
async fn part(control: &mut impl ControlPipe, name: &str) -> Result<usize, EndpointError> {
    match name {
        "data_out" => control.data_out(&mut [7, 8], true, false).await,
        "data_in" => control.data_in(&[1, 2, 3], false, true).await.map(|()| 0),
        "accept" => {
            control.accept().await;
            Ok(0)
        }
        "accept_set_address" => {
            control.accept_set_address(5).await;
            Ok(0)
        }
        "reject" => {
            control.reject().await;
            Ok(0)
        }
        _ => unreachable!(),
    }
}

/// Polls a future once.
fn once<F: Future>(future: F) -> Poll<F::Output> {
    pin!(future).poll(&mut Context::from_waker(Waker::noop()))
}

const PARTS: [&str; 4] = ["data_out", "data_in", "accept", "accept_set_address"];

#[test]
fn a_transfer_ends_when_the_board_starts_another_or_resets_the_bus() {
    for name in PARTS {
        // With the interrupt first, or just too late for it.
        for (event, interrupt) in [
            (SETUP_RECEIVED, true),
            (SETUP_RECEIVED, false),
            (BUS_RESET, true),
            (BUS_RESET, false),
        ] {
            let chip = Chip::default();
            let library = Library::new(&chip);
            let mut control = Control::new(library.clone(), &chip);
            let mut waits_for_board = pin!(part(&mut control, name));
            let mut context = Context::from_waker(Waker::noop());
            // Other flags of the register end nothing.
            chip.set(SerialStatus, !(SETUP_RECEIVED | BUS_RESET));
            let waiting = waits_for_board.as_mut().poll(&mut context);
            assert_eq!(waiting, Poll::Pending, "{name}");
            assert_ne!(waits(&chip), (false, false), "{name}");
            chip.set(SerialStatus, event);
            if interrupt {
                board_went_on(&chip);
                assert_eq!(waits(&chip), (false, false), "{name}");
            }
            let Poll::Ready(ended) = waits_for_board.as_mut().poll(&mut context) else {
                panic!("{name} still waits");
            };
            if name.starts_with("data") {
                assert_eq!(ended, Err(EndpointError::Disabled), "{name}");
            }
            // The library must not take it for done, as for a new address.
            assert!(library.calls.borrow().is_empty(), "{name}");
            // The board does not get it as the answer to its next request.
            assert_eq!(waits(&chip), (false, false), "{name}");
        }
    }
}

#[test]
fn nothing_is_handed_over_for_a_transfer_that_is_over() {
    // Also no refusal: the board would take it for that of its next request.
    for name in PARTS.into_iter().chain(["reject"]) {
        for event in [SETUP_RECEIVED, BUS_RESET] {
            let chip = Chip::new(&[(SerialStatus, event)]);
            let library = Library::new(&chip);
            let mut control = Control::new(library.clone(), &chip);
            assert!(once(part(&mut control, name)).is_ready(), "{name}");
            assert_eq!(chip.writes(), [], "{name}");
            assert!(library.calls.borrow().is_empty(), "{name}");
        }
    }
}

#[test]
fn a_transfer_that_ended_just_before_the_next_one_is_done() {
    for name in PARTS {
        let chip = Chip::default();
        let library = Library::new(&chip);
        let mut control = Control::new(library.clone(), &chip);
        let mut part = pin!(part(&mut control, name));
        let mut context = Context::from_waker(Waker::noop());
        assert_eq!(part.as_mut().poll(&mut context), Poll::Pending, "{name}");
        let went_on = library.board_went_on.clone();
        chip.before(SerialStatus, move |chip| {
            went_on.set(true);
            chip.set(SerialStatus, SETUP_RECEIVED);
        });
        let bytes = if name == "data_out" { 5 } else { 0 };
        let done = part.as_mut().poll(&mut context);
        assert_eq!(done, Poll::Ready(Ok(bytes)), "{name}");
        assert_eq!(*library.calls.borrow(), [name]);
        // What the library got ready for the end of the transfer is over too.
        assert_eq!(waits(&chip), (false, false), "{name}");
    }
}

#[test]
fn what_waits_is_kept_back_while_the_controller_leaves_it_alone() {
    // Another endpoint is being left alone when the interrupt comes.
    const IN_1: u32 = 1 << 2;
    for (answer, room, expected) in [
        (ANSWER, AVAILABLE, (ANSWER & !FULL, AVAILABLE | FULL)),
        (ANSWER, 0, (ANSWER & !FULL, FULL)),
        (18, AVAILABLE, (18, AVAILABLE | FULL)),
    ] {
        // Either of the two, or both.
        for busy in 0..=0b11 {
            let chip = Chip::new(&[
                (SerialStatus, SETUP_RECEIVED),
                (ControlIn, answer),
                (ControlOut, room),
                (Abort, IN_1),
            ]);
            chip.busy.set(busy);
            board_went_on(&chip);
            assert_eq!((chip.get(ControlIn), chip.get(ControlOut)), expected);
            assert_eq!(chip.get(Abort), IN_1);
            // It waits for both of them, for longer than an exchange takes.
            assert!(busy == 0 || chip.waited() >= 15_000);
            if busy == 0 {
                // The board may ask for the next answer after a few microseconds.
                assert!(chip.waited() <= 200);
                assert_eq!(
                    chip.writes(),
                    [
                        (AbortDone, 0b11),
                        (Abort, IN_1 | 0b11),
                        (ControlIn, expected.0),
                        (ControlOut, expected.1),
                        (Abort, IN_1),
                    ]
                );
            }
            // There is nothing left to do.
            chip.writes();
            board_went_on(&chip);
            assert_eq!(chip.writes(), []);
        }
    }
    // The interrupt also comes for other reasons.
    let chip = Chip::new(&[(ControlIn, ANSWER), (ControlOut, AVAILABLE)]);
    board_went_on(&chip);
    assert_eq!(chip.writes(), []);
}

#[test]
fn the_interrupt_for_the_next_request_is_on_during_a_transfer() {
    let chip = Chip::new(&[(InterruptEnable, OTHERS | SETUP_INTERRUPT)]);
    let mut control = Control::new(Library::new(&chip), &chip);
    assert_eq!(once(control.setup()), Poll::Ready([1; 8]));
    assert_eq!(chip.get(InterruptEnable), OTHERS | SETUP_INTERRUPT);
}

#[test]
fn the_library_gets_what_the_usb_stack_gives() {
    for (name, given) in [
        ("data_out", "[7, 8] true false"),
        ("data_in", "[1, 2, 3] false true"),
        ("accept_set_address", "5"),
    ] {
        let chip = Chip::default();
        let library = Library::new(&chip);
        let mut control = Control::new(library.clone(), &chip);
        assert_eq!(once(part(&mut control, name)), Poll::Pending, "{name}");
        assert_eq!(*library.given.borrow(), given);
    }
}

#[test]
fn the_library_refuses_a_request() {
    let chip = Chip::default();
    let library = Library::new(&chip);
    let mut control = Control::new(library.clone(), &chip);
    assert_eq!(once(control.reject()), Poll::Ready(()));
    assert_eq!(*library.calls.borrow(), ["reject"]);
    assert_eq!(control.max_packet_size(), 64);
}
