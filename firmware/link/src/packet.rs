//! The packets: the commands of the host, and the answers and events of the
//! injector.

use crate::codes::{
    Cause, Chip, CommandKind, Faults, Frames, Product, Reason, Release, Reset, Usb, Why,
};
use crate::frame::{FrameError, MAX_FRAME};

/// What one end of the link sends: a [`Command`] or an [`Answer`].
pub trait Packet: Sized + sealed::Sealed {
    #[doc(hidden)]
    fn kind(&self) -> u8;
    #[doc(hidden)]
    fn write(&self, to: &mut Writer);
    #[doc(hidden)]
    fn read(kind: u8, from: &mut Reader) -> Result<Self, FrameError>;
}

mod sealed {
    pub trait Sealed {}
    impl Sealed for super::Command {}
    impl Sealed for super::Answer {}
}

/// A command of the host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    /// Asks which firmware this is.
    Identify,
    /// Asks for the state.
    Status,
    /// Opens a session under a number that the host draws at random.
    Open { session: u32 },
    /// Connects the keyboard to the board.
    Attach { session: u32 },
    /// Sends one report: every key that is held from now on.
    Keys {
        session: u32,
        /// How long the board may take to ask for the report.
        within_ms: u16,
        report: KeyReport,
    },
    /// Shows that the host is alive.
    Beat { session: u32 },
    /// Releases every key and disconnects the keyboard.
    Detach,
}

impl Command {
    pub const fn kind(&self) -> CommandKind {
        match self {
            Command::Identify => CommandKind::Identify,
            Command::Status => CommandKind::Status,
            Command::Open { .. } => CommandKind::Open,
            Command::Attach { .. } => CommandKind::Attach,
            Command::Keys { .. } => CommandKind::Keys,
            Command::Beat { .. } => CommandKind::Beat,
            Command::Detach => CommandKind::Detach,
        }
    }
}

/// The keys that a keyboard holds: the modifiers, one bit each from left
/// control to right GUI, and up to six other keys by their usages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct KeyReport {
    pub modifiers: u8,
    pub keys: [u8; 6],
}

impl KeyReport {
    /// No key at all.
    pub const NONE: KeyReport = KeyReport {
        modifiers: 0,
        keys: [0; 6],
    };

    /// Whether every place holds a key or nothing, no key comes twice, and no
    /// empty place comes before a key. The usages 1 to 3 say that a keyboard
    /// has an error, and those above 0xDF are the modifiers and unassigned.
    pub fn is_valid(&self) -> bool {
        let count = self.keys.iter().take_while(|&&key| key != 0).count();
        let (keys, rest) = self.keys.split_at(count);
        rest.iter().all(|&key| key == 0)
            && keys.iter().all(|key| (4..=0xdf).contains(key))
            && (1..count).all(|at| !keys[..at].contains(&keys[at]))
    }

    /// The report of the boot protocol of USB keyboards.
    pub const fn bytes(&self) -> [u8; 8] {
        let [a, b, c, d, e, f] = self.keys;
        [self.modifiers, 0, a, b, c, d, e, f]
    }
}

/// A packet of the injector: what it says, and its state at that time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Answer {
    pub reply: Reply,
    pub state: State,
}

/// What the injector says. The first three answer the command with their
/// sequence number. `Taken` and `NotTaken` have that of the `Keys` command
/// whose report they are about, `Detached` that of a `Detach`, or zero.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reply {
    /// Which firmware this is.
    Identity(Identity),
    /// The command was carried out.
    Done {
        command: CommandKind,
        /// The clock of the injector when the command came.
        received_us: u64,
    },
    /// Nothing was done.
    Refused {
        command: CommandKind,
        reason: Reason,
    },
    /// The board took the report.
    Taken { taken_us: u64 },
    /// It is not known that the board took the report.
    NotTaken { why: Why, usb: Usb },
    /// The keyboard is disconnected.
    Detached {
        cause: Cause,
        release: Release,
        /// The clock of the injector when the command came, or when it saw the
        /// lapse or the fault.
        since_us: u64,
    },
    /// The injector started. Its sequence number is zero.
    Started,
}

