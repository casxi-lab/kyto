//! The frames against the description of the link in
//! `docs/firmware/injector.md`, by examples.

mod common;

use common::{answers, commands};
use kyto_link::{
    Answer, Cause, Chip, Command, CommandKind, Faults, FrameError, Frames, KeyReport, MAX_FRAME,
    Packet, Product, Reason, Receiver, Release, Reply, Reset, Usb, VERSION, Why, decode, encode,
};

/// Example frames, which the bench tool reads too.
const FRAMES: &str = include_str!("frames.txt");

fn frame<P: Packet>(sequence: u16, packet: &P) -> Vec<u8> {
    encode(sequence, packet, &mut [0; MAX_FRAME]).to_vec()
}

fn read<P: Packet>(line: &[u8]) -> Vec<Result<(u16, P), FrameError>> {
    let mut receiver = Receiver::new();
    line.iter()
        .filter_map(|&byte| receiver.push(byte))
        .collect()
}

/// The CRC-16/IBM-3740 of `bytes`, by another way than the package: division
/// of the whole message, bit by bit.
fn crc(bytes: &[u8]) -> [u8; 2] {
    let mut rest: u32 = 0;
    let start = [
        0x84cf_u16.to_be_bytes().to_vec(),
        bytes.to_vec(),
        vec![0, 0],
    ]
    .concat();
    for byte in start {
        for bit in (0..8).rev() {
            rest = rest << 1 | u32::from(byte >> bit & 1);
            if rest & 0x1_0000 != 0 {
                rest ^= 0x1_1021;
            }
        }
    }
    (rest as u16).to_le_bytes()
}

/// A frame of `packet`, of any bytes, with its CRC.
fn stuffed(packet: &[u8]) -> Vec<u8> {
    let packet = [packet, &crc(packet)].concat();
    let mut frame = Vec::new();
    for part in packet.split(|&byte| byte == 0) {
        frame.push(part.len() as u8 + 1);
        frame.extend(part);
    }
    frame.push(0);
    frame
}

#[test]
fn a_keys_command_has_the_bytes_that_the_description_gives() {
    let keys = Command::Keys {
        session: 0x1234_5678,
        within_ms: 100,
        report: KeyReport {
            modifiers: 0b10,
            keys: [0x04, 0x1e, 0, 0, 0, 0],
        },
    };
    let packet = [
        0x05, // the kind
        0x07, 0x00, // the sequence number
        0x78, 0x56, 0x34, 0x12, // the session
        0x64, 0x00, // the time in milliseconds
        0x02, // the modifiers
        0x04, 0x1e, 0x00, 0x00, 0x00, 0x00, // the keys
    ];
    assert_eq!(frame(7, &keys), stuffed(&packet));
}

#[test]
fn the_crc_is_the_one_of_its_name() {
    // The check value of CRC-16/IBM-3740 in the catalogue of its parameters.
    assert_eq!(crc(b"123456789"), 0x29b1_u16.to_le_bytes());
}

#[test]
fn every_packet_comes_back_from_its_frame() {
    for (at, command) in commands().into_iter().enumerate() {
        let line = frame(at as u16, &command);
        assert_eq!(read(&line), [Ok((at as u16, command))]);
    }
    for (at, answer) in answers().into_iter().enumerate() {
        let line = frame(0xfff0 + at as u16, &answer);
        assert_eq!(read(&line), [Ok((0xfff0 + at as u16, answer))]);
    }
}

#[test]
fn a_frame_ends_with_its_only_zero_and_fits() {
    assert_eq!(MAX_FRAME, 160);
    let commands = commands().into_iter().map(|command| frame(0, &command));
    let answers = answers().into_iter().map(|answer| frame(0, &answer));
    for line in commands.chain(answers) {
        assert!(line.len() <= MAX_FRAME, "{} bytes", line.len());
        assert_eq!(
            line.iter().position(|&byte| byte == 0),
            Some(line.len() - 1)
        );
    }
}

#[test]
fn only_the_identity_is_longer_than_64_bytes() {
    for answer in answers() {
        let length = frame(0xffff, &answer).len();
        let is_identity = matches!(answer.reply, Reply::Identity(_));
        assert_eq!(length > 64, is_identity, "{answer:?}: {length} bytes");
    }
}

