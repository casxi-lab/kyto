//! Fuzz tests of the frames that come from a serial line. A fixed number of
//! cases, from a fixed seed, so that every run makes the same ones; a case that
//! fails is named by its index.
//!
//! Most cases start from a frame that is right and change its packet: a field,
//! its length, its kind. Then they write the CRC and the stuffing again, so
//! that the change reaches the code that reads the fields. The others change
//! the bytes of the line, or make them up.

mod common;

use std::collections::BTreeSet;

use common::{answers, commands};
use kyto_link::{Answer, Command, FrameError, MAX_FRAME, Packet, Receiver, encode};

const SEED: u64 = 0x6b79_746f_2d6c_696e;

/// The number of cases, half of them for each direction.
const CASES: u64 = 1_000_000;

/// A SplitMix64 generator.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ z >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ z >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ z >> 31
    }

    fn below(&mut self, end: usize) -> usize {
        (self.next() % end as u64) as usize
    }

    /// A byte that often is a small number, a zero or a mark of the stuffing.
    fn byte(&mut self) -> u8 {
        match self.below(4) {
            0 => 0,
            1 => self.below(16) as u8,
            2 => 0xff - self.below(4) as u8,
            _ => self.next() as u8,
        }
    }
}

fn crc(bytes: &[u8]) -> [u8; 2] {
    let mut crc = 0xffff_u16;
    for &byte in bytes {
        crc ^= u16::from(byte) << 8;
        for _ in 0..8 {
            crc = crc << 1 ^ if crc & 0x8000 != 0 { 0x1021 } else { 0 };
        }
    }
    crc.to_le_bytes()
}

/// The packet in a frame that is right, without its CRC.
fn packet_of(line: &[u8]) -> Vec<u8> {
    let mut packet = Vec::new();
    let mut mark = 0;
    while line[mark] != 0 {
        let next = mark + usize::from(line[mark]);
        packet.extend(&line[mark + 1..next]);
        packet.push(0);
        mark = next;
    }
    // The last zero is the end of the frame.
    packet.truncate(packet.len() - 3);
    packet
}

/// The line for `packet`, of any length that a mark can hold.
fn line_of(packet: &[u8], crc: [u8; 2], line: &mut Vec<u8>) {
    let mark = line.len();
    line.push(0);
    line.extend(packet);
    line.extend(crc);
    let end = line.len();
    let mut last = mark;
    for at in mark + 1..end {
        if line[at] == 0 {
            line[last] = (at - last) as u8;
            last = at;
        }
    }
    line[last] = (end - last) as u8;
    line.push(0);
}

/// One case: the bytes of a line. Whether its last frame has to be read,
/// whatever comes before it.
fn case(rng: &mut Rng, packets: &[Vec<u8>], line: &mut Vec<u8>) -> bool {
    line.clear();
    let mut packet = packets[rng.below(packets.len())].clone();
    let way = rng.below(8);
    match way {
        // Any bytes.
        0 => {
            let length = rng.below(2 * MAX_FRAME);
            line.extend((0..length).map(|_| rng.byte()));
            line.push(0);
            return false;
        }
        // The line of a right frame, changed or cut, before another one.
        1 | 2 => {
            line_of(&packet, crc(&packet), line);
            let at = rng.below(line.len());
            if way == 1 {
                line[at] = rng.byte();
            } else {
                line.drain(..at);
            }
            line_of(&packet, crc(&packet), line);
            // The changed byte can be the zero between the two.
            return way == 2;
        }
        // Another kind or another length.
        3 => packet[0] = rng.byte(),
        4 => packet.truncate(rng.below(packet.len() + 1)),
        5 => {
            let more = 1 + rng.below(MAX_FRAME - packet.len());
            packet.extend((0..more).map(|_| rng.byte()));
        }
        // Other fields.
        _ => {
            for _ in 0..rng.below(4) {
                let at = rng.below(packet.len());
                packet[at] = rng.byte();
            }
        }
    }
    line_of(&packet, crc(&packet), line);
    false
}

/// What a line gives: every packet writes the bytes again that it was read
/// from. Gives the kinds and the errors, and whether the last frame was right.
fn read<P: Packet>(
    line: &[u8],
    seen: &mut BTreeSet<u8>,
    errors: &mut BTreeSet<FrameError>,
) -> bool {
    let mut receiver = Receiver::new();
    let mut start = 0;
    let mut right = false;
    for (at, &byte) in line.iter().enumerate() {
        match receiver.push::<P>(byte) {
            Some(Ok((sequence, packet))) => {
                let mut frame = [0; MAX_FRAME];
                assert_eq!(encode(sequence, &packet, &mut frame), &line[start..=at]);
                seen.insert(packet_of(&line[start..=at])[0]);
                right = true;
            }
            Some(Err(error)) => {
                errors.insert(error);
                right = false;
            }
            None => {}
        }
        if byte == 0 {
            start = at + 1;
        }
    }
    right
}

fn fuzz<P: Packet>(packets: &[P], cases: u64) {
    let mut frame = [0; MAX_FRAME];
    let packets: Vec<Vec<u8>> = packets
        .iter()
        .map(|packet| packet_of(encode(0x0100, packet, &mut frame)))
        .collect();
    let (mut seen, mut errors) = (BTreeSet::new(), BTreeSet::new());
    let mut line = Vec::new();
    for index in 0..cases {
        let mut rng = Rng(SEED ^ index.wrapping_mul(0x2545_f491_4f6c_dd1d));
        let last = case(&mut rng, &packets, &mut line);
        let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let right = read::<P>(&line, &mut seen, &mut errors);
            assert!(right || !last, "the frame after a cut one");
        }));
        assert!(failed.is_ok(), "case {index}: {line:02x?}");
    }
    // The cases reached every kind and every reason to drop a frame.
    let kinds: BTreeSet<u8> = packets.iter().map(|packet| packet[0]).collect();
    assert_eq!(seen, kinds);
    let mut all = BTreeSet::from([
        FrameError::TooLong,
        FrameError::Stuffing,
        FrameError::TooShort,
        FrameError::Crc,
        FrameError::Kind,
        FrameError::Length,
    ]);
    // No field of a command is wrong for the package: the injector refuses a
    // session or keys that it cannot take, and says so.
    if kinds.contains(&0x81) {
        all.insert(FrameError::Field);
    }
    assert_eq!(errors, all);
}

#[test]
fn no_line_breaks_the_reader_of_commands() {
    fuzz::<Command>(&commands(), CASES / 2);
}

#[test]
fn no_line_breaks_the_reader_of_answers() {
    fuzz::<Answer>(&answers(), CASES / 2);
}
