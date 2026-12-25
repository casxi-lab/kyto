//! The serial line to the bench host: UART0 on GPIO0 and GPIO1, with 115,200
//! baud, 8 data bits, no parity and 1 stop bit.
//!
//! The library sets the line up. Its driver either waits for the line or needs
//! an interrupt, so the main loop moves the bytes itself: the UART keeps 32
//! bytes each way, which take 2.8 ms.

use core::ops::Range;

use embassy_rp::Peri;
use embassy_rp::pac::{PADS_BANK0, RESETS, UART0};
use embassy_rp::peripherals::{self, PIN_0, PIN_1};
use embassy_rp::uart::{Blocking, Config, Uart};
use kyto_link::{Answer, Command, FrameError, MAX_FRAME, Receiver, encode};

pub struct Serial {
    /// Keeps the line set up.
    _line: Uart<'static, Blocking>,
    receiver: Receiver,
    frame: [u8; MAX_FRAME],
    /// The bytes of the frame that the UART does not have yet.
    unsent: Range<usize>,
}

impl Serial {
    pub fn new(
        uart: Peri<'static, peripherals::UART0>,
        out: Peri<'static, PIN_0>,
        into: Peri<'static, PIN_1>,
    ) -> Serial {
        // What the library's `init` resets, and waits for, are the parts of the
        // RP2040 (`src/reset.rs`, line 5). UART0 is not among those bits: after a
        // reset of the processor alone it would keep the bytes from before, and
        // nobody would have waited until it is out of its reset.
        RESETS.reset().modify(|parts| parts.set_uart0(true));
        RESETS.reset().modify(|parts| parts.set_uart0(false));
        while !RESETS.reset_done().read().uart0() {}
        let line = Uart::new_blocking(uart, out, into, Config::default());
        // Without the adapter of the host nothing else holds the line at rest,
        // and the library turns the pad's hysteresis off (`src/uart/mod.rs`,
        // lines 931 to 935).
        PADS_BANK0.gpio(1).modify(|pad| {
            pad.set_pue(true);
            pad.set_schmitt(true);
        });
        Serial {
            _line: line,
            receiver: Receiver::new(),
            frame: [0; MAX_FRAME],
            unsent: 0..0,
        }
    }

    /// The next command that came whole, or why a frame is dropped.
    pub fn receive(&mut self) -> Option<Result<(u16, Command), FrameError>> {
        while !UART0.uartfr().read().rxfe() {
            // A byte with an error makes its frame wrong, as the CRC shows.
            let byte = UART0.uartdr().read().data();
            let frame = self.receiver.push(byte);
            if frame.is_some() {
                return frame;
            }
        }
        None
    }

    /// Hands the UART what it has room for. Asks for the next answer only when
    /// the last one has left the line, so that a more urgent one waits for one
    /// frame at most.
    pub fn send(&mut self, next: impl FnOnce() -> Option<(u16, Answer)>) {
        if self.unsent.is_empty()
            && !UART0.uartfr().read().busy()
            && let Some((sequence, answer)) = next()
        {
            self.unsent = 0..encode(sequence, &answer, &mut self.frame).len();
        }
        while !UART0.uartfr().read().txff()
            && let Some(at) = self.unsent.next()
        {
            let byte = self.frame[at];
            UART0.uartdr().write(|data| data.set_data(byte));
        }
    }
}