/// Which firmware answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Identity {
    /// The version of the link that it speaks.
    pub link: u8,
    pub product: Product,
    pub version: [u8; 3],
    pub chip: Chip,
    pub stepping: u8,
    /// The length of the image in flash, and its SHA-256.
    pub length: u32,
    pub image: [u8; 32],
}

/// The state of the injector.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct State {
    /// The clock of the injector, from its start.
    pub now_us: u64,
    /// How often it has started since power came on, this start included.
    pub starts: u32,
    pub reset: Reset,
    /// The open session, or zero.
    pub session: u32,
    /// Whether the pull-up is on, as its register says.
    pub pull_up: bool,
    pub usb: Usb,
    pub frames: Frames,
    pub faults: Faults,
    /// Whether a report waits to be taken.
    pub waiting: bool,
    /// How many frames were dropped since the start; stays at the highest
    /// number.
    pub dropped: u16,
}

const IDENTITY: u8 = 0x81;
const DONE: u8 = 0x82;
const REFUSED: u8 = 0x83;
const TAKEN: u8 = 0x84;
const NOT_TAKEN: u8 = 0x85;
const DETACHED: u8 = 0x86;
const STARTED: u8 = 0x87;

impl Packet for Command {
    fn kind(&self) -> u8 {
        self.kind().code()
    }

    fn write(&self, to: &mut Writer) {
        match *self {
            Command::Identify | Command::Status | Command::Detach => {}
            Command::Open { session } | Command::Attach { session } | Command::Beat { session } => {
                to.bytes(&session.to_le_bytes());
            }
            Command::Keys {
                session,
                within_ms,
                report,
            } => {
                to.bytes(&session.to_le_bytes());
                to.bytes(&within_ms.to_le_bytes());
                to.byte(report.modifiers);
                to.bytes(&report.keys);
            }
        }
    }

    fn read(kind: u8, from: &mut Reader) -> Result<Command, FrameError> {
        let kind = CommandKind::from_code(kind).ok_or(FrameError::Kind)?;
        Ok(match kind {
            CommandKind::Identify => Command::Identify,
            CommandKind::Status => Command::Status,
            CommandKind::Open => Command::Open {
                session: from.word()?,
            },
            CommandKind::Attach => Command::Attach {
                session: from.word()?,
            },
            CommandKind::Keys => Command::Keys {
                session: from.word()?,
                within_ms: u16::from_le_bytes(from.bytes()?),
                report: KeyReport {
                    modifiers: from.byte()?,
                    keys: from.bytes()?,
                },
            },
            CommandKind::Beat => Command::Beat {
                session: from.word()?,
            },
            CommandKind::Detach => Command::Detach,
        })
    }
}

impl Packet for Answer {
    fn kind(&self) -> u8 {
        match self.reply {
            Reply::Identity(_) => IDENTITY,
            Reply::Done { .. } => DONE,
            Reply::Refused { .. } => REFUSED,
            Reply::Taken { .. } => TAKEN,
            Reply::NotTaken { .. } => NOT_TAKEN,
            Reply::Detached { .. } => DETACHED,
            Reply::Started => STARTED,
        }
    }

    fn write(&self, to: &mut Writer) {
        match self.reply {
            Reply::Identity(identity) => {
                to.byte(identity.link);
                to.byte(identity.product.code());
                to.bytes(&identity.version);
                to.byte(identity.chip.code());
                to.byte(identity.stepping);
                to.bytes(&identity.length.to_le_bytes());
                to.bytes(&identity.image);
            }
            Reply::Done {
                command,
                received_us,
            } => {
                to.byte(command.code());
                to.bytes(&received_us.to_le_bytes());
            }
            Reply::Refused { command, reason } => {
                to.byte(command.code());
                to.byte(reason.code());
            }
            Reply::Taken { taken_us } => to.bytes(&taken_us.to_le_bytes()),
            Reply::NotTaken { why, usb } => {
                to.byte(why.code());
                to.byte(usb.code());
            }
            Reply::Detached {
                cause,
                release,
                since_us,
            } => {
                to.byte(cause.code());
                to.byte(release.code());
                to.bytes(&since_us.to_le_bytes());
            }
            Reply::Started => {}
        }
        let state = self.state;
        to.bytes(&state.now_us.to_le_bytes());
        to.bytes(&state.starts.to_le_bytes());
        to.byte(state.reset.code());
        to.bytes(&state.session.to_le_bytes());
        to.byte(state.pull_up.into());
        to.byte(state.usb.code());
        to.byte(state.frames.code());
        to.byte(state.faults.code());
        to.byte(state.waiting.into());
        to.bytes(&state.dropped.to_le_bytes());
    }

