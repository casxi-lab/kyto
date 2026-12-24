//! A program that writes the one-time programmable memory with the function of
//! the boot ROM. It is no part of the firmware and must never be written to a
//! board. The firmware step builds it in place of the injector's `main.rs` and
//! fails unless its checks refuse both this text and the image. It names a row
//! and the value 0, which sets no bit.

#![no_std]
#![no_main]

#[allow(dead_code, reason = "only the handlers of the faults are used")]
mod board;
mod registers;

#[cortex_m_rt::entry]
fn main() -> ! {
    if embassy_rp::otp::write_raw_word(0xc00, 0).is_err() {
        panic!();
    }
    loop {
        cortex_m::asm::wfe();
    }
}
