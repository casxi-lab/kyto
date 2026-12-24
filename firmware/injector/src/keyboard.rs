//! The keyboard while it is connected: the report that waits, and what the
//! board does.

use core::task::Poll;

use embassy_futures::poll_once;
use embassy_rp::peripherals::USB;
use embassy_rp::usb::{Endpoint, In};
use embassy_time::Instant;
use embassy_usb::driver::EndpointIn;
use injector_chip::{Back, FrameWatch, Heard, Keyboard, controller_faults};
use injector_logic::{BusEvent, Input, Outcome};
use kyto_link::{Faults, KeyReport};

use crate::registers::Hardware;

pub struct Connected<'a> {
    reports: &'a Keyboard<'static, Hardware>,
    endpoint: Endpoint<'a, USB, In>,
    /// The ticket of the report that waits in the endpoint.
    waiting: Option<u32>,
    frames: FrameWatch,
}

impl<'a> Connected<'a> {
    pub fn new(
        reports: &'a Keyboard<'static, Hardware>,
        endpoint: Endpoint<'a, USB, In>,
    ) -> Connected<'a> {
        Connected {
            reports,
            endpoint,
            waiting: None,
            frames: FrameWatch::default(),
        }
    }

    /// Gives a report to the USB controller. If that fails, says what became of
    /// the report.
    pub fn submit(&mut self, ticket: u32, report: KeyReport) -> Option<Input> {
        if !self.reports.will_write() {
            return Some(Input::Report(ticket, Outcome::Lost));
        }
        // It only waits for a buffer that is not free, and the logic gives no
        // report before the last one is gone.
        match poll_once(self.endpoint.write(&report.bytes())) {
            Poll::Ready(Ok(())) => {
                self.waiting = Some(ticket);
                None
            }
            _ => Some(Input::Fault(Faults::CONTROLLER)),
        }
    }

    /// Takes the report back that waits. `None` when the board did something
    /// that ends the report: [`Connected::event`] gives that next.
    pub fn take_back(&mut self, ticket: u32) -> Option<Input> {
        let outcome = match self.reports.take_back() {
            Back::Taken => Outcome::Taken { taken_us: now() },
            Back::Returned => Outcome::Returned,
            Back::Unacknowledged => Outcome::Unacknowledged,
            Back::Disturbed => return None,
            Back::Stuck => return Some(Input::Fault(Faults::CONTROLLER)),
        };
        self.waiting = None;
        Some(Input::Report(ticket, outcome))
    }

    /// What the bus and the controller say now.
    pub fn look(&mut self) -> [Input; 2] {
        let frames = self.frames.look(&Hardware, now());
        [
            Input::Fault(controller_faults(&Hardware)),
            Input::Bus(BusEvent::Frames(frames)),
        ]
    }

    /// The next thing that happened to the report or on the bus.
    pub fn event(&mut self) -> Option<Input> {
        if let Some(ticket) = self.waiting
            && self.reports.is_taken()
        {
            self.waiting = None;
            let taken_us = now();
            return Some(Input::Report(ticket, Outcome::Taken { taken_us }));
        }
        loop {
            let heard = self.reports.heard()?;
            // Each of these empties the buffer.
            let waiting = self.waiting.take();
            return Some(match heard {
                Heard::Reset => Input::Bus(BusEvent::Reset),
                Heard::Configured => Input::Bus(BusEvent::Configured),
                Heard::Deconfigured => Input::Bus(BusEvent::Deconfigured),
                Heard::Halted => match waiting {
                    Some(ticket) => Input::Report(ticket, Outcome::Lost),
                    None => continue,
                },
            });
        }
    }
}

/// The clock of the injector, in microseconds since its start.
pub fn now() -> u64 {
    Instant::now().as_micros()
}
