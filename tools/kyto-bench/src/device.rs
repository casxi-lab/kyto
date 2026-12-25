//! The interfaces through which the tool drives a bench: its clock, power
//! control as a command and a separate confirmation, measurement, the
//! board's serial console, the delivery of payloads to the directory that
//! the board reads over TFTP when it boots from the network, the signals that
//! choose how it boots, the loader that hands it a payload over USB, the
//! injection of key presses, and the capture of the board's display.
//!
//! A run reaches every device through these traits, so simulated and real
//! devices are driven and recorded the same way. No method takes or returns
//! an address, a relay channel, a port path or any other value of a bench's
//! instance configuration; those stay inside the driver of each device.
//!
//! A method that waits takes the time until which it does, and returns by
//! then. Any other returns as soon as its device took the command or gave
//! what it holds. While such a call of one device lasts, the run looks at no
//! other, so a driver of [`SignalControl`], [`UsbLoader`], [`KeyInjector`],
//! [`DisplayCapture`] or [`SupplyMeter`] fails a call that takes longer than a
//! second, but for [`UsbLoader::stop`], which may take three. The drivers of the
//! other devices have times of their own. When the run panics, it calls nothing
//! but the power switch, the injector and the power confirmation: what a driver
//! started, such as another process, has to end when the driver is dropped.

use std::fmt;

use kyto_bench_core::board::Level;
use kyto_bench_core::names::{GenerationName, PayloadName};

pub use kyto_bench_core::instance::PixelFormat;
pub use kyto_bench_core::receipt::{SignalSeen, UsbState};
pub use kyto_bench_core::roles::{Quantity, Role};
pub use kyto_bench_core::steps::Key;
pub use kyto_bench_core::supply::Sample;

use crate::gate::{Checked, WriteRefused};

/// A time of the bench clock: nanoseconds since its origin.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Nanos(pub u64);

impl Nanos {
    /// `ms` milliseconds, or the latest time when that does not fit.
    pub const fn from_millis(ms: u64) -> Self {
        Self(ms.saturating_mul(1_000_000))
    }

    /// This time plus `later`, or the latest time when that does not fit.
    pub const fn saturating_add(self, later: Nanos) -> Self {
        Self(self.0.saturating_add(later.0))
    }
}

/// The one time source of a run. Every time the tool records comes from it,
/// and every wait, timeout and deadline uses it.
pub trait Clock {
    /// The current time.
    fn now(&self) -> Nanos;
    /// Returns at `deadline` or later, with the time it returned.
    fn wait_until(&self, deadline: Nanos) -> Nanos;
}

/// The supply state that a power command asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PowerState {
    On,
    Off,
}

/// Switches the board's supply. Success means only that the command was
/// sent: a switch never reports its contacts or the supply. Whether the
/// supply followed is read by a [`PowerConfirm`].
pub trait PowerSwitch {
    /// Sends `state`; returns the time the command was sent.
    fn command(&mut self, state: PowerState) -> Result<Nanos, DeviceError>;
}

/// One reading, in micro-units of its quantity: microvolts or microamperes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Measurement {
    pub at: Nanos,
    pub micro: i64,
}

/// An instrument that measures one quantity of the board's supply.
pub trait Meter {
    /// The quantity it measures.
    fn quantity(&self) -> Quantity;
    /// Takes one reading.
    fn sample(&mut self) -> Result<Measurement, DeviceError>;
}

/// The confirmation of the supply state: a reading of the supply taken by a
/// device that is not the switch. The thresholds that turn readings into on
/// or off are parameters of the instance configuration, applied by the
/// tool's rules, never by the device.
pub trait PowerConfirm {
    /// The quantity it reads.
    fn quantity(&self) -> Quantity;
    /// Takes one reading.
    fn read(&mut self) -> Result<Measurement, DeviceError>;
}

/// Any meter of the supply serves as the confirmation device.
#[derive(Debug)]
pub struct MeterConfirm<M: Meter>(pub M);

