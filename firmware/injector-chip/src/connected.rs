//! The keyboard while it is connected: the report that waits, and what the
//! board does.

use core::pin::pin;
use core::task::{Context, Poll, Waker};

use embassy_usb_driver::EndpointIn;
use injector_logic::{BusEvent, Input, Outcome};
use kyto_link::{Faults, KeyReport};

use crate::{Back, FrameWatch, Heard, Keyboard, Registers, controller_faults};

pub struct Connected<'k, 'r, E, R> {
    keyboard: &'k Keyboard<'r, R>,
    registers: &'r R,
    endpoint: E,
    /// The clock of the injector, in microseconds since its start.
    clock: fn() -> u64,
    /// The ticket of the report that waits in the endpoint.
    waiting: Option<u32>,
    frames: FrameWatch,
}

impl<'k, 'r, E: EndpointIn, R: Registers> Connected<'k, 'r, E, R> {
    /// To be called just after the pull-up went on.
    pub fn new(
        keyboard: &'k Keyboard<'r, R>,
        registers: &'r R,
        endpoint: E,
        clock: fn() -> u64,
    ) -> Self {
        keyboard.begin();
        Connected {
            keyboard,
            registers,
            endpoint,
            clock,
            waiting: None,
            frames: FrameWatch::new(registers),
        }
    }

    /// Gives a report to the USB controller, or says that this failed. When the
    /// board did something that ends the report before it is written,
    /// [`Connected::event`] gives that next.
    pub fn submit(&mut self, ticket: u32, report: KeyReport) -> Option<Input> {
        if !self.keyboard.will_write() {
            return None;
        }
        // It only waits for a buffer that is not free, and the logic gives no
        // report before the last one is gone.
        let bytes = report.bytes();
        let written =
            pin!(self.endpoint.write(&bytes)).poll(&mut Context::from_waker(Waker::noop()));
        match written {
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
        let outcome = match self.keyboard.take_back() {
            Back::Taken => Outcome::Taken {
                taken_us: (self.clock)(),
            },
            Back::Returned => Outcome::Returned,
            Back::Unacknowledged => Outcome::Unacknowledged,
            Back::Disturbed => return None,
            Back::Stuck => return Some(Input::Fault(Faults::CONTROLLER)),
        };
        self.waiting = None;
        Some(Input::Report(ticket, outcome))
    }

    /// What the bus and the controller say now. When the time of a report is
    /// over, the logic asks for it back with the first input that it gets. A fault
    /// goes before that, and else whether the bus runs: without it the logic would
    /// blame the board.
    pub fn look(&mut self) -> [Input; 2] {
        let frames = self.frames.look(self.registers, (self.clock)());
        let frames = Input::Bus(BusEvent::Frames(frames));
        let faults = controller_faults(self.registers).with(self.keyboard.faults());
        if faults.is_none() {
            [frames, Input::Fault(faults)]
        } else {
            [Input::Fault(faults), frames]
        }
    }

    /// The next thing that happened to the report or on the bus. The report comes
    /// first: it was taken before what the board did on the bus, or it is not
    /// known to be taken.
    pub fn event(&mut self) -> Option<Input> {
        if let Some(ticket) = self.waiting
            && self.keyboard.is_taken()
        {
            self.waiting = None;
            let taken_us = (self.clock)();
            return Some(Input::Report(ticket, Outcome::Taken { taken_us }));
        }
        let heard = self.keyboard.heard()?;
        // The logic takes each of these for the end of the report. The library
        // empties its buffer at the latest when the board configures the keyboard
        // again, and the logic gives no other report before.
        self.waiting = None;
        Some(Input::Bus(match heard {
            Heard::Reset => BusEvent::Reset,
            Heard::Configured => BusEvent::Configured,
            Heard::Deconfigured => BusEvent::Deconfigured,
        }))
    }
}
