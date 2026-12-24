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
//! 4. It answers [`Output::TakeBack`] with one [`Input::Report`], or with an
//!    [`Input::Fault`] when the controller does not give the buffer back within
//!    a millisecond, or, when the board reset the bus, configured the keyboard
//!    or halted its endpoint in between, with the word on that. After any of
//!    these the buffer of that report is free. The choice of another setting of
//!    the interface counts as a configuration.
//! 5. After an [`Outcome::Returned`] the next report goes out in the data packet
//!    of the one that was taken back, DATA0 or DATA1: the board still waits for
//!    it, and acknowledges another one but drops it as a repetition. The USB
//!    library changes the packet with every report that it writes, so who takes
//!    one back has to change it back.
//! 6. It gives an [`Outcome::Returned`] only when no sign of a missing or broken
//!    acknowledgment came from the controller since the report was written, and
//!    else an [`Outcome::Unacknowledged`].
//! 7. It gives an [`Outcome::Taken`] only when nothing but the board can have
//!    emptied the buffer: no bus reset, no configuration, no halt set or ended,
//!    and no taking back came since the report was written.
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