impl<M: Meter> PowerConfirm for MeterConfirm<M> {
    fn quantity(&self) -> Quantity {
        self.0.quantity()
    }

    fn read(&mut self) -> Result<Measurement, DeviceError> {
        self.0.sample()
    }
}

/// The board's bidirectional serial console. Received bytes come in chunks
/// stamped with the bench clock, exactly as they arrived, without line
/// normalisation or decoding; every send returns the time the port accepted
/// its bytes. The chunks and the sends of one cold boot make its timestamped
/// transcript and its send log.
pub trait Console {
    /// Opens the port exclusively for one cold boot; bytes that arrived
    /// before are discarded. Returns the time from which every byte is kept,
    /// or fails at `deadline` when the port is not ready by then.
    fn open(&mut self, deadline: Nanos) -> Result<Nanos, DeviceError>;
    /// The next input, or [`Received::Deadline`] when nothing arrives by
    /// `deadline`. A chunk is stamped no later than `deadline`, and a deadline
    /// that has passed does not wait: the console gives a chunk that it holds
    /// already, or the deadline at once. Before it takes a step, the run asks
    /// with a deadline that has just passed, and asks again when that took
    /// more than 4 ms: a driver that always takes longer keeps every step from
    /// starting, and a good board fails at the boot timeout.
    fn receive(&mut self, deadline: Nanos) -> Result<Received, DeviceError>;
    /// Hands every byte to the port; returns the time it accepted them.
    fn send(&mut self, bytes: &[u8]) -> Result<Nanos, DeviceError>;
    /// Closes the port; what it still holds is discarded.
    fn close(&mut self) -> Result<(), DeviceError>;
}

/// What [`Console::receive`] returned.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Received {
    /// Bytes, with the time they were received.
    Bytes { at: Nanos, bytes: Vec<u8> },
    /// Nothing arrived by the deadline.
    Deadline { at: Nanos },
    /// The port closed.
    Closed { at: Nanos },
}

/// The delivery of payloads to the directory that the board's TFTP server
/// reads. Each payload is staged as a new generation, read back, and then
/// made the served one in one step.
///
/// A payload is staged only through [`crate::gate::WriteGate::stage`], which
/// checks its files and hands them to [`Delivery::write_generation`] as
/// [`Checked`] files, which no other code can make.
pub trait Delivery {
    /// Writes `files`, which the write gate has checked, as a complete new
    /// generation that the board is not served yet and returns its name,
    /// the next free one; never touches an existing generation.
    fn write_generation(&mut self, files: Checked<'_>) -> Result<GenerationName, DeviceError>;
    /// A staged file, read back from where the TFTP server reads files.
    fn read_staged(
        &mut self,
        generation: &GenerationName,
        name: &PayloadName,
    ) -> Result<Vec<u8>, DeviceError>;
    /// Makes `generation` the one the board is served, in one step; returns
    /// the one served before.
    fn switch_to(
        &mut self,
        generation: &GenerationName,
    ) -> Result<Option<GenerationName>, DeviceError>;
    /// The bytes the board is served for `name` now, read through the
    /// pointer to the served generation.
    fn read_served(&mut self, name: &PayloadName) -> Result<Vec<u8>, DeviceError>;
    /// Asks whether the TFTP server answers; the time it did, or `None` from
    /// a device that cannot ask, as when it is not told to. A server that
    /// does not answer is a failure of the device.
    fn answers(&mut self) -> Result<Option<Nanos>, DeviceError> {
        Ok(None)
    }
}

/// Sets signals of the board. Success means only that the command was sent:
/// no device reads a level back. A level stays until it is set again, also
/// after a cold boot that failed and after the run.
pub trait SignalControl {
    /// Sets `signal`, which the board description names, to `level`; returns
    /// the time the command was sent. The run calls it before the power on, and
    /// after a payload was handed over USB, while the board starts and the
    /// capture device holds only its newest frames.
    fn set(&mut self, signal: &str, level: Level) -> Result<Nanos, DeviceError>;
}

/// Hands the served generation of a payload over USB to a board that waits
/// for it.
pub trait UsbLoader {
    /// Begins to hand `generation` over, or goes on with it, until every file
    /// that the board asked for was sent or `until` has come, so that the run
    /// can read the console in between. An `until` that has passed does not
    /// wait. The run stops the loader after the power off that ends the cold
    /// boot, whether or not it was done. The files are those that the device
    /// of the role `delivery` staged, in the place that the settings of the
    /// loader name. Once it said [`Loading::Complete`], it hands nothing over
    /// any more until it was stopped: a board that starts again by itself
    /// would get the payload a second time, which would hide its failure.
    fn load(&mut self, generation: &GenerationName, until: Nanos) -> Result<Loading, DeviceError>;
    /// Stops, complete or not, and also when nothing was handed over since it
    /// stopped last; the next [`UsbLoader::load`] begins again. A driver that
    /// runs another process has ended it by the time this returns `Ok`: it
    /// asks it to end and, when it does not within a second, kills it. It
    /// fails, and does not go on waiting, when the process has not ended after
    /// three seconds. The supply of the board is off by then: a process that
    /// ended before by itself, because its board had gone, is no failure.
    fn stop(&mut self) -> Result<(), DeviceError>;
}

/// How far a [`UsbLoader`] is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Loading {
    /// It sent every file that the board asked for.
    Complete,
    /// No board has asked for a file yet.
    NoBoard,
    /// A board has asked, and not every file was sent.
    Underway,
}

