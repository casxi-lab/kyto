//! What a cold boot does with its capture device: it opens the device and
//! holds it to what the instance configuration says of it, takes its frames
//! and the states of its signal in the order in which they came, and gives
//! the frames of the board to the [`Watcher`] that looks at them for the
//! steps.

use kyto_bench_core::digest::Sha256;
use kyto_bench_core::display::{Display, Watcher};
use kyto_bench_core::instance::{CaptureParameters, PixelFormat};
use kyto_bench_core::plan::Entry;
use kyto_bench_core::progress::Outcome;
use kyto_bench_core::receipt::{Event, EventKind};
use kyto_bench_core::region::cut;

use crate::device::{
    CaptureCapabilities, Captured, DeviceError, DisplayCapture, Frame, Nanos, Role, SignalSeen,
};
use crate::inputs::Inputs;
use crate::record;

/// The most frames and changes of the signal that a device gives at once, far
/// more than any holds: one that gives more never ends.
const MAX_AT_ONCE: usize = 4096;

/// The open capture device of a cold boot and what it showed.
pub struct Screen<'a> {
    inputs: &'a Inputs,
    capture: &'a CaptureParameters,
    pub watcher: Watcher<'a>,
    /// Whether the device was opened and is to be closed.
    pub is_open: bool,
    /// The state of the signal that was recorded last.
    state: Option<SignalSeen>,
    /// The number of the last frame.
    last: Option<u64>,
    /// The time from which the device was ready.
    ready: Nanos,
    /// The time from which the next frame or change of the signal can be: that
    /// of the last one, and later than any until which all were taken.
    from: Nanos,
    /// For a device that cannot tell whether it has a signal, when it gave its
    /// last picture or, before the first, was opened.
    pictured: Option<Nanos>,
    /// What came after the time up to which the run asked.
    later: Option<Captured>,
}

/// A failure of the capture device.
fn fault<T>(detail: &str) -> Result<T, DeviceError> {
    Err(DeviceError::new(Role::Capture, detail))
}

impl<'a> Screen<'a> {
    /// The screen of a cold boot of `entry` before its device is open.
    pub fn new(inputs: &'a Inputs, entry: &'a Entry, capture: &'a CaptureParameters) -> Self {
        Self {
            inputs,
            capture,
            watcher: Watcher::new(entry, capture, &inputs.pictures),
            is_open: false,
            state: None,
            last: None,
            ready: Nanos(0),
            from: Nanos(0),
            pictured: None,
            later: None,
        }
    }

    /// Opens `device`, ready by `deadline` and with what the instance
    /// configuration says, and records in `events` that it is and the state
    /// of its signal.
    pub fn open(
        &mut self,
        device: &mut dyn DisplayCapture,
        deadline: Nanos,
        events: &mut Vec<Event>,
    ) -> Result<(), DeviceError> {
        let at = device.open(deadline)?;
        (self.is_open, self.ready) = (true, at);
        let found = device.capabilities()?;
        self.fits(&found)?;
        self.pictured = (found.signal == SignalSeen::Unknown).then_some(at);
        record::add(events, at, 0, EventKind::CaptureReady {});
        self.signal(at, found.signal, events, 0);
        Ok(())
    }

    /// Whether the device delivers what the instance configuration says.
    fn fits(&self, found: &CaptureCapabilities) -> Result<(), DeviceError> {
        let capture = self.capture;
        let shape = (
            found.format,
            found.width,
            found.height,
            found.frame_period.0,
        );
        let stated = (
            capture.format,
            capture.width,
            capture.height,
            capture.frame_period_ns,
        );
        if shape != stated {
            return fault("it delivers another format, size or frame period than [capture] gives");
        }
        if capture.is_lossless() && !found.lossless {
            return fault("it is lossy, and [capture] says that it is lossless");
        }
        let listed = capture
            .no_signal
            .as_ref()
            .is_some_and(|list| !list.is_empty());
        if found.signal == SignalSeen::Unknown && !listed {
            return fault("it cannot tell whether it has a signal, and [capture] has no no_signal");
        }
        Ok(())
    }