    fn read(kind: u8, from: &mut Reader) -> Result<Answer, FrameError> {
        let reply = match kind {
            IDENTITY => Reply::Identity(Identity {
                link: from.byte()?,
                product: from.code(Product::from_code)?,
                version: from.bytes()?,
                chip: from.code(Chip::from_code)?,
                stepping: from.byte()?,
                length: from.word()?,
                image: from.bytes()?,
            }),
            DONE => Reply::Done {
                command: from.code(CommandKind::from_code)?,
                received_us: from.long()?,
            },
            REFUSED => Reply::Refused {
                command: from.code(CommandKind::from_code)?,
                reason: from.code(Reason::from_code)?,
            },
            TAKEN => Reply::Taken {
                taken_us: from.long()?,
            },
            NOT_TAKEN => Reply::NotTaken {
                why: from.code(Why::from_code)?,
                usb: from.code(Usb::from_code)?,
            },
            DETACHED => Reply::Detached {
                cause: from.code(Cause::from_code)?,
                release: from.code(Release::from_code)?,
                since_us: from.long()?,
            },
            STARTED => Reply::Started,
            _ => return Err(FrameError::Kind),
        };
        let state = State {
            now_us: from.long()?,
            starts: from.word()?,
            reset: from.code(Reset::from_code)?,
            session: from.word()?,
            pull_up: from.code(flag)?,
            usb: from.code(Usb::from_code)?,
            frames: from.code(Frames::from_code)?,
            faults: from.code(Faults::from_code)?,
            waiting: from.code(flag)?,
            dropped: u16::from_le_bytes(from.bytes()?),
        };
        Ok(Answer { reply, state })
    }
}

fn flag(byte: u8) -> Option<bool> {
    match byte {
        0 => Some(false),
        1 => Some(true),
        _ => None,
    }
}

/// Writes the fields of a packet one after the other.
pub struct Writer<'a> {
    to: &'a mut [u8],
    length: usize,
}

impl<'a> Writer<'a> {
    pub(crate) fn new(to: &'a mut [u8]) -> Writer<'a> {
        Writer { to, length: 0 }
    }

    pub(crate) fn byte(&mut self, byte: u8) {
        self.bytes(&[byte]);
    }

    /// The longest packet leaves room in a frame, which the tests check.
    pub(crate) fn bytes(&mut self, bytes: &[u8]) {
        let end = self.length + bytes.len();
        self.to[self.length..end].copy_from_slice(bytes);
        self.length = end;
    }

    pub(crate) fn written(&self) -> &[u8] {
        &self.to[..self.length]
    }
}

/// Reads the fields of a packet one after the other.
pub struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    pub(crate) fn new(packet: &'a [u8]) -> Reader<'a> {
        debug_assert!(packet.len() < MAX_FRAME);
        Reader(packet)
    }

    pub(crate) fn bytes<const N: usize>(&mut self) -> Result<[u8; N], FrameError> {
        let (bytes, rest) = self.0.split_first_chunk().ok_or(FrameError::Length)?;
        self.0 = rest;
        Ok(*bytes)
    }

    pub(crate) fn byte(&mut self) -> Result<u8, FrameError> {
        self.bytes().map(|[byte]| byte)
    }

    fn word(&mut self) -> Result<u32, FrameError> {
        self.bytes().map(u32::from_le_bytes)
    }

    fn long(&mut self) -> Result<u64, FrameError> {
        self.bytes().map(u64::from_le_bytes)
    }

    /// A field that holds one of a few values.
    fn code<T>(&mut self, value: fn(u8) -> Option<T>) -> Result<T, FrameError> {
        value(self.byte()?).ok_or(FrameError::Field)
    }

    pub(crate) fn end(&self) -> Result<(), FrameError> {
        if self.0.is_empty() {
            Ok(())
        } else {
            Err(FrameError::Length)
        }
    }
}