/// A report of a USB keyboard: what changes in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Report {
    Press(Key),
    Release(Key),
    /// No key is held any more.
    ReleaseAll,
}

/// Presses and releases keys on the board as a USB keyboard. Keys stay held
/// between two reports, however long that is; what a device needs for that,
/// such as a heartbeat, is the work of its driver. The injector never repeats
/// a press by itself: key repeat is the work of the software under test. An
/// injector that can never tell when the board took a report does not serve.
///
/// The time at which a command was sent is the clock's just before the device
/// got it, so nothing that the command caused comes before it.
pub trait KeyInjector {
    /// Whether it can send a report with `key`.
    fn sends(&self, key: Key) -> bool;
    /// Tells it to connect its keyboard to the board, with no key held, or to
    /// disconnect it, connected or not, which leaves the board with no key;
    /// returns the time the command was sent.
    fn link(&mut self, connect: bool) -> Result<Nanos, DeviceError>;
    /// Waits until `deadline` for the injector to say that it did what
    /// [`KeyInjector::link`] told it last; `None` when it has not by then, and
    /// it can be asked again. With a `deadline` that has passed the driver does
    /// not wait, and still gives what the injector has said.
    fn linked(&mut self, deadline: Nanos) -> Result<Option<LinkSaid>, DeviceError>;
    /// Sends one report, of every key that is held after the change; returns
    /// the time it was sent. When the board had not taken the report before,
    /// this one may replace it or come after it.
    fn send(&mut self, report: Report) -> Result<Nanos, DeviceError>;
    /// Waits until `deadline` for the word that the board took the last
    /// report sent, or that this cannot be told; that it now took an earlier
    /// one does not count. The run asks again every few milliseconds, also with a
    /// `deadline` that has passed: the driver then does not wait, and still gives
    /// a word that has come. The word is stamped when it reaches the host, not
    /// when the run asks for it.
    fn taken(&mut self, deadline: Nanos) -> Result<Answer, DeviceError>;
}

/// What an injector says once it connected or disconnected its keyboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LinkSaid {
    /// When that word reached the host.
    pub at: Nanos,
    /// How often it has started since it was powered.
    pub starts: u64,
    /// Its own clock when it got the command, in nanoseconds.
    pub injector_ns: u64,
}

