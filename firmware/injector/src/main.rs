//! The image of the key injector, for the RP2350 of a Raspberry Pi Pico 2.
//!
//! `injector-logic` decides what happens and when, and `injector-chip` holds
//! what the library leaves out or gets wrong on this chip; both are tested on
//! the host. What is here connects them to the chip and to the library, and
//! only a chip can show that it works. On the host the program is empty, so
//! that the checks of the workspace can build it there.

#![cfg_attr(target_os = "none", no_std, no_main)]

#[cfg(target_os = "none")]
mod board;
#[cfg(target_os = "none")]
mod identity;
#[cfg(target_os = "none")]
mod image;
#[cfg(target_os = "none")]
mod keyboard;
#[cfg(target_os = "none")]
mod registers;
#[cfg(target_os = "none")]
mod serial;

#[cfg(not(target_os = "none"))]
fn main() {}