#[test]
fn a_reader_is_in_step_again_after_the_next_zero() {
    let line = frame(3, &Command::Status);
    let ok = Ok((3, Command::Status));
    // Noise, then the zero with which the sender ends it.
    let noise = [&[0x41, 0x99, 0x03, 0x00][..], &line].concat();
    let found = read::<Command>(&noise);
    assert_eq!(found.len(), 2);
    assert!(found[0].is_err());
    assert_eq!(found[1], ok);
    // Empty frames are none.
    assert_eq!(read(&[&[0, 0][..], &line, &[0], &line].concat()), [ok, ok]);
    // The end of a frame, as when the reader starts in the middle.
    let found = read::<Command>(&[&line[2..], &line].concat());
    assert_eq!(found.len(), 2);
    assert!(found[0].is_err());
    assert_eq!(found[1], ok);
    // A line without a zero for longer than any frame.
    let long = [&[1; 1000][..], &[0], &line].concat();
    assert_eq!(read(&long), [Err(FrameError::TooLong), ok]);
}

#[test]
fn a_wrong_frame_is_dropped_with_its_reason() {
    let command = |packet: &[u8]| {
        let line = stuffed(packet);
        decode::<Command>(&line[..line.len() - 1])
    };
    let answer = |packet: &[u8]| {
        let line = stuffed(packet);
        decode::<Answer>(&line[..line.len() - 1])
    };
    assert_eq!(command(&[2, 9, 0]), Ok((9, Command::Status)));
    // Longer or shorter than its kind.
    assert_eq!(command(&[2, 9, 0, 0]), Err(FrameError::Length));
    assert_eq!(command(&[6, 9, 0, 1, 2, 3]), Err(FrameError::Length));
    assert_eq!(command(&[6, 9, 0]), Err(FrameError::Length));
    // Without a kind and a number.
    assert_eq!(command(&[2, 9]), Err(FrameError::TooShort));
    assert_eq!(command(&[]), Err(FrameError::TooShort));
    assert_eq!(decode::<Command>(&[]), Err(FrameError::TooShort));
    // With its zeros in it, though its first mark leads to its end.
    let packet = [&[2, 9, 0][..], &crc(&[2, 9, 0])].concat();
    let raw = [&[packet.len() as u8 + 1][..], &packet].concat();
    assert_eq!(decode::<Command>(&raw), Err(FrameError::Stuffing));
    // As long as a frame can be without its zero, and one byte longer.
    let longest = [1; MAX_FRAME];
    assert_eq!(decode::<Command>(&longest[1..]), Err(FrameError::Crc));
    assert_eq!(decode::<Command>(&longest), Err(FrameError::TooLong));
    // Of no kind, or of the other direction.
    for kind in [0x00, 0x08, 0x7f, 0x80, 0x87, 0xff] {
        assert_eq!(command(&[kind, 9, 0]), Err(FrameError::Kind));
    }
    for kind in [0x00, 0x02, 0x80, 0x88] {
        assert_eq!(answer(&[kind, 9, 0]), Err(FrameError::Kind));
    }
    // A `Refused` with a state of zeros, and then one with a field that holds a
    // value without a meaning.
    let refused = |changes: &[(usize, u8)]| {
        let mut packet = vec![0x83, 9, 0, 4, 1];
        packet.extend([0; 24]);
        for &(at, byte) in changes {
            packet[at] = byte;
        }
        answer(&packet)
    };
    let (sequence, good) = refused(&[]).unwrap();
    assert_eq!(sequence, 9);
    assert_eq!(
        good.reply,
        Reply::Refused {
            command: CommandKind::Attach,
            reason: Reason::NoSession
        }
    );
    // The command, the reason, the reset, the pull-up, the USB state, the
    // frames, the faults and the flag of a waiting report.
    for (at, byte) in [
        (3, 0),
        (3, 8),
        (4, 0),
        (4, 12),
        (17, 9),
        (22, 2),
        (23, 4),
        (24, 3),
        (25, 0x20),
        (25, 0x40),
        (25, 0x80),
        (26, 2),
    ] {
        assert_eq!(refused(&[(at, byte)]), Err(FrameError::Field), "{at}");
    }
    // The bits of all faults.
    let (_, all) = refused(&[(25, 0x1f)]).unwrap();
    for fault in [
        Faults::LINE_STATE,
        Faults::WATCHDOG_SCOPE,
        Faults::WATCHDOG_PAUSE,
        Faults::PULL_UP,
        Faults::CONTROLLER,
    ] {
        assert!(all.state.faults.contains(fault));
        assert!(!good.state.faults.contains(fault));
        assert!(good.state.faults.contains(Faults::NONE));
        // One of two is not both.
        let both = fault.with(Faults::PULL_UP).with(Faults::CONTROLLER);
        assert!(!fault.contains(both));
        assert!(all.state.faults.contains(both));
    }
}

