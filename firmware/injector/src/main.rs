//! The image of the key injector, for the RP2350 of a Raspberry Pi Pico 2.
//!
//! For now the image only starts the chip and feeds the watchdog, so that the
//! build of an image can be checked. It has no USB code and never touches the
//! USB port. The code for the chip is in `board` and `image`; on the host the
//! program is empty, so that the checks of the workspace can build it there.

#![cfg_attr(target_os = "none", no_std, no_main)]

#[cfg(target_os = "none")]
mod board;
#[cfg(target_os = "none")]
mod image;

#[cfg(not(target_os = "none"))]
fn main() {}
