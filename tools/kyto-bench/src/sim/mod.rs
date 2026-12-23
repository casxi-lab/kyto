//! Simulated devices: one of each class, all on one discrete-event world.
//!
//! A [`SimWorld`] holds the simulated time, the relay's contacts, the supply
//! that they feed, the board's console output, the staged TFTP generations
//! and the key reports that the board took. Nothing runs in the background
//! and nothing sleeps: a device call computes the world's state at the
//! current simulated time, and only the clock's waits, the console's opening
//! and receiving, the injector's waits for the board and for the end of a
//! hold, and the wait for a frame move the time on. The world is the bench
//! clock of its devices, so a run on them is deterministic.
//!
//! The injector and the capture device do not follow the supply: the
//! simulated board takes key reports and shows its display at any time,
//! unless a knob stops it.
//!
//! [`Knobs`] inject faults into each device; a knob changes what a device
//! does, never its interface. Every knob is off by default.
//!
//! For the tests alone, `ina228` simulates the USB bridge and the INA228
//! that the driver of the real supply meter reads, with knobs of its own.

mod capture;
mod console;
mod injector;
mod meter;
mod relay;
mod tftp;
mod world;

pub use capture::{CaptureKnobs, SimCapture, SimDisplay};
pub use console::{ConsoleKnobs, Files, Responder, Script, ScriptProvider, SimConsole, replay};
pub use injector::{InjectorKnobs, SimInjector};
pub use meter::{MeterKnobs, SimSupplyMeter};
pub use relay::{RelayKnobs, SimRelay};
pub use tftp::{SimTftp, TftpKnobs};
pub use world::{Knobs, ON_MICRO, SimWorld, SupplyKnobs};

#[cfg(test)]
pub mod ina228;