    /// Takes everything that came from `device` by `by`, a time that has
    /// passed; a change of the signal is recorded in `events` after
    /// `received` bytes. No event of a later time is there yet: the run takes
    /// what came by the time of an event before it records the event. A device
    /// that goes back in time, or on and on, has failed.
    pub fn take(
        &mut self,
        device: &mut dyn DisplayCapture,
        by: Nanos,
        events: &mut Vec<Event>,
        received: u64,
    ) -> Result<(), DeviceError> {
        for _ in 0..MAX_AT_ONCE {
            let next = match self.later.take() {
                Some(later) => later,
                None => device.next(by)?,
            };
            match next {
                Captured::Frame(Frame { at, .. }) | Captured::Signal { at, .. } if at > by => {
                    // It has a picture of a later time, so it is not silent.
                    self.later = Some(next);
                    self.took_all(by);
                    return Ok(());
                }
                Captured::Frame(Frame { at, .. }) | Captured::Signal { at, .. }
                    if at < self.ready => {}
                Captured::Frame(Frame { at, .. }) | Captured::Signal { at, .. }
                    if at < self.from =>
                {
                    return fault("it gave a frame or a change of its signal out of order");
                }
                Captured::Frame(frame) => self.frame(frame, events, received)?,
                Captured::Signal { at, state } => {
                    self.from = at;
                    self.signal(at, state, events, received);
                }
                Captured::Deadline { .. } => {
                    self.took_all(by);
                    return self.not_silent(by);
                }
            }
        }
        fault("it gave more frames and changes of its signal at once than a device holds")
    }

    /// Notes that everything that came by `by` was taken.
    fn took_all(&mut self, by: Nanos) {
        self.from = self.from.max(by.saturating_add(Nanos(1)));
    }

    /// Refuses a device that cannot tell whether it has a signal and that by
    /// `by` gave no picture for as long as it may take to be ready: it always
    /// gives one, of the board or its own.
    fn not_silent(&self, by: Nanos) -> Result<(), DeviceError> {
        let longest = Nanos::from_millis(self.capture.ready_timeout_ms);
        let silent = |last: Nanos| last.saturating_add(longest) <= by;
        if self.pictured.is_some_and(silent) {
            return fault("it gave no picture for ready_timeout_ms, not even one of its own");
        }
        Ok(())
    }

    /// Takes a frame: a picture that the device shows by itself is a lost
    /// signal, any other one of the board.
    fn frame(
        &mut self,
        frame: Frame,
        events: &mut Vec<Event>,
        received: u64,
    ) -> Result<(), DeviceError> {
        let Frame {
            sequence,
            at,
            bytes,
        } = frame;
        let capture = self.capture;
        let pixel = match capture.format {
            PixelFormat::Rgb24 => 3,
            PixelFormat::Rgb32 => 4,
            PixelFormat::Yuy2 | PixelFormat::Uyvy => 2,
        };
        if bytes.len() as u64 != u64::from(capture.width) * u64::from(capture.height) * pixel {
            return fault("it gave a frame of another size than [capture] gives");
        }
        if self.last.is_some_and(|last| sequence <= last) {
            return fault("it gave a frame out of its order");
        }
        (self.last, self.from) = (Some(sequence), at);
        self.pictured = self.pictured.map(|_| at);
        if self.own_picture(&bytes) {
            self.signal(at, SignalSeen::Lost, events, received);
            return Ok(());
        }
        self.signal(at, SignalSeen::Locked, events, received);
        self.watcher.frame(sequence, at.0, bytes);
        Ok(())
    }

    /// Whether `frame` is a picture that the device shows by itself while it
    /// has no signal.
    fn own_picture(&self, frame: &[u8]) -> bool {
        let capture = self.capture;
        let mut listed = capture.no_signal.iter().flatten();
        listed.any(|part| {
            let area = [part.x, part.y, part.width, part.height];
            let bytes = cut(frame, capture.width, capture.format, area);
            bytes.is_some_and(|bytes| Sha256::of(&bytes) == part.sha256)
        })
    }

    /// Records in `events` that the signal is in `state` from `at` on, unless
    /// it was already.
    fn signal(&mut self, at: Nanos, state: SignalSeen, events: &mut Vec<Event>, received: u64) {
        if self.state == Some(state) {
            return;
        }
        self.state = Some(state);
        if state != SignalSeen::Locked {
            self.watcher.signal_lost();
        }
        record::add(events, at, received, EventKind::DisplaySignal { state });
    }

    /// What became of the `expect_region` step `step` by `now`, from the
    /// `events` so far.
    pub fn outcome(&self, step: usize, now: u64, events: &[Event]) -> Option<Outcome> {
        let (plan, parameters) = (&self.inputs.plan, self.inputs.instance.parameters());
        self.watcher
            .outcome(step, now, &plan.pictures, parameters, events)
    }

    /// Settles what is recorded of `step`, which is done.
    pub fn settle(&mut self, step: usize, events: &[Event]) {
        let (plan, parameters) = (&self.inputs.plan, self.inputs.instance.parameters());
        self.watcher
            .settle(step, &plan.pictures, parameters, events);
    }

    /// What the display showed in the cold boot that made `events`.
    pub fn finish(self, events: &[Event]) -> Display {
        let (plan, parameters) = (&self.inputs.plan, self.inputs.instance.parameters());
        self.watcher.finish(&plan.pictures, parameters, events)
    }
}
