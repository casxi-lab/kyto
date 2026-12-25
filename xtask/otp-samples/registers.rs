//! A program that writes a register of the controller of the one-time
//! programmable memory. It is no part of the firmware and must never be written
//! to a board. The firmware step builds it in place of the injector's `main.rs`
//! and fails unless its checks refuse both this text and the image. The register
//! holds what a later command would write, and no command follows.

#![no_std]
#![no_main]

#[allow(dead_code, reason = "only the handlers of the faults are used")]
mod board;
mod registers;

#[cortex_m_rt::entry]
fn main() -> ! {
    embassy_rp::pac::OTP.sbpi_wdata(0).write_value(0);
    loop {
        cortex_m::asm::wfe();
    }
}