/// What an injector says of the last report.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Word {
    /// Nothing: the board did not take it by then.
    #[default]
    None,
    /// The board took it; when that word reached the bench.
    Taken(Nanos),
    /// It cannot tell whether the board took it, or whether the board is why no
    /// report went out in time, and will not tell later.
    Unknown(Doubt),
}

/// Why an injector cannot tell whether the board took a report.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Doubt {
    /// The board reset the bus meanwhile. How far it has got with the keyboard
    /// since is known: `usb` is [`UsbState::Reset`] or
    /// [`UsbState::Configured`], and the run takes any other for the former.
    BusReset,
    /// Another reason, which it gives.
    Other(String),
}

impl Doubt {
    /// The reason, for the receipt.
    pub fn detail(self) -> String {
        match self {
            Self::BusReset => "a bus reset came before the injector saw the report taken".into(),
            Self::Other(detail) => detail,
        }
    }
}

/// What an injector knows of the last report by the end of a wait.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Answer {
    pub word: Word,
    /// How far the board had got with the keyboard, when that is known.
    pub usb: Option<UsbState>,
    /// The injector's own clock when the board took it, in nanoseconds.
    pub injector_ns: Option<u64>,
}

/// Captures what the board shows on its display.
pub trait DisplayCapture {
    /// Opens the device, whose frames and states of the signal are kept from
    /// now on. Returns the time from which it is ready, or fails at
    /// `deadline` when it is not by then. The run passes over what is stamped
    /// earlier than that time: [`DisplayCapture::capabilities`] says how the
    /// signal is.
    fn open(&mut self, deadline: Nanos) -> Result<Nanos, DeviceError>;
    /// What the open device delivers. From then on only the state of the
    /// signal changes; a device that would deliver anything else fails.
    fn capabilities(&mut self) -> Result<CaptureCapabilities, DeviceError>;
    /// The next frame or change of the signal, in the order in which they
    /// came, or [`Captured::Deadline`] when none comes by `deadline`. One that
    /// the device holds already comes at once, even when it arrived after a
    /// `deadline` that has passed. The device holds at least its newest 8
    /// frames: one that it dropped before this call shows as a gap in their
    /// numbers. It holds fewer than 4096 of both, of which it drops the oldest
    /// frames; it fails when the changes alone are that many. Each comes once,
    /// and none is stamped earlier than the one before it: the driver stamps
    /// both with the clock of the bench in the one place where they arrive,
    /// not with a time that the device gives them. Once this method returned
    /// [`Captured::Deadline`], or one that came after `deadline`, nothing
    /// stamped at `deadline` or before may follow. A driver that is still
    /// copying a frame that came by then returns once it has it, also when
    /// that is after `deadline`. A device that breaks this has failed.
    fn next(&mut self, deadline: Nanos) -> Result<Captured, DeviceError>;
    /// Closes the device; what it still holds is discarded.
    fn close(&mut self) -> Result<(), DeviceError>;
}

/// What a [`DisplayCapture`] delivers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CaptureCapabilities {
    /// Whether every pixel of a frame is bit for bit the pixel that the
    /// board sent, when the board sends this resolution in the quantization
    /// range of the frames. A device for which this is not known says no.
    pub lossless: bool,
    /// How the bytes of a frame hold its pixels, whatever the order in which
    /// the device gives them to its driver: 3 bytes for each pixel, red, green
    /// and blue; or 4, the last a 0 whatever the device gave; or 4 for each
    /// two pixels of a row, Y0, U, Y1 and V, or U, Y0, V and Y1.
    pub format: PixelFormat,
    /// The width of a frame in pixels, an even number in a format that holds
    /// pixels in twos.
    pub width: u32,
    /// The height of a frame in pixels.
    pub height: u32,
    /// The time from one frame to the next.
    pub frame_period: Nanos,
    /// The signal from the board; [`SignalSeen::Unknown`] from a device that
    /// cannot tell. Its frames may then be pictures of its own, such as the
    /// one it shows without a signal.
    pub signal: SignalSeen,
}

