//! A control transfer that the board gives up.

mod common;

use std::cell::{Cell, RefCell};
use std::future::{Future, poll_fn};
use std::pin::pin;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

use common::Chip;
use embassy_usb_driver::{ControlPipe, EndpointError};
use injector_chip::Control;
use injector_chip::Register::SerialStatus;

const SETUP_RECEIVED: u32 = 1 << 17;
const BUS_RESET: u32 = 1 << 19;

/// The library's control pipe: each part of a transfer waits for the board.
#[derive(Clone, Default)]
struct Library {
    board_went_on: Rc<Cell<bool>>,
    calls: Rc<RefCell<Vec<&'static str>>>,
}

impl Library {
    async fn part(&self, name: &'static str) {
        poll_fn(|_| match self.board_went_on.get() {
            true => Poll::Ready(()),
            false => Poll::Pending,
        })
        .await;
        self.calls.borrow_mut().push(name);
    }
}

impl ControlPipe for Library {
    fn max_packet_size(&self) -> usize {
        64
    }

    async fn setup(&mut self) -> [u8; 8] {
        self.part("setup").await;
        [1; 8]
    }

    async fn data_out(&mut self, _: &mut [u8], _: bool, _: bool) -> Result<usize, EndpointError> {
        self.part("data_out").await;
        Ok(5)
    }

    async fn data_in(&mut self, _: &[u8], _: bool, _: bool) -> Result<(), EndpointError> {
        self.part("data_in").await;
        Ok(())
    }

    async fn accept(&mut self) {
        self.part("accept").await;
    }

    async fn reject(&mut self) {
        self.part("reject").await;
    }

    async fn accept_set_address(&mut self, _: u8) {
        self.part("accept_set_address").await;
    }
}

/// Every part of a transfer that waits for the board.
async fn part(control: &mut impl ControlPipe, name: &str) -> Result<usize, EndpointError> {
    match name {
        "data_out" => control.data_out(&mut [0; 8], true, true).await,
        "data_in" => control.data_in(&[0; 8], true, true).await.map(|()| 0),
        "accept" => {
            control.accept().await;
            Ok(0)
        }
        "accept_set_address" => {
            control.accept_set_address(1).await;
            Ok(0)
        }
        _ => unreachable!(),
    }
}

const PARTS: [&str; 4] = ["data_out", "data_in", "accept", "accept_set_address"];

#[test]
fn a_transfer_ends_when_the_board_starts_another_or_resets_the_bus() {
    for name in PARTS {
        for event in [SETUP_RECEIVED, BUS_RESET] {
            let chip = Chip::default();
            let library = Library::default();
            let mut control = Control::new(library.clone(), &chip);
            let mut waits = pin!(part(&mut control, name));
            let mut context = Context::from_waker(Waker::noop());
            // Other flags of the register end nothing.
            chip.set(SerialStatus, !(SETUP_RECEIVED | BUS_RESET));
            assert_eq!(waits.as_mut().poll(&mut context), Poll::Pending, "{name}");
            chip.set(SerialStatus, event);
            let Poll::Ready(ended) = waits.as_mut().poll(&mut context) else {
                panic!("{name} still waits");
            };
            if name.starts_with("data") {
                assert_eq!(ended, Err(EndpointError::Disabled), "{name}");
            }
            // The library must not take it for done, as for a new address.
            assert!(library.calls.borrow().is_empty(), "{name}");
        }
    }
}

#[test]
fn a_transfer_that_ended_just_before_the_next_one_is_done() {
    for name in PARTS {
        let chip = Chip::default();
        let library = Library::default();
        let mut control = Control::new(library.clone(), &chip);
        let went_on = library.board_went_on.clone();
        chip.before(SerialStatus, move |chip| {
            went_on.set(true);
            chip.set(SerialStatus, SETUP_RECEIVED);
        });
        let bytes = if name == "data_out" { 5 } else { 0 };
        let done = pin!(part(&mut control, name)).poll(&mut Context::from_waker(Waker::noop()));
        assert_eq!(done, Poll::Ready(Ok(bytes)), "{name}");
        assert_eq!(*library.calls.borrow(), [name]);
    }
}
