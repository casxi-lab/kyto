//! The program that the linker wrote for a chip: a small reader of 32-bit
//! little-endian ELF files for Arm, and the flat image that they load.
//!
//! The reader takes what an image needs, the loadable segments, the symbols and
//! where the code is, and refuses a file that is cut off or of another kind.

use std::ops::Range;

/// The kind of segment that is loaded.
const PT_LOAD: u32 = 1;

/// The kind of section that holds the symbols.
const SHT_SYMTAB: u32 = 2;

/// The flag of a section that holds instructions.
const SHF_EXECINSTR: u32 = 4;

/// Bytes that lie at one address in flash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Segment {
    pub address: u32,
    pub bytes: Vec<u8>,
}

/// What an image is made of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Elf {
    /// The segments that hold bytes, at the addresses where they are stored,
    /// which for initialized data is not where the program reads them.
    pub segments: Vec<Segment>,
    /// The symbols that have a name, with their values.
    pub symbols: Vec<(String, u32)>,
    /// The sections that hold instructions, at the addresses where they run.
    executable: Vec<Range<u32>>,
}

impl Elf {
    /// Reads `file`.
    pub fn parse(file: &[u8]) -> Result<Elf, String> {
        if bytes(file, 0, 7)? != [0x7f, b'E', b'L', b'F', 1, 1, 1] {
            return Err("is not a 32-bit little-endian ELF file".to_string());
        }
        // An executable (2) for Arm (40).
        if (half(file, 16)?, half(file, 18)?) != (2, 40) {
            return Err("is not an executable for Arm".to_string());
        }
        let mut segments = Vec::new();
        for header in table(file, word(file, 28)?, half(file, 42)?, half(file, 44)?)? {
            let size = word(header, 16)?;
            if word(header, 0)? == PT_LOAD && size > 0 {
                segments.push(Segment {
                    address: word(header, 12)?,
                    bytes: bytes(file, word(header, 4)?, size)?.to_vec(),
                });
            }
        }
        let sections = table(file, word(file, 32)?, half(file, 46)?, half(file, 48)?)?;
        let content = |header: &[u8]| bytes(file, word(header, 16)?, word(header, 20)?);
        let mut symbols = Vec::new();
        let mut executable = Vec::new();
        for header in &sections {
            if word(header, 8)? & SHF_EXECINSTR != 0 {
                let start = word(header, 12)?;
                executable.push(start..start.saturating_add(word(header, 20)?));
            }
            if word(header, 4)? != SHT_SYMTAB {
                continue;
            }
            let names = sections
                .get(word(header, 24)? as usize)
                .ok_or("has symbols without names")?;
            let names = content(names)?;
            for symbol in content(header)?.as_chunks::<16>().0 {
                let name = names
                    .get(word(symbol, 0)? as usize..)
                    .and_then(|rest| rest.split(|&byte| byte == 0).next())
                    .ok_or("has a symbol whose name lies outside the names")?;
                if !name.is_empty() {
                    let name = String::from_utf8_lossy(name).into_owned();
                    symbols.push((name, word(symbol, 4)?));
                }
            }
        }
        Ok(Elf {
            segments,
            symbols,
            executable,
        })
    }

    /// Where the program holds Thumb instructions. The compiler and the assembler
    /// leave a symbol where such code begins, `$t`, and one where something else
    /// does: `$d` for data, such as the constants between two functions, and `$a`
    /// for other instructions, each perhaps with more after a dot ("ELF for the
    /// Arm Architecture", mapping symbols). Without them nothing counts as code.
    pub fn code(&self) -> Vec<Range<u32>> {
        let mut marks: Vec<(u32, bool)> = Vec::new();
        for (name, address) in &self.symbols {
            let kind = name.split('.').next().unwrap_or(name);
            if ["$t", "$d", "$a"].contains(&kind) {
                marks.push((*address, kind != "$t"));
            }
        }
        // Of several at one address the code comes first, and gets nothing.
        marks.sort_unstable();
        let mut code = Vec::new();
        for (index, &(start, ends_code)) in marks.iter().enumerate() {
            let mut sections = self.executable.iter();
            let section = sections.find(|section| section.contains(&start));
            if let (false, Some(section)) = (ends_code, section) {
                let next = marks.get(index + 1).map_or(u32::MAX, |next| next.0);
                code.push(start..next.min(section.end));
            }
        }
        code
    }

    /// The value of the symbol `name`, which must be there once.
    pub fn symbol(&self, name: &str) -> Result<u32, String> {
        let mut values = self.symbols.iter().filter(|(symbol, _)| symbol == name);
        match (values.next(), values.next()) {
            (Some((_, value)), None) => Ok(*value),
            (None, _) => Err(format!("has no symbol `{name}`")),
            _ => Err(format!("has the symbol `{name}` more than once")),
        }
    }

