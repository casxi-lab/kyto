//! What the library's control pipe leaves out: the end of a transfer that the
//! board gave up.

use core::future::{Future, poll_fn};
use core::pin::pin;
use core::task::Poll;

use embassy_usb_driver::{ControlPipe, EndpointError};

use crate::usb::{AVAILABLE, BUS_RESET, SETUP_RECEIVED, alone};
use crate::{Register, Registers};

/// Section 12.7.5, INTE: a SETUP packet came.
const SETUP_INTERRUPT: u32 = 1 << 16;

/// The endpoints 0 IN and 0 OUT in EP_ABORT and EP_ABORT_DONE (section 12.7.5).
const CONTROL_ABORT: u32 = 0b11;

/// Section 12.7.3.7.4, for the first of the two buffers.
const FULL: u32 = 1 << 15;

/// The library's control pipe. A board ends a control transfer at any time by
/// the SETUP packet of the next one or by a bus reset. The library waits for
/// the rest of the first one all the same (`src/usb.rs`, lines 712 to 721, 757
/// to 766 and 806 to 814), and answers nothing any more. What it had handed to
/// the controller would go out as the answer to the next request;
/// [`board_went_on`] keeps it back.
pub struct Control<'r, P, R> {
    library: P,
    registers: &'r R,
}

impl<'r, P, R: Registers> Control<'r, P, R> {
    pub const fn new(library: P, registers: &'r R) -> Self {
        Control { library, registers }
    }

    /// Carries out a part of a transfer; `None` once the board gave it up.
    async fn unless_given_up<T>(registers: &R, part: impl Future<Output = T>) -> Option<T> {
        // Then the controller gets nothing for it any more.
        if went_on(registers) {
            return None;
        }
        let mut part = pin!(part);
        let done = poll_fn(|context| {
            if let Poll::Ready(given) = part.as_mut().poll(context) {
                return Poll::Ready(Some(given));
            }
            if !went_on(registers) {
                return Poll::Pending;
            }
            // The part may have ended between the two looks, and the board gone
            // on to its next transfer.
            Poll::Ready(match part.as_mut().poll(context) {
                Poll::Ready(given) => Some(given),
                Poll::Pending => None,
            })
        })
        .await;
        // The library may have handed something over just after the interrupt.
        board_went_on(registers);
        done
    }
}

/// Whether the board gave up the transfer that the library works on. The
/// library clears both bits when it begins with what came instead.
fn went_on(registers: &impl Registers) -> bool {
    registers.read(Register::SerialStatus) & (SETUP_RECEIVED | BUS_RESET) != 0
}

/// Keeps back what waits in the endpoint 0 when the board gave its transfer up.
/// To be called from the interrupt of the USB controller, before the handler of
/// the library: the board can ask for the answer to its next request a few
/// microseconds after the SETUP packet, which is long before the main loop runs.
pub fn board_went_on(registers: &impl Registers) {
    // The controller sends only a buffer that is available and full, and fills
    // only one that is available and not full (sections 12.7.3.8.2 and
    // 12.7.3.8.3).
    let state = |register| registers.read(register) & (AVAILABLE | FULL);
    let sends = state(Register::ControlIn) == AVAILABLE | FULL;
    let fills = state(Register::ControlOut) == AVAILABLE;
    if !went_on(registers) || !(sends || fills) {
        return;
    }
    // Both stay available, since the library takes one that is not for one that
    // the board is done with, and would go on, as to a new address. Its `setup`
    // writes them anew.
    let keep = || {
        let buffer = registers.read(Register::ControlIn);
        registers.write(Register::ControlIn, buffer & !FULL);
        let buffer = registers.read(Register::ControlOut);
        registers.write(Register::ControlOut, buffer | FULL);
    };
    if alone(registers, CONTROL_ABORT, |_| keep()).is_none() {
        keep();
    }
}

impl<P: ControlPipe, R: Registers> ControlPipe for Control<'_, P, R> {
    fn max_packet_size(&self) -> usize {
        self.library.max_packet_size()
    }

    /// The interrupt for the next SETUP packet has to be on from here. The
    /// library turns it off with each one (`src/usb.rs`, lines 286 to 289), and
    /// on again only when it is done with the transfer (line 669).
    async fn setup(&mut self) -> [u8; 8] {
        let request = self.library.setup().await;
        // The handler of the library may turn off another interrupt between the
        // two. Then that one comes once more.
        let enabled = self.registers.read(Register::InterruptEnable);
        self.registers
            .write(Register::InterruptEnable, enabled | SETUP_INTERRUPT);
        request
    }

    async fn data_out(
        &mut self,
        buffer: &mut [u8],
        first: bool,
        last: bool,
    ) -> Result<usize, EndpointError> {
        let part = self.library.data_out(buffer, first, last);
        let done = Self::unless_given_up(self.registers, part).await;
        done.unwrap_or(Err(EndpointError::Disabled))
    }

    async fn data_in(&mut self, data: &[u8], first: bool, last: bool) -> Result<(), EndpointError> {
        let part = self.library.data_in(data, first, last);
        let done = Self::unless_given_up(self.registers, part).await;
        done.unwrap_or(Err(EndpointError::Disabled))
    }

    async fn accept(&mut self) {
        Self::unless_given_up(self.registers, self.library.accept()).await;
    }

    async fn reject(&mut self) {
        Self::unless_given_up(self.registers, self.library.reject()).await;
    }

    async fn accept_set_address(&mut self, address: u8) {
        Self::unless_given_up(self.registers, self.library.accept_set_address(address)).await;
    }
}