#[test]
fn every_value_has_the_byte_of_the_interface_page() {
    // Another revision of the package has to mean the same by them.
    assert_eq!(VERSION, 1);
    // The values in the order of their table, whose bytes count up.
    macro_rules! counts {
        ($name:ident from $first:literal: $($value:ident)+) => {
            assert_eq!($name::ALL, [$($name::$value),+]);
            for (value, byte) in $name::ALL.iter().zip($first..) {
                assert_eq!(value.code(), byte, "{value:?}");
            }
        };
    }
    counts!(CommandKind from 1: Identify Status Open Attach Keys Beat Detach);
    counts!(Reason from 1: NoSession OtherSession Attached Detached NotConfigured
        Busy BadKeys Releasing Fault BadSession TooSoon);
    counts!(Why from 0: NotAsked BusReset Reconfigured BusStopped ControllerFault
        Unacknowledged);
    counts!(Cause from 1: Asked Lapse Fault);
    counts!(Release from 0: NoneHeld Confirmed NotConfirmed);
    counts!(Usb from 0: Detached Attached Reset Configured);
    counts!(Frames from 0: Stopped Running Suspended);
    counts!(Reset from 0: Unknown PowerOn BrownOut RunPin Debugger Watchdog Fault
        BootRom Hang);
    counts!(Product from 1: KeyInjector);
    counts!(Chip from 1: Rp2040 Rp2350);
    let faults = [
        Faults::LINE_STATE,
        Faults::WATCHDOG_SCOPE,
        Faults::WATCHDOG_PAUSE,
        Faults::PULL_UP,
        Faults::CONTROLLER,
    ];
    assert_eq!(faults.map(Faults::code), [1, 2, 4, 8, 16]);
}

#[test]
fn every_change_of_one_byte_is_found() {
    for command in commands() {
        let line = frame(0x0102, &command);
        let frame = &line[..line.len() - 1];
        for at in 0..frame.len() {
            for change in 1..=0xff {
                let mut other = frame.to_vec();
                other[at] ^= change;
                assert!(decode::<Command>(&other).is_err(), "{at} {change:#x}");
            }
        }
    }
}

#[test]
fn a_report_holds_keys_without_gaps() {
    let report = |keys| KeyReport {
        modifiers: 0xff,
        keys,
    };
    for keys in [
        [0; 6],
        [0x04, 0, 0, 0, 0, 0],
        [0xdf, 0x04, 0x65, 0x66, 0x67, 0x68],
    ] {
        assert!(report(keys).is_valid(), "{keys:x?}");
    }
    for keys in [
        [0x01, 0, 0, 0, 0, 0],
        [0x04, 0x03, 0, 0, 0, 0],
        [0xe0, 0, 0, 0, 0, 0],
        [0xff, 0, 0, 0, 0, 0],
        [0, 0x04, 0, 0, 0, 0],
        [0x04, 0x05, 0, 0, 0, 0x06],
        [0x04, 0x04, 0, 0, 0, 0],
        [0x04, 0x05, 0x04, 0, 0, 0],
        [0x04, 0x05, 0x06, 0x07, 0x08, 0x08],
    ] {
        assert!(!report(keys).is_valid(), "{keys:x?}");
    }
    assert_eq!(
        report([4, 5, 6, 7, 8, 9]).bytes(),
        [0xff, 0, 4, 5, 6, 7, 8, 9]
    );
}

#[test]
fn the_example_frames_are_those_of_the_package() {
    let written: String = commands()
        .iter()
        .map(|command| line("command", &frame(0x0102, command)))
        .chain(
            answers()
                .iter()
                .map(|answer| line("answer", &frame(0x0102, answer))),
        )
        .collect();
    let examples: String = FRAMES
        .lines()
        .filter(|line| !line.starts_with('#'))
        .map(|line| format!("{line}\n"))
        .collect();
    assert_eq!(written, examples);
}

fn line(kind: &str, frame: &[u8]) -> String {
    let bytes: String = frame.iter().map(|byte| format!("{byte:02x}")).collect();
    format!("{kind} {bytes}\n")
}
