//! Traces that code leaves in an image of the RP2350 when it writes the one-time
//! programmable memory.
//!
//! There are two ways to write it: a function of the boot ROM, which a program
//! finds by a code of two letters, and the registers of its controller. A
//! compiler puts such a constant into an instruction, `movw` for the lower and
//! `movt` for the upper half of a register, or into a word that the program
//! loads. So the image is searched for both, at every place where they can
//! stand. A word is looked for everywhere but in code, as far as the program says
//! where that is, because the second half of an instruction can look like one: so
//! does that of `ldrb.w r4, [r0, #0x12]` like the registers. What looks like a
//! trace may still be something else.
//!
//! The names in the symbols of the program are looked at too, where they are left.
//!
//! No trace is found when the program puts the constant together at run time,
//! reaches the registers from another address, or holds its code in another form.
//! The check finds a slip, and does not show that an image cannot write this
//! memory.

use std::ops::Range;

/// The codes of the functions of the boot ROM that can write the memory
/// (section 5.4.8 of the datasheet), each with its name. The last two write it
/// only on a chip with secure boot.
const FUNCTIONS: [(&[u8; 2], &str); 3] = [
    (b"OA", "otp_access"),
    (b"EB", "explicit_buy"),
    (b"CI", "chain_image"),
];

/// The functions of the library that write it (`embassy-rp` 0.10.0, `src/otp.rs`,
/// lines 90 to 142).
const LIBRARY: [&str; 2] = ["write_raw_word", "write_ecc_word"];

/// The upper half of the addresses of the controller's registers, with their
/// aliases for changing single bits (section 13.9): 0x40120000 to 0x4012ffff.
/// The memory itself is read elsewhere, from 0x40130000.
const REGISTERS: u16 = 0x4012;

/// The two halfwords of a `movw` that loads `value`, without the register. The
/// one of a `movt` has bit 7 of the first set as well.
fn movw(value: u16) -> [u16; 2] {
    [
        0xf240 | value >> 12 | (value >> 11 & 1) << 10,
        (value >> 8 & 7) << 12 | value & 0xff,
    ]
}

/// Whether `pair` is the instruction `wanted` for any register.
fn is(pair: &[u16], wanted: [u16; 2]) -> bool {
    pair[0] == wanted[0] && pair[1] & 0xf0ff == wanted[1]
}

/// The names among these symbols of a program that name a function that writes
/// the memory. The compiler leaves out the name of a function that it puts into
/// its caller, so that none is there says little.
pub fn names<'a>(symbols: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let writes = |symbol: &str| {
        let mut functions = FUNCTIONS.iter().map(|(_, name)| *name).chain(LIBRARY);
        functions.any(|function| symbol.contains(function))
    };
    symbols
        .into_iter()
        .filter(|symbol| writes(symbol))
        .map(|symbol| format!("the symbol `{symbol}`"))
        .collect()
}

