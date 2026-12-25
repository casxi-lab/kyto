//! What the injector says about itself: its version, and the digest of the image
//! that is in flash.

use embassy_rp::pac;
use kyto_link::{Chip, Identity, Product};
use sha2_const_stable::Sha256;

/// The version of this package.
const VERSION: [u8; 3] = [
    number(env!("CARGO_PKG_VERSION_MAJOR")),
    number(env!("CARGO_PKG_VERSION_MINOR")),
    number(env!("CARGO_PKG_VERSION_PATCH")),
];

const fn number(text: &str) -> u8 {
    match u8::from_str_radix(text, 10) {
        Ok(number) => number,
        Err(_) => panic!("a part of the version does not fit in a byte"),
    }
}

/// Takes some milliseconds, for it reads the whole image.
pub fn identity() -> Identity {
    let image = image();
    Identity {
        link: kyto_link::VERSION,
        product: Product::KeyInjector,
        version: VERSION,
        chip: Chip::Rp2350,
        stepping: pac::SYSINFO.chip_id().read().revision(),
        length: image.len() as u32,
        image: Sha256::new().update(image).finalize(),
    }
}

/// The image as it is in flash, from its first byte to the end that the linker
/// script gives: what the UF2 file holds.
#[allow(unsafe_code, reason = "the image is no value of the program")]
fn image() -> &'static [u8] {
    unsafe extern "C" {
        /// The first byte of flash after the image (`memory.x`).
        static __flash_binary_end: u8;
    }
    const START: *const u8 = 0x1000_0000 as *const u8;
    let end = &raw const __flash_binary_end;
    // SAFETY: all of it is flash that is mapped, and nothing writes to flash
    // while the program runs.
    unsafe { core::slice::from_raw_parts(START, end.addr() - START.addr()) }
}
