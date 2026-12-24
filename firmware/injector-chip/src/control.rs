//! What the library's control pipe leaves out: the end of a transfer that the
//! board gave up.

use core::future::{Future, poll_fn};
use core::pin::pin;
use core::task::Poll;

use embassy_usb_driver::{ControlPipe, EndpointError};

use crate::{Register, Registers};

/// Section 12.7.5, SIE_STATUS: a SETUP packet came, and the board reset the
/// bus.
const SETUP_RECEIVED: u32 = 1 << 17;
const BUS_RESET: u32 = 1 << 19;

/// The library's control pipe. A board ends a control transfer at any time by
/// the SETUP packet of the next one or by a bus reset. The library waits for
/// the rest of the first one all the same (`src/usb.rs`, lines 712 to 721, 757
/// to 766 and 806 to 814), and answers nothing any more.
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
        let mut part = pin!(part);
        poll_fn(|context| {
            if let Poll::Ready(given) = part.as_mut().poll(context) {
                return Poll::Ready(Some(given));
            }
            let status = registers.read(Register::SerialStatus);
            if status & (SETUP_RECEIVED | BUS_RESET) == 0 {
                return Poll::Pending;
            }
            // The part may have ended between the two looks, and the board gone
            // on to its next transfer.
            Poll::Ready(match part.as_mut().poll(context) {
                Poll::Ready(given) => Some(given),
                Poll::Pending => None,
            })
        })
        .await
    }
}

impl<P: ControlPipe, R: Registers> ControlPipe for Control<'_, P, R> {
    fn max_packet_size(&self) -> usize {
        self.library.max_packet_size()
    }

    async fn setup(&mut self) -> [u8; 8] {
        self.library.setup().await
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
        self.library.reject().await;
    }

    async fn accept_set_address(&mut self, address: u8) {
        Self::unless_given_up(self.registers, self.library.accept_set_address(address)).await;
    }
}