/// The traces in `image`, which starts at the address `start` and holds
/// instructions at the addresses `code`.
pub fn find(image: &[u8], start: u32, code: &[Range<u32>]) -> Vec<String> {
    let halves: Vec<u16> = image
        .chunks(2)
        .map(|bytes| u16::from_le_bytes([bytes[0], bytes.get(1).copied().unwrap_or(0)]))
        .collect();
    let [first, second] = movw(REGISTERS);
    let movt = [first | 1 << 7, second];
    let mut traces = Vec::new();
    for (index, pair) in halves.windows(2).enumerate() {
        let address = start + 2 * index as u32;
        let is_word = index % 2 == 0 && !code.iter().any(|range| range.contains(&address));
        let mut trace = |what: String| traces.push(format!("{address:#010x}: {what}"));
        for (code, name) in FUNCTIONS {
            let code = u16::from_le_bytes(*code);
            if is(pair, movw(code)) || (is_word && pair == [code, 0]) {
                trace(format!("the code of the boot ROM's `{name}`"));
            }
        }
        if is(pair, movt) || (is_word && pair[1] == REGISTERS) {
            trace("an address of the registers of the one-time programmable memory".to_string());
        }
    }
    traces
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An image of these halfwords.
    fn image(halves: &[u16]) -> Vec<u8> {
        halves.iter().flat_map(|half| half.to_le_bytes()).collect()
    }

    fn found(halves: &[u16]) -> Vec<String> {
        find(&image(halves), 0x1000_0000, &[])
    }

    #[test]
    fn a_constant_in_an_instruction_is_found_for_every_register() {
        // movw r0, #0x414f as an assembler writes it.
        assert_eq!(movw(0x414f), [0xf244, 0x104f]);
        // movw r3, #0x4800, whose bit 11 lies in the first halfword.
        assert_eq!(movw(0x4800), [0xf644, 0x0000]);
        for register in 0..15 {
            for (first, second, what) in [
                (0xf244, 0x104f, "otp_access"),
                (0xf244, 0x2045, "explicit_buy"),
                (0xf644, 0x1043, "chain_image"),
                (0xf2c4, 0x0012, "registers"),
            ] {
                let traces = found(&[0xbf00, first, second | register << 8, 0xbf00]);
                assert_eq!(traces.len(), 1, "{traces:?}");
                assert!(traces[0].starts_with("0x10000002: "), "{traces:?}");
                assert!(traces[0].contains(what), "{traces:?}");
            }
        }
        // The lower half of an address, another upper half, another code.
        for (first, second) in [(0xf244, 0x0012), (0xf2c4, 0x0013), (0xf244, 0x104e)] {
            assert_eq!(found(&[first, second]), [""; 0]);
        }
    }

    #[test]
    fn a_constant_in_a_word_is_found() {
        for (word, traces) in [
            ([0x414f, 0], 1),
            ([0x4245, 0], 1),
            ([0x4943, 0], 1),
            ([0x0000, 0x4012], 1),
            ([0xf02c, 0x4012], 1),
            // An addition in code, the memory where it is read, other registers.
            ([0x414f, 0xbf00], 0),
            ([0x0000, 0x4013], 0),
            ([0x0000, 0x4011], 0),
        ] {
            assert_eq!(
                found(&[&[0xbf00, 0xbf00][..], &word].concat()).len(),
                traces,
                "{word:x?}"
            );
        }
        // No word stands across two others.
        for halves in [[0xbf00, 0x414f, 0, 0xbf00], [0xbf00, 0, 0x4012, 0xbf00]] {
            assert_eq!(found(&halves), [""; 0], "{halves:x?}");
        }
    }

    #[test]
    fn what_looks_like_a_word_in_code_is_none() {
        let halves = [
            // ldrb.w r4, [r0, #0x12] and movw r0, #0x412.
            [0xf890, 0x4012],
            [0xf240, 0x4012],
            // adcs r7, r1 and movs r0, r0.
            [0x414f, 0x0000],
            // The code of a function and the address of a register, each loaded
            // by an instruction: movw r0, #0x414f and movt r0, #0x4012.
            [0xf244, 0x104f],
            [0xf2c4, 0x0012],
        ]
        .concat();
        let start = 0x1000_0000;
        let find = |code: &[(u32, u32)]| {
            let code: Vec<_> = code
                .iter()
                .map(|(from, to)| start + from..start + to)
                .collect();
            let traces = find(&image(&halves), start, &code);
            let addresses = traces.iter().map(|trace| trace[..10].to_string());
            addresses.collect::<Vec<_>>()
        };
        let instructions = ["0x1000000c", "0x10000010"];
        assert_eq!(find(&[(0, 20)]), instructions);
        // What the program does not say to be code is searched for words too.
        assert_eq!(
            find(&[(0, 4), (8, 20)]),
            [&["0x10000004"][..], &instructions].concat()
        );
        assert_eq!(
            find(&[]),
            [
                &["0x10000000", "0x10000004", "0x10000008"][..],
                &instructions
            ]
            .concat()
        );
    }

    #[test]
    fn the_name_of_a_function_that_writes_is_found() {
        // As the compiler writes a path into a symbol, and as it is.
        for name in [
            "_ZN10embassy_rp3otp14write_raw_word17h0123456789abcdefE",
            "_RNvNtCs1234_10embassy_rp3otp14write_ecc_word",
            "otp_access",
            "_ZN10embassy_rp8rom_data12explicit_buy17h0123456789abcdefE",
            "_ZN10embassy_rp8rom_data11chain_image17h0123456789abcdefE",
        ] {
            assert_eq!(names(["main", name]), [format!("the symbol `{name}`")]);
        }
        let reads = "_ZN10embassy_rp3otp13read_raw_word17h0123456789abcdefE";
        assert_eq!(names(["main", reads]), [""; 0]);
    }

    #[test]
    fn an_image_that_ends_in_the_middle_of_a_word_is_read_to_its_end() {
        assert_eq!(find(&[0x4f, 0x41, 0], 0, &[]).len(), 1);
        assert_eq!(find(&[0x4f], 0, &[]), [""; 0]);
        assert_eq!(find(&[], 0, &[]), [""; 0]);
    }
}
