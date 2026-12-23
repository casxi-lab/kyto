//! The interfaces through which the tool drives a bench: its clock, power
//! control as a command and a separate confirmation, measurement, the
//! board's serial console, the delivery of payloads to the directory that
//! the board reads over TFTP when it boots from the network, the injection
//! of key presses, and the capture of the board's display.
//!
//! A run reaches every device through these traits, so simulated and real
//! devices are driven and recorded the same way. No method takes or returns
//! an address, a relay channel, a port path or any other value of a bench's
//! instance configuration; those stay inside the driver of each device.
//!
//! No run uses [`KeyInjector`] or [`DisplayCapture`] yet. They have errors of
//! their own, because the [`Role`] of a [`DeviceError`] is a role that an
//! instance configuration and a receipt name, and those have no injector or
//! capture device.

use std::fmt;

use kyto_bench_core::names::{GenerationName, PayloadName};

pub use kyto_bench_core::roles::{Quantity, Role};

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
    /// `deadline`. A chunk is stamped no later than `deadline`, and a
    /// deadline that has passed does not wait: the console gives a chunk
    /// that it holds already, or the deadline at once.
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
}

/// A key of a USB keyboard, by its usage ID in the Keyboard/Keypad page of the
/// USB HID usage tables.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Key(u8);

impl Key {
    /// How many keys other than modifiers can be held at once: a report of
    /// the boot protocol has room for six.
    pub const MAX_HELD: usize = 6;

    /// The key with the usage ID `usage`, 0x04 to 0xE7. The IDs below stand
    /// for no key and for errors, and those above are reserved. An injector
    /// may still refuse a key that it cannot send, such as one of the few
    /// reserved IDs in between.
    pub const fn new(usage: u8) -> Option<Self> {
        match usage {
            0x04..=0xE7 => Some(Self(usage)),
            _ => None,
        }
    }

    /// Its usage ID.
    pub const fn usage(self) -> u8 {
        self.0
    }

    /// Whether it is a modifier, 0xE0 to 0xE7: Control, Shift, Alt or GUI, on
    /// the left or the right. A report holds these apart from other keys.
    pub const fn is_modifier(self) -> bool {
        self.0 >= 0xE0
    }
}

/// Presses and releases keys on the board as a USB keyboard. Each press and
/// each release sends one report, of every key that is held after it, and
/// waits for the board to take it, for up to `within` after it was sent: a
/// USB host polls a keyboard, and never sees a report that it does not poll
/// for. A device that cannot tell when a report was taken does not wait.
///
/// Keys stay held between two operations, however long that is; what a device
/// needs for that, such as a heartbeat, is the work of its driver. The
/// injector never repeats a press by itself: key repeat is the work of the
/// software under test. After an error other than [`InjectError::Refused`],
/// which keys the board sees as held is unknown until it took the report of a
/// [`KeyInjector::release_all`].
pub trait KeyInjector {
    /// Presses `key` and keeps it held.
    fn press(&mut self, key: Key, within: Nanos) -> Result<Injected, InjectError>;
    /// Releases `key`.
    fn release(&mut self, key: Key, within: Nanos) -> Result<Injected, InjectError>;
    /// Presses `key`, and releases it when `duration` has passed since the
    /// press was sent, whether or not the board took the press by then. No
    /// other report is sent between the two. Each waits up to `within`, and
    /// the press no longer than until the release is due. The error is that
    /// of the press; that of the release is in [`Held`]. A caller that
    /// captures frames while the key is held calls [`KeyInjector::press`] and
    /// [`KeyInjector::release`] instead.
    fn hold(&mut self, key: Key, duration: Nanos, within: Nanos) -> Result<Held, InjectError>;
    /// Releases every key.
    fn release_all(&mut self, within: Nanos) -> Result<Injected, InjectError>;
}

/// One report that a [`KeyInjector`] sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Injected {
    /// When the command was sent to the injector.
    pub sent_at: Nanos,
    /// Whether and when the board took the report.
    pub taken: Taken,
}

/// Whether and when the board took a report.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Taken {
    /// It took the report of this operation; that it now took an earlier one
    /// does not count. The time is when the word of it reached the bench,
    /// which can be later by the delay of the link to the injector.
    At(Nanos),
    /// It had not taken the report by this time, when the wait ended. It may
    /// still take it later. Whether the report of the next operation then
    /// replaces this one or comes after it is up to the device.
    NotBy(Nanos),
    /// The injector cannot tell.
    Unknown,
}

