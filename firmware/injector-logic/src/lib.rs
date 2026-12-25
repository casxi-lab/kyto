//! What the key injector decides: when the pull-up on the USB data line may be
//! on, which report goes to the board and when, what the host is told, and in
//! which order. The code that touches the chip carries it out.
//!
//! # The two sides
//!
//! The firmware gives [`Injector::handle`] one [`Input`] at a time, each with
//! the time of the injector's clock, and carries out the [`Output`] that comes
//! back before it gives the next one. It keeps these rules:
//!
//! 1. It gives [`Input::Tick`] at least every millisecond when nothing else
//!    comes. The limits are only looked at when an input comes. The clock begins
//!    near zero at a reset and never goes back, so it does not get to its end.
//! 2. At its start it turns the pull-up off and reads it back before
//!    [`Injector::new`], and gives what it read in [`Start`].
//! 3. After [`Output::Connect`] and [`Output::Disconnect`] it reads the pull-up
//!    back from its register and gives [`Input::PullUp`], and it does so again
//!    every few milliseconds. It sets up the USB device at `Connect` and at no
//!    other time, and gives it up at `Disconnect`, so that nothing but an
//!    accepted `attach` turns the pull-up on. When it finds a fault while it sets
//!    the device up, it leaves the pull-up off and gives [`Input::Fault`]
//!    instead.
//! 4. It gives a [`BusEvent`] for each bus reset, configuration and loss of the
//!    configuration. The choice of a setting of the interface, also of the one
//!    that it has, is a configuration. A halt of the keyboard's endpoint is a
//!    loss of the configuration: no report may go out during it. A request of the
//!    board to end a halt is a configuration when the keyboard has one, also when
//!    there was no halt: both ends begin with DATA0 again after it in either case.
//!    When the board did one of these before the firmware could write the report
//!    of an [`Output::Submit`], it does not write it: the event is the word on it.
//!    It gives [`BusEvent::Frames`] after each connection and as soon as it sees
//!    a change: an [`Outcome::Returned`] blames the board only while the bus ran.
//! 5. At [`Output::TakeBack`] it first makes the controller leave the buffer
//!    alone, and only then looks whether the board took the report. It answers
//!    with one [`Input::Report`], or with an [`Input::Fault`] when the controller
//!    does not leave the buffer within a millisecond, or with the event when one
//!    of rule 4 came in between. After any of these the buffer is free.
//! 6. After an [`Outcome::Returned`] the next report goes out in the data packet
//!    of the one that was taken back, DATA0 or DATA1: the board still waits for
//!    it, and acknowledges another one but drops it as a repetition. The USB
//!    library changes the packet with every report that it writes, so who takes
//!    one back has to change it back.
//! 7. It gives an [`Outcome::Returned`] only when no sign of a missing or broken
//!    acknowledgment came from the controller since the report was written, and
//!    else an [`Outcome::Unacknowledged`]. The controller of an RP2350 shows these
//!    signs only while the system clock is at least a tenth faster than the USB
//!    clock (erratum RP2350-E12).
//! 8. It gives an [`Outcome::Taken`] only when nothing but the board can have
//!    emptied the buffer: since the report was written, no event of rule 4 came
//!    and the firmware did not empty it itself.
//!
//! Then it sends what [`Injector::next_answer`] gives, one frame after the
//! other.

#![no_std]

mod injector;
mod outbox;
mod watch;

pub use injector::{
    BusEvent, Injector, Input, LAPSE_US, OFF_US, Outcome, Output, RELEASE_US, Start, WATCHDOG_US,
};
pub use watch::{HANG_US, LOOKS, MainLoop};
