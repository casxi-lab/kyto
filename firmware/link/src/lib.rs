//! The serial link between the bench host and the key injector: its commands,
//! its answers, and the frames that carry them. The firmware of the injector
//! and the bench tool use this same package, so that both ends agree.
//!
//! `docs/firmware/injector.md` says what each command does and when each
//! answer comes. This package only turns packets into frames and back.
//!
//! # Frames
//!
//! A packet is its kind (1 byte), a sequence number (2), the fields of its kind
//! and a CRC-16 (2) of all bytes before it. Numbers are little-endian. A frame
//! is a packet without its zeros, by consistent overhead byte stuffing (COBS),
//! and then one zero, so that a reader that starts in the middle or misses
//! bytes is in step again after the next zero.
//!
//! A frame that is read gives back exactly its bytes when its packet is written
//! again: there is one frame for each packet, and no field holds a value
//! without a meaning.

#![no_std]

mod codes;
mod frame;
mod packet;

pub use codes::{
    Cause, Chip, CommandKind, Faults, Frames, Product, Reason, Release, Reset, Usb, Why,
};
pub use frame::{FrameError, MAX_FRAME, Receiver, decode, encode};
pub use packet::{Answer, Command, Identity, KeyReport, Packet, Reply, State};

/// The version of the link that this package speaks. A new kind or value gives it
/// the next number, and so does a change of the form of a frame, of a field, or of
/// the byte or the meaning of a value: the two ends can be built from different
/// revisions, and drop a frame with a byte that they do not know. LINK-R04 in
/// `docs/firmware/requirements.md` says until when version 1 is still open to such
/// changes.
pub const VERSION: u8 = 1;

/// How often the host sends a `beat` while a session is open.
pub const BEAT_US: u64 = 250_000;
