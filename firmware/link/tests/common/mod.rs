//! One packet of each kind. Fields next to each other have different bytes, so
//! that a change of their order shows in `frames.txt`.

use kyto_link::{
    Answer, Cause, Chip, Command, CommandKind, Faults, Frames, Identity, KeyReport, Product,
    Reason, Release, Reply, Reset, State, Usb, Why,
};

pub fn commands() -> Vec<Command> {
    let session = 0xa1b2_00c3;
    vec![
        Command::Identify,
        Command::Status,
        Command::Open { session },
        Command::Attach { session },
        Command::Keys {
            session,
            within_ms: 0x0203,
            report: KeyReport {
                modifiers: 0x05,
                keys: [0x04, 0x1e, 0xdf, 0, 0, 0],
            },
        },
        Command::Beat { session },
        Command::Detach,
    ]
}

pub fn answers() -> Vec<Answer> {
    let state = State {
        now_us: 0x0102_0304_0506_0708,
        starts: 0x1112_1314,
        reset: Reset::Hang,
        session: 0xa1b2_00c3,
        pull_up: true,
        usb: Usb::Configured,
        frames: Frames::Suspended,
        faults: Faults::PULL_UP.with(Faults::LINE_STATE),
        waiting: false,
        dropped: 0x2122,
    };
    [
        Reply::Identity(Identity {
            link: 4,
            product: Product::KeyInjector,
            version: [3, 0, 7],
            chip: Chip::Rp2350,
            stepping: 5,
            length: 0x0001_2340,
            image: core::array::from_fn(|at| at as u8 * 8),
        }),
        Reply::Done {
            command: CommandKind::Keys,
            received_us: 0x3132_3334_3536_3738,
        },
        Reply::Refused {
            command: CommandKind::Attach,
            reason: Reason::TooSoon,
        },
        Reply::Taken {
            taken_us: 0x4142_4344_4546_4748,
        },
        Reply::NotTaken {
            why: Why::BusStopped,
            usb: Usb::Reset,
        },
        Reply::Detached {
            cause: Cause::Lapse,
            release: Release::Confirmed,
            since_us: 0x5152_5354_5556_5758,
        },
        Reply::Started,
    ]
    .map(|reply| Answer { reply, state })
    .to_vec()
}
