//! UF2 files, which the boot ROM of a Raspberry Pi microcontroller takes over
//! USB and writes to the flash: blocks of 512 bytes with 256 bytes of the
//! image each (section 5.5.2 of the RP2350 datasheet).

/// The bytes of the image in each block.
const PAYLOAD: usize = 256;

/// The size of a block.
const BLOCK: usize = 512;

/// The two words at the start of a block and the one at its end.
const START: [u32; 2] = [0x0a32_4655, 0x9e5d_5157];
const END: u32 = 0x0ab1_6f30;

/// The one flag that is set: the block names the family of the chip.
const FAMILY_PRESENT: u32 = 0x0000_2000;

/// The blocks that write `image` at `address` on a chip of `family`. The rest
/// of the last block is zero.
pub fn write(image: &[u8], address: u32, family: u32) -> Vec<u8> {
    let count = image.len().div_ceil(PAYLOAD) as u32;
    let mut file = Vec::with_capacity(count as usize * BLOCK);
    let mut at = address;
    for (index, payload) in image.chunks(PAYLOAD).enumerate() {
        let start = file.len();
        for field in [
            START[0],
            START[1],
            FAMILY_PRESENT,
            at,
            PAYLOAD as u32,
            index as u32,
            count,
            family,
        ] {
            file.extend(field.to_le_bytes());
        }
        file.extend(payload);
        file.resize(start + BLOCK - 4, 0);
        file.extend(END.to_le_bytes());
        at += PAYLOAD as u32;
    }
    file
}

/// Takes a file of blocks apart again: where its bytes go, and the bytes, whole
/// blocks of them. Every block is of `family` and in its place, so that nothing
/// is missing, doubled or in another order.
pub fn read(file: &[u8], family: u32) -> Result<(u32, Vec<u8>), String> {
    if file.is_empty() || !file.len().is_multiple_of(BLOCK) {
        return Err("is not made of whole blocks".to_string());
    }
    let word = |block: &[u8], index: usize| {
        let at = index * 4;
        u32::from_le_bytes([block[at], block[at + 1], block[at + 2], block[at + 3]])
    };
    let address = word(file, 3);
    let count = (file.len() / BLOCK) as u32;
    let mut image = Vec::new();
    for (index, block) in file.chunks(BLOCK).enumerate() {
        let found: Vec<u32> = (0..8).chain([127]).map(|at| word(block, at)).collect();
        let expected = [
            START[0],
            START[1],
            FAMILY_PRESENT,
            address.wrapping_add(image.len() as u32),
            PAYLOAD as u32,
            index as u32,
            count,
            family,
            END,
        ];
        if found != expected {
            return Err(format!(
                "has a block {index} with the fields {found:x?} instead of {expected:x?}"
            ));
        }
        image.extend_from_slice(&block[32..32 + PAYLOAD]);
        if block[32 + PAYLOAD..BLOCK - 4].iter().any(|&byte| byte != 0) {
            return Err(format!("has a block {index} with bytes after its payload"));
        }
    }
    Ok((address, image))
}

#[cfg(test)]
mod tests {
    use super::*;

    const FAMILY: u32 = 0xe48b_ff59;

    fn image(length: usize) -> Vec<u8> {
        (0..length).map(|at| (at * 7 + 1) as u8).collect()
    }

    #[test]
    fn writes_the_fields_where_the_boot_rom_reads_them() {
        let file = write(&image(300), 0x1000_0000, FAMILY);
        assert_eq!(file.len(), 1024);
        assert_eq!(&file[..4], b"UF2\n");
        assert_eq!(
            file[4..32],
            [
                0x57, 0x51, 0x5d, 0x9e, // the second word at the start
                0x00, 0x20, 0x00, 0x00, // the flags
                0x00, 0x00, 0x00, 0x10, // the address
                0x00, 0x01, 0x00, 0x00, // the size of the payload
                0x00, 0x00, 0x00, 0x00, // the number of the block
                0x02, 0x00, 0x00, 0x00, // the number of blocks
                0x59, 0xff, 0x8b, 0xe4, // the family
            ]
        );
        assert_eq!(file[32..288], image(300)[..256]);
        assert_eq!(file[508..512], [0x30, 0x6f, 0xb1, 0x0a]);
        assert_eq!(file[512 + 12..512 + 16], [0x00, 0x01, 0x00, 0x10]);
        assert_eq!(file[512 + 20..512 + 24], [0x01, 0x00, 0x00, 0x00]);
        assert_eq!(file[512 + 32..512 + 32 + 44], image(300)[256..]);
    }

    #[test]
    fn gives_back_what_was_written() {
        for length in [1, 255, 256, 257, 1000] {
            let mut expected = image(length);
            let file = write(&expected, 0x1000_0000, FAMILY);
            expected.resize(length.next_multiple_of(PAYLOAD), 0);
            assert_eq!(read(&file, FAMILY), Ok((0x1000_0000, expected)));
        }
    }

    #[test]
    fn refuses_a_file_with_a_missing_a_doubled_or_a_changed_block() {
        let file = write(&image(1000), 0x1000_0000, FAMILY);
        assert!(read(&[], FAMILY).is_err());
        assert!(read(&file[..file.len() - 1], FAMILY).is_err());
        assert!(read(&file[..file.len() - BLOCK], FAMILY).is_err());
        assert!(read(&file, 0xe48b_ff56).is_err());
        let blocks: Vec<&[u8]> = file.chunks(BLOCK).collect();
        for order in [[0, 1, 1, 3], [1, 0, 2, 3], [0, 1, 3, 2]] {
            let other: Vec<u8> = order.iter().flat_map(|&at| blocks[at]).copied().collect();
            assert!(read(&other, FAMILY).is_err(), "{order:?}");
        }
        // Every byte outside the payload of a block counts.
        for at in (0..32).chain(288..512) {
            let mut other = file.clone();
            other[BLOCK + at] ^= 1;
            assert!(read(&other, FAMILY).is_err(), "byte {at}");
        }
    }
}