    /// The flat image: the bytes of `flash` from its start to `end`, with
    /// zeros where no segment lies. Every segment lies in `flash`, none
    /// overlaps another, the first starts where the flash does, and `end` is
    /// the end of the last one, rounded up to `align`.
    pub fn flat(&self, flash: Range<u32>, end: u32, align: u32) -> Result<Vec<u8>, String> {
        let mut segments: Vec<&Segment> = self.segments.iter().collect();
        segments.sort_by_key(|segment| segment.address);
        let mut image = Vec::new();
        for segment in segments {
            let at = u64::from(segment.address);
            if at < u64::from(flash.start) || at + segment.bytes.len() as u64 > u64::from(flash.end)
            {
                return Err(format!("has a segment outside the flash, at {at:#010x}"));
            }
            let offset = (segment.address - flash.start) as usize;
            if image.is_empty() && offset != 0 {
                return Err(format!(
                    "has nothing at the start of the flash; its first segment is at {at:#010x}"
                ));
            }
            if offset < image.len() {
                return Err(format!("has segments that overlap, at {at:#010x}"));
            }
            image.resize(offset, 0);
            image.extend_from_slice(&segment.bytes);
        }
        if image.is_empty() {
            return Err("holds nothing to load".to_string());
        }
        image.resize(image.len().next_multiple_of(align as usize), 0);
        let last = u64::from(flash.start) + image.len() as u64;
        if last != u64::from(end) {
            return Err(format!(
                "ends at {last:#010x}, but the linker script puts the end at {end:#010x}"
            ));
        }
        Ok(image)
    }
}

/// `length` bytes of `file` from `offset`.
fn bytes(file: &[u8], offset: u32, length: u32) -> Result<&[u8], String> {
    let start = offset as usize;
    file.get(start..start + length as usize)
        .ok_or_else(|| "is cut off".to_string())
}

fn half(file: &[u8], offset: u32) -> Result<u16, String> {
    let field = bytes(file, offset, 2)?;
    Ok(u16::from_le_bytes([field[0], field[1]]))
}

fn word(file: &[u8], offset: u32) -> Result<u32, String> {
    let field = bytes(file, offset, 4)?;
    Ok(u32::from_le_bytes([field[0], field[1], field[2], field[3]]))
}