/// What became of the press and the release of a [`KeyInjector::hold`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Held {
    pub press: Injected,
    pub release: Result<Injected, InjectError>,
}

/// Why a [`KeyInjector`] could not do what it was asked. A report that the
/// board does not take is no error: see [`Taken::NotBy`]. No detail names a
/// value of the instance configuration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InjectError {
    /// The link over which the bench commands the injector broke.
    LinkLost { detail: String },
    /// The injector cannot send what was asked, as when [`Key::MAX_HELD`]
    /// other keys are held already. It sent nothing, and did not fail.
    Refused { detail: String },
    /// The injector failed in another way.
    Device { detail: String },
}

/// Captures what the board shows on its display.
pub trait DisplayCapture {
    /// What the device delivers. While it is open, only the state of the
    /// signal changes.
    fn capabilities(&mut self) -> Result<CaptureCapabilities, CaptureError>;
    /// The next frame, or why none came by `deadline`. The device keeps only
    /// its newest frame, so a frame that it replaced before this call shows
    /// as a gap in the numbers. Without a frame, with or without a signal,
    /// the wait lasts until `deadline`. A new frame that the device holds
    /// already comes at once, even when it arrived after a `deadline` that
    /// has passed, unlike a chunk of [`Console::receive`]; when it holds none,
    /// such a deadline does not wait.
    fn next_frame(&mut self, deadline: Nanos) -> Result<Captured, CaptureError>;
}

/// What a [`DisplayCapture`] delivers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CaptureCapabilities {
    /// Whether every pixel of a frame is bit for bit the pixel that the
    /// board sent, when the board sends this resolution in the quantization
    /// range of the frames. A device for which this is not known says no.
    pub lossless: bool,
    pub format: PixelFormat,
    /// The width of a frame in pixels, an even number in a format that holds
    /// pixels in twos.
    pub width: u32,
    /// The height of a frame in pixels.
    pub height: u32,
    /// The time from one frame to the next.
    pub frame_period: Nanos,
    pub signal: Signal,
}

/// How the bytes of a frame hold its pixels, whatever the order in which the
/// device gives them to its driver.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PixelFormat {
    /// 3 bytes for each pixel: red, green and blue.
    Rgb24,
    /// 4 bytes for each pixel: red, green, blue and a 0, which the driver
    /// writes whatever the device gave.
    Rgb32,
    /// 4 bytes for each two pixels of a row, Y0, U, Y1 and V: a brightness of
    /// their own and one colour for both, so it is lossy.
    Yuy2,
    /// As [`PixelFormat::Yuy2`], in the order U, Y0, V and Y1.
    Uyvy,
}

/// Whether the capture device is locked to a signal from the board.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Signal {
    Locked,
    Lost,
    /// The device cannot tell. Its frames may then be pictures of its own,
    /// such as the one it shows without a signal.
    Unknown,
}

/// What [`DisplayCapture::next_frame`] returned. Without a frame, `at` is
/// when the wait ended, and `last` is the number of the last frame returned,
/// if any was.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Captured {
    /// A frame newer than the last one returned.
    Frame(Frame),
    /// No new frame came by the deadline, and the device knows of no lost
    /// signal.
    NoNewFrame { at: Nanos, last: Option<u64> },
    /// No new frame came by the deadline, when the device had no signal. A
    /// picture that the device makes itself is not a frame.
    SignalLost { at: Nanos, last: Option<u64> },
}

/// A frame of the board's display.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    /// Its number: 1 more than that of the frame before it, and higher by
    /// more than 1 when the device replaced frames in between. After a lost
    /// signal or a stall it can be higher by any amount.
    pub sequence: u64,
    /// When it arrived on the bench host.
    pub at: Nanos,
    /// Its pixels in the format of the device, row by row from the top left,
    /// without padding.
    pub bytes: Vec<u8>,
}

/// A [`DisplayCapture`] that failed, as when it is unplugged. The detail
/// names no value of the instance configuration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CaptureError {
    pub detail: String,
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

impl fmt::Display for InjectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            InjectError::LinkLost { detail } => {
                write!(f, "the link to the key injector was lost: {detail}")
            }
            InjectError::Refused { detail } => {
                write!(f, "the key injector refused the keys: {detail}")
            }
            InjectError::Device { detail } => write!(f, "the key injector failed: {detail}"),
        }
    }
}

impl std::error::Error for InjectError {}

impl fmt::Display for CaptureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "the capture device failed: {}", self.detail)
    }
}

impl std::error::Error for CaptureError {}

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
