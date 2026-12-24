//! The link to the key injector as the bench tool sees it: the tool takes the
//! packets from the same package as the firmware, and reads and writes the same
//! example frames. The driver that uses them does not exist yet.

use std::collections::BTreeSet;

use kyto_link::{Answer, Command, MAX_FRAME, Packet, Receiver, encode};

/// The example frames of the package.
const FRAMES: &str = include_str!("../../../firmware/link/tests/frames.txt");

/// Reads the frame of a line of [`FRAMES`] and writes it again; gives the kind
/// of its packet.
fn round_trip<P: Packet>(hex: &str) -> u8 {
    let line: Vec<u8> = (0..hex.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).expect("hexadecimal"))
        .collect();
    let mut receiver = Receiver::new();
    let mut read: Vec<_> = line
        .iter()
        .filter_map(|&byte| receiver.push::<P>(byte))
        .collect();
    assert_eq!(read.len(), 1, "{hex}");
    let (sequence, packet) = read.remove(0).expect("the frame is right");
    assert_eq!(encode(sequence, &packet, &mut [0; MAX_FRAME]), line);
    // No frame of the examples has a zero as its kind, so it follows the mark.
    line[1]
}

#[test]
fn the_injector_link_reads_the_example_frames() {
    let kinds: BTreeSet<u8> = FRAMES
        .lines()
        .filter(|line| !line.starts_with('#'))
        .map(|line| match line.split_once(' ') {
            Some(("command", frame)) => round_trip::<Command>(frame),
            Some(("answer", frame)) => round_trip::<Answer>(frame),
            _ => panic!("{line}"),
        })
        .collect();
    let every: BTreeSet<u8> = (0x01..=0x07).chain(0x81..=0x87).collect();
    assert_eq!(kinds, every);
}