/// What [`DisplayCapture::next`] returned.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Captured {
    Frame(Frame),
    /// The signal is in another state from this time on. A device that says
    /// that it is lost gives no frame until it says otherwise.
    Signal {
        at: Nanos,
        state: SignalSeen,
    },
    /// Nothing came by the deadline.
    Deadline {
        at: Nanos,
    },
}

/// A frame of the board's display.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    /// Its number: 1 more than that of the frame before it, and higher by
    /// more than 1 when frames are missing in between. After a lost signal or
    /// a stall it can be higher by any amount.
    pub sequence: u64,
    /// When it arrived on the bench host.
    pub at: Nanos,
    /// Its pixels in the format of the device, row by row from the top left,
    /// without padding.
    pub bytes: Vec<u8>,
}

/// An instrument that measures a stretch of the board's supply. It has no
/// role: its failure is that of the measurement, not of the bench.
pub trait SupplyMeter {
    /// The newest sample that the instrument has, without a wait for the next
    /// one, or `None` before the first: the run then asks again. It is stamped
    /// with the time on the clock of the bench at which the last of its values
    /// arrived, and one that was given before is the same sample. An error ends
    /// the measurement; it is a line of text that names no value of the
    /// instance configuration.
    fn sample(&mut self) -> Result<Option<Sample>, String>;
}

/// Why [`crate::gate::WriteGate::stage`] wrote nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StageError {
    /// The write gate refused a file of the payload.
    Refused(WriteRefused),
    /// The device failed.
    Device(DeviceError),
}

/// A device that failed. The detail names no value of the instance
/// configuration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceError {
    pub role: Role,
    pub detail: String,
}

impl DeviceError {
    /// A failure of the device of `role`.
    pub fn new(role: Role, detail: impl Into<String>) -> Self {
        Self {
            role,
            detail: detail.into(),
        }
    }
}

impl fmt::Display for DeviceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "the {} device failed: {}", self.role, self.detail)
    }
}

impl std::error::Error for DeviceError {}

impl fmt::Display for StageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StageError::Refused(refused) => refused.fmt(f),
            StageError::Device(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for StageError {}

#[cfg(test)]
mod tests {
    use super::*;

    /// A meter of the supply current with a fixed reading.
    struct CurrentMeter {
        micro: i64,
        fails: bool,
    }

    impl Meter for CurrentMeter {
        fn quantity(&self) -> Quantity {
            Quantity::SupplyCurrent
        }

        fn sample(&mut self) -> Result<Measurement, DeviceError> {
            if self.fails {
                return Err(DeviceError::new(Role::PowerConfirmation, "no reading"));
            }
            Ok(Measurement {
                at: Nanos(7),
                micro: self.micro,
            })
        }
    }

    #[test]
    fn meter_confirm_serves_any_supply_meter() {
        let mut confirm = MeterConfirm(CurrentMeter {
            micro: 250_000,
            fails: false,
        });
        assert_eq!(confirm.quantity(), Quantity::SupplyCurrent);
        assert_eq!(
            confirm.read(),
            Ok(Measurement {
                at: Nanos(7),
                micro: 250_000
            })
        );
        confirm.0.fails = true;
        let error = confirm.read().unwrap_err();
        assert_eq!(error.role, Role::PowerConfirmation);
        assert_eq!(
            error.to_string(),
            "the power_confirmation device failed: no reading"
        );
    }

    #[test]
    fn bench_times_saturate() {
        assert_eq!(Nanos::from_millis(5), Nanos(5_000_000));
        assert_eq!(Nanos::from_millis(u64::MAX), Nanos(u64::MAX));
        assert_eq!(
            Nanos(u64::MAX - 1).saturating_add(Nanos(2)),
            Nanos(u64::MAX)
        );
    }
}