/// The `count` entries of `size` bytes of the table at `offset`.
fn table(file: &[u8], offset: u32, size: u16, count: u16) -> Result<Vec<&[u8]>, String> {
    let mut entries = Vec::new();
    for index in 0..u32::from(count) {
        let offset = offset
            .checked_add(index * u32::from(size))
            .ok_or("is cut off")?;
        entries.push(bytes(file, offset, size.into())?);
    }
    Ok(entries)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    const FLASH: Range<u32> = 0x1000_0000..0x1000_1000;

    /// An executable of `segments` whose symbol table holds `symbols`.
    pub fn write(segments: &[(u32, &[u8])], symbols: &[(&str, u32)]) -> Vec<u8> {
        write_with_code(segments, symbols, 0..0)
    }

    /// One whose section at the addresses `code` holds instructions.
    pub fn write_with_code(
        segments: &[(u32, &[u8])],
        symbols: &[(&str, u32)],
        code: Range<u32>,
    ) -> Vec<u8> {
        let mut names = vec![0];
        let mut entries = vec![0; 16];
        for (name, value) in symbols {
            entries.extend((names.len() as u32).to_le_bytes());
            entries.extend(value.to_le_bytes());
            entries.extend([0; 8]);
            names.extend(name.as_bytes());
            names.push(0);
        }
        let programs = 52u32;
        let sections = programs + 32 * segments.len() as u32;
        let mut data = sections + 40 * 4;
        let mut file = vec![0x7f, b'E', b'L', b'F', 1, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        file.extend([2, 0, 40, 0]);
        for field in [1, 0, programs, sections, 0] {
            file.extend(u32::to_le_bytes(field));
        }
        for field in [52, 32, segments.len() as u16, 40, 4, 0] {
            file.extend(u16::to_le_bytes(field));
        }
        let mut tail: Vec<u8> = Vec::new();
        for (address, bytes) in segments {
            let size = bytes.len() as u32;
            // Stored at `address`, but read from the RAM.
            for field in [PT_LOAD, data, 0x2000_0000, *address, size, size, 5, 4] {
                file.extend(u32::to_le_bytes(field));
            }
            tail.extend(*bytes);
            data += size;
        }
        for (kind, link, bytes) in [
            (0, 0, &[][..]),
            (SHT_SYMTAB, 2, &entries[..]),
            (3, 0, &names[..]),
        ] {
            let size = bytes.len() as u32;
            for field in [0, kind, 0, 0, data, size, link, 0, 1, 0] {
                file.extend(u32::to_le_bytes(field));
            }
            tail.extend(bytes);
            data += size;
        }
        // Its bytes are those of a segment.
        let flags = 2 | SHF_EXECINSTR;
        for field in [
            0,
            1,
            flags,
            code.start,
            0,
            code.end - code.start,
            0,
            0,
            4,
            0,
        ] {
            file.extend(u32::to_le_bytes(field));
        }
        file.extend(tail);
        file
    }

    #[test]
    fn makes_the_flat_image_with_zeros_in_the_gaps() {
        let file = write(
            &[(0x1000_0008, &[5, 6]), (0x1000_0000, &[1, 2, 3])],
            &[("end", 0x1000_000c), ("other", 7)],
        );
        let elf = Elf::parse(&file).unwrap();
        assert_eq!(elf.symbol("end"), Ok(0x1000_000c));
        assert_eq!(elf.symbol("other"), Ok(7));
        assert_eq!(
            elf.flat(FLASH, 0x1000_000c, 4),
            Ok(vec![1, 2, 3, 0, 0, 0, 0, 0, 5, 6, 0, 0])
        );
    }

    #[test]
    fn code_reaches_from_its_mark_to_the_next_one_or_to_the_end_of_its_section() {
        let code = |symbols: &[(&str, u32)]| {
            let file = write_with_code(&[], symbols, 0x1000_0100..0x1000_0200);
            let code = Elf::parse(&file).unwrap().code();
            let ends = code.iter().map(|range| (range.start, range.end));
            ends.collect::<Vec<_>>()
        };
        // In any order, and with what the assembler puts after a dot.
        let marks = [
            ("$d.1", 0x1000_0110),
            ("$t", 0x1000_0100),
            ("$t.12", 0x1000_0118),
            ("$a", 0x1000_0120),
            ("main", 0x1000_0104),
            ("$t", 0x1000_01f0),
            // The constants after the code.
            ("$d", 0x1000_0200),
        ];
        let expected = [
            (0x1000_0100, 0x1000_0110),
            (0x1000_0118, 0x1000_0120),
            (0x1000_01f0, 0x1000_0200),
        ];
        assert_eq!(code(&marks), expected);
        assert_eq!(code(&[("$t", 0x1000_01fc)]), [(0x1000_01fc, 0x1000_0200)]);
        // Outside a section with instructions, and none without a mark.
        assert_eq!(code(&[("$t", 0x1000_0200)]), []);
        assert_eq!(code(&[("$t", 0x1000_00fc), ("main", 0x1000_0100)]), []);
        // Of two at one address, one is wrong or for nothing: it counts as data.
        for marks in [["$d", "$t"], ["$t", "$d"]] {
            let marks = marks.map(|mark| (mark, 0x1000_0100));
            assert_eq!(code(&marks), [(0x1000_0100, 0x1000_0100)]);
        }
    }

    #[test]
    fn refuses_segments_that_are_not_one_image() {
        let flat = |segments: &[(u32, &[u8])], end| {
            Elf::parse(&write(segments, &[]))
                .unwrap()
                .flat(FLASH, end, 4)
                .expect_err("the image is wrong")
        };
        let four = &[1, 2, 3, 4][..];
        for (segments, end, problem) in [
            (vec![(0x0fff_fffc, four)], 0x1000_0000, "outside the flash"),
            (vec![(0x1000_0ffe, four)], 0x1000_1004, "outside the flash"),
            (vec![(0xffff_fffe, four)], 0x1000_0004, "outside the flash"),
            (
                vec![(0x1000_0004, four)],
                0x1000_0008,
                "nothing at the start",
            ),
            (
                vec![(0x1000_0000, four), (0x1000_0002, four)],
                0x1000_0008,
                "overlap",
            ),
            (vec![], 0x1000_0000, "holds nothing to load"),
            (vec![(0x1000_0000, four)], 0x1000_0008, "puts the end at"),
        ] {
            let found = flat(&segments, end);
            assert!(found.contains(problem), "{found}");
        }
    }

    #[test]
    fn refuses_a_symbol_that_is_not_there_once() {
        let file = write(&[], &[("end", 1), ("end", 2)]);
        let elf = Elf::parse(&file).unwrap();
        assert!(elf.symbol("end").unwrap_err().contains("more than once"));
        assert!(elf.symbol("start").unwrap_err().contains("has no symbol"));
    }

    #[test]
    fn refuses_other_files_and_every_cut() {
        assert!(Elf::parse(b"").is_err());
        let file = write(&[(0x1000_0000, &[1, 2, 3, 4])], &[("end", 0x1000_0004)]);
        for length in 0..file.len() {
            assert!(Elf::parse(&file[..length]).is_err(), "{length} bytes");
        }
        // A file of 64 bits, one of big endian, a library and one for x86.
        for (offset, value) in [(4, 2), (5, 2), (16, 3), (18, 3)] {
            let mut other = file.clone();
            other[offset] = value;
            assert!(Elf::parse(&other).is_err(), "byte {offset}");
        }
    }
}
