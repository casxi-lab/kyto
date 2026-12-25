//! The registers of the chip, for the code in `injector-chip`, which is tested
//! without them.

use injector_chip::{Register, Registers};

/// The registers themselves.
pub struct Hardware;

#[allow(
    unsafe_code,
    reason = "one place that reads and writes by address, for the tests to replace"
)]
impl Registers for Hardware {
    fn read(&self, register: Register) -> u32 {
        // SAFETY: the address is that of a register, which any code may read
        // at any time.
        unsafe { pointer(register).read_volatile() }
    }

    fn write(&self, register: Register, value: u32) {
        // SAFETY: as above, and no register here lets the hardware write to the
        // memory of the program.
        unsafe { pointer(register).write_volatile(value) }
    }

    fn wait(&self, cycles: u32) {
        cortex_m::asm::delay(cycles);
    }
}

fn pointer(register: Register) -> *mut u32 {
    core::ptr::with_exposed_provenance_mut(register.address())
}
