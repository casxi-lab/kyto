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
//!    comes. The limits are only looked at when an input comes.
//! 2. After [`Output::Connect`] and [`Output::Disconnect`] it reads the pull-up
//!    back from its register and gives [`Input::PullUp`]. It sets up the USB
//!    device at `Connect` and at no other time, and gives it up at
//!    `Disconnect`, so that nothing but an accepted `attach` turns the pull-up
//!    on.
//! 3. It answers [`Output::TakeBack`] with one [`Input::Report`]. After that, or
//!    after any other [`Input::Report`], and after a bus reset, the buffer of
//!    that report is free.
//! 4. It gives an [`Outcome::Returned`] only when the controller did not wait
//!    in vain for an acknowledgment since the report was written, and else an
//!    [`Outcome::Unacknowledged`].
//! 5. It gives an [`Outcome::Taken`] only when nothing but the board can have
//!    emptied the buffer: no bus reset, no new configuration, no halt set or
//!    ended, and no taking back came since the report was written.
//!
//! Then it sends what [`Injector::next_answer`] gives, one frame after the
//! other.

#![no_std]

mod injector;
mod outbox;

pub use injector::{
    BusEvent, Injector, Input, LAPSE_US, OFF_US, Outcome, Output, RELEASE_US, Start,
};
