//! The simulated display capture and the display that it captures.

use std::ops::Range;

use kyto_bench_core::instance::CaptureParameters;

use crate::device::{
    CaptureCapabilities, Captured, Clock, DeviceError, DisplayCapture, Frame, Nanos, PixelFormat,
    Role, SignalSeen,
};

use super::world::{SimWorld, World};

/// How many frames the device holds while nobody asks for one.
const HELD: u64 = 8;

/// Gives the pixels of a frame from its number and the time at which it
/// arrives, as [`PixelFormat::Rgb24`]. It can ask the world which keys the
/// board took by that time.
pub type Picture = Box<dyn FnMut(u64, Nanos) -> Vec<u8>>;

/// What a device that breaks its contract gives when it is asked at a time.
pub type Gives = fn(Nanos) -> Captured;

/// What the simulated board shows on its display, and how the device gives
/// it.
pub struct SimDisplay {
    /// What the device states; the width is even in a format that holds pixels
    /// in twos.
    pub format: PixelFormat,
    pub width: u32,
    pub height: u32,
    pub lossless: bool,
    /// The time from one frame to the next. Frame `n`, counted from 0, is due
    /// when `n` of them have passed since time 0.
    pub frame_period: Nanos,
    pub picture: Picture,
}

impl SimDisplay {
    /// The display of a board that shows `picture`, captured by a device that
    /// delivers what `parameters` say.
    pub fn of(parameters: &CaptureParameters, picture: Picture) -> Self {
        Self {
            format: parameters.format,
            width: parameters.width,
            height: parameters.height,
            lossless: parameters.is_lossless(),
            frame_period: Nanos(parameters.frame_period_ns),
            picture,
        }
    }

    /// The number of bytes of a frame in [`PixelFormat::Rgb24`].
    fn size(&self) -> usize {
        self.width as usize * self.height as usize * 3
    }
}

/// A capture device that delivers each frame of a [`SimDisplay`] while the
/// supply of the board is on, unless a knob changes that. It looks at the
/// signal at the time of each frame.
pub struct SimCapture {
    world: SimWorld,
    display: SimDisplay,
    /// While it is open: the number of the frame that it looks at next, and
    /// the state of the signal that it gave last.
    open: Option<(u64, SignalSeen)>,
}

/// Faults of the capture device and of the display.
#[derive(Clone, Debug, Default)]
pub struct CaptureKnobs {
    /// Opening the device fails at once.
    pub open_fails: bool,
    /// How long the device takes to be ready.
    pub ready_after: Nanos,
    /// How long before it was ready the first frame arrived that it gives.
    pub early: Nanos,
    /// The device states this format and gives its frames in it.
    pub delivers: Option<PixelFormat>,
    /// The device states that it is lossy.
    pub lossy: bool,
    /// The device cannot tell whether it has a signal. Without one, it gives
    /// a picture of its own, [`SimCapture::OWN_PICTURE`] in every byte of its
    /// pixels.
    pub cannot_tell: bool,
    /// How long after the power on the board sends a signal.
    pub signal_after: Nanos,
    /// While frames are lost: one that is due in this range of time never
    /// comes, and the signal stays.
    pub stalled: Range<Nanos>,
    /// While the board sends no signal though its supply is on.
    pub no_signal: Range<Nanos>,
    /// Every call fails from this time on, as when the device is unplugged.
    pub fails_from: Option<Nanos>,
    /// From this time on the device gives this of the time at which it is
    /// asked, whatever came.
    pub gives: Option<(Nanos, Gives)>,
}

fn capture_error(detail: &str) -> DeviceError {
    DeviceError::new(Role::Capture, detail)
}

/// Whether the board sends a signal at the time `at`.
fn has_signal(world: &World, at: Nanos) -> bool {
    let knobs = &world.knobs.capture;
    let since = world.on_since(at);
    since.is_some_and(|since| since.saturating_add(knobs.signal_after) <= at)
        && !knobs.no_signal.contains(&at)
}

impl SimCapture {
    /// The byte of the picture that the device makes itself.
    pub const OWN_PICTURE: u8 = 0x80;

    /// The device that captures `display`, by the clock of `world`.
    ///
    /// # Panics
    ///
    /// When the format does not fit the width, or the frame period is 0.
    pub fn new(world: &SimWorld, display: SimDisplay) -> Self {
        let fits = display.format.is_rgb() || display.width.is_multiple_of(2);
        assert!(fits, "the format holds pixels in twos");
        assert!(display.frame_period > Nanos(0), "frames take time");
        let (world, open) = (world.clone(), None);
        Self {
            world,
            display,
            open,
        }
    }

    /// The knobs, unless one makes every call fail by now.
    fn knobs(&self) -> Result<CaptureKnobs, DeviceError> {
        let world = self.world.borrow();
        let knobs = world.knobs.capture.clone();
        if knobs.fails_from.is_some_and(|from| from <= world.now) {
            return Err(capture_error("the simulated capture device is unplugged"));
        }
        Ok(knobs)
    }

    /// The state of the signal at the time `at`, as the device gives it.
    fn signal(&self, at: Nanos) -> SignalSeen {
        let world = self.world.borrow();
        match has_signal(&world, at) {
            _ if world.knobs.capture.cannot_tell => SignalSeen::Unknown,
            true => SignalSeen::Locked,
            false => SignalSeen::Lost,
        }
    }

    fn format(&self, knobs: &CaptureKnobs) -> PixelFormat {
        knobs.delivers.unwrap_or(self.display.format)
    }
}

impl DisplayCapture for SimCapture {
    fn open(&mut self, deadline: Nanos) -> Result<Nanos, DeviceError> {
        let knobs = self.knobs()?;
        if knobs.open_fails || self.open.is_some() {
            return Err(capture_error(
                "the simulated capture device could not be opened",
            ));
        }
        let ready = self.world.now().saturating_add(knobs.ready_after);
        if ready > deadline {
            self.world.wait_until(deadline);
            return Err(capture_error(
                "the simulated capture device was not ready by the deadline",
            ));
        }
        self.world.wait_until(ready);
        let first = ready.0.saturating_sub(knobs.early.0);
        let next = first / self.display.frame_period.0 + 1;
        self.open = Some((next, self.signal(ready)));
        Ok(ready)
    }

    fn capabilities(&mut self) -> Result<CaptureCapabilities, DeviceError> {
        let knobs = self.knobs()?;
        let (_, signal) = self.open.ok_or_else(|| capture_error("it is not open"))?;
        Ok(CaptureCapabilities {
            lossless: self.display.lossless && !knobs.lossy,
            format: self.format(&knobs),
            width: self.display.width,
            height: self.display.height,
            frame_period: self.display.frame_period,
            signal,
        })
    }

    fn next(&mut self, deadline: Nanos) -> Result<Captured, DeviceError> {
        let period = self.display.frame_period.0;
        let now = self.world.now();
        let gives = self.knobs()?.gives.filter(|(from, _)| *from <= now);
        if let Some((_, gives)) = gives {
            return Ok(gives(now));
        }
        loop {
            let knobs = self.knobs()?;
            let (sequence, last) = self.open.ok_or_else(|| capture_error("it is not open"))?;
            let at = Nanos(sequence.saturating_mul(period));
            if at > now.max(deadline) {
                let at = self.world.wait_until(deadline);
                return Ok(Captured::Deadline { at });
            }
            self.world.wait_until(at);
            let state = self.signal(at);
            if state != last {
                self.open = Some((sequence, state));
                return Ok(Captured::Signal { at, state });
            }
            self.open = Some((sequence + 1, state));
            let signal = has_signal(&self.world.borrow(), at);
            // A frame that newer ones replaced before anybody asked.
            let replaced = sequence.saturating_add(HELD) <= now.0 / period;
            if replaced || knobs.stalled.contains(&at) || !(signal || knobs.cannot_tell) {
                continue;
            }
            let size = self.display.size();
            let pixels = match signal {
                true => (self.display.picture)(sequence, at),
                false => vec![Self::OWN_PICTURE; size],
            };
            assert_eq!(pixels.len(), size, "the picture fills the display");
            let bytes = encoded(pixels, self.format(&knobs));
            return Ok(Captured::Frame(Frame {
                sequence,
                at,
                bytes,
            }));
        }
    }

    fn close(&mut self) -> Result<(), DeviceError> {
        self.knobs()?;
        self.open = None;
        Ok(())
    }
}

/// The pixels `rgb` in `format`.
fn encoded(rgb: Vec<u8>, format: PixelFormat) -> Vec<u8> {
    match format {
        PixelFormat::Rgb24 => rgb,
        PixelFormat::Rgb32 => {
            let (pixels, _) = rgb.as_chunks::<3>();
            pixels
                .iter()
                .flat_map(|[r, g, b]| [*r, *g, *b, 0])
                .collect()
        }
        PixelFormat::Yuy2 => yuy2(&rgb),
        PixelFormat::Uyvy => {
            let bytes = yuy2(&rgb);
            let (pairs, _) = bytes.as_chunks::<4>();
            let swapped = pairs.iter().flat_map(|[y0, u, y1, v]| [*u, *y0, *v, *y1]);
            swapped.collect()
        }
    }
}

/// RGB pixels as YUY2: a brightness for each pixel, and for each two pixels
/// of a row one colour, that of their mean, by the factors of BT.709.
fn yuy2(rgb: &[u8]) -> Vec<u8> {
    let luma = |[r, g, b]: [i32; 3]| (54 * r + 183 * g + 19 * b) / 256;
    let (pairs, _) = rgb.as_chunks::<6>();
    pairs
        .iter()
        .flat_map(|pair| {
            let [r0, g0, b0, r1, g1, b1] = pair.map(i32::from);
            let (r, g, b) = ((r0 + r1) / 2, (g0 + g1) / 2, (b0 + b1) / 2);
            let mean = luma([r, g, b]);
            [
                luma([r0, g0, b0]),
                128 + (b - mean) * 138 / 256,
                luma([r1, g1, b1]),
                128 + (r - mean) * 163 / 256,
            ]
        })
        .map(|value| value.clamp(0, 255) as u8)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::device::{PowerState, PowerSwitch};
    use crate::sim::SimRelay;

    const fn ms(ms: u64) -> Nanos {
        Nanos::from_millis(ms)
    }

    /// The pixels of frame `sequence`: every byte is its number.
    fn picture(sequence: u64) -> Vec<u8> {
        vec![sequence as u8; 4 * 2 * 3]
    }

    /// A display of 4 by 2 pixels with a frame every 10 ms, captured by a
    /// device that was opened at 0 ms, on a board that is on from 5 ms.
    fn bench() -> (SimWorld, SimCapture) {
        let world = SimWorld::new();
        let display = SimDisplay {
            format: PixelFormat::Rgb24,
            width: 4,
            height: 2,
            lossless: true,
            frame_period: ms(10),
            picture: Box::new(|sequence, _| picture(sequence)),
        };
        let mut capture = SimCapture::new(&world, display);
        assert_eq!(capture.open(ms(0)), Ok(ms(0)));
        world.wait_until(ms(5));
        SimRelay::new(&world).command(PowerState::On).unwrap();
        (world, capture)
    }

    fn frame(sequence: u64) -> Result<Captured, DeviceError> {
        Ok(Captured::Frame(Frame {
            sequence,
            at: ms(sequence * 10),
            bytes: picture(sequence),
        }))
    }

    fn signal(at: u64, state: SignalSeen) -> Result<Captured, DeviceError> {
        Ok(Captured::Signal { at: ms(at), state })
    }

    fn nothing(at: u64) -> Result<Captured, DeviceError> {
        Ok(Captured::Deadline { at: ms(at) })
    }

    #[test]
    fn frames_come_in_order_while_the_supply_is_on() {
        let (world, mut capture) = bench();
        let capabilities = CaptureCapabilities {
            lossless: true,
            format: PixelFormat::Rgb24,
            width: 4,
            height: 2,
            frame_period: ms(10),
            signal: SignalSeen::Lost,
        };
        assert_eq!(capture.capabilities(), Ok(capabilities));
        assert_eq!(capture.next(ms(100)), signal(10, SignalSeen::Locked));
        for sequence in 1..4 {
            assert_eq!(capture.next(ms(100)), frame(sequence));
            assert_eq!(world.now(), ms(sequence * 10));
        }
        // A frame due at the deadline comes; after that, nothing by it.
        assert_eq!(capture.next(ms(40)), frame(4));
        assert_eq!(capture.next(ms(45)), nothing(45));
        // Those that came meanwhile are held, also past the deadline.
        world.wait_until(ms(75));
        for sequence in 5..8 {
            assert_eq!(capture.next(ms(60)), frame(sequence));
        }
        assert_eq!(capture.next(ms(60)), nothing(75));
        // It holds the newest eight, and the numbers show the others.
        world.wait_until(ms(205));
        assert_eq!(capture.next(ms(205)), frame(13));
        SimRelay::new(&world).command(PowerState::Off).unwrap();
        for sequence in 14..21 {
            assert_eq!(capture.next(ms(205)), frame(sequence));
        }
        assert_eq!(capture.next(ms(300)), signal(210, SignalSeen::Lost));
        assert_eq!(capture.next(ms(300)), nothing(300));
        assert_eq!(capture.close(), Ok(()));
        assert!(capture.next(ms(300)).is_err());
    }

    #[test]
    fn a_lost_signal_is_told_from_missing_frames() {
        let (world, mut capture) = bench();
        {
            let mut knobs = world.knobs();
            knobs.capture.signal_after = ms(20);
            knobs.capture.stalled = ms(40)..ms(60);
            knobs.capture.no_signal = ms(75)..ms(90);
        }
        let mut seen = Vec::new();
        loop {
            match capture.next(ms(95)).unwrap() {
                Captured::Frame(frame) => seen.push((frame.at, None)),
                Captured::Signal { at, state } => seen.push((at, Some(state))),
                Captured::Deadline { .. } => break,
            }
        }
        let (locked, lost) = (Some(SignalSeen::Locked), Some(SignalSeen::Lost));
        let expected = [
            (30, locked),
            (30, None),
            (60, None),
            (70, None),
            (80, lost),
            (90, locked),
            (90, None),
        ];
        assert_eq!(seen, expected.map(|(at, state)| (ms(at), state)));
        // An unplugged device is an error, not a lost signal.
        world.knobs().capture.fails_from = Some(ms(95));
        assert_eq!(capture.next(ms(200)).unwrap_err().role, Role::Capture);
        assert!(capture.capabilities().is_err() && capture.close().is_err());
    }

    #[test]
    fn a_device_that_cannot_tell_gives_a_picture_of_its_own() {
        let (world, mut capture) = bench();
        world.knobs().capture.cannot_tell = true;
        world.knobs().capture.signal_after = ms(10);
        assert_eq!(capture.next(ms(100)), signal(10, SignalSeen::Unknown));
        let own = Frame {
            sequence: 1,
            at: ms(10),
            bytes: vec![SimCapture::OWN_PICTURE; 4 * 2 * 3],
        };
        assert_eq!(capture.next(ms(100)), Ok(Captured::Frame(own)));
        assert_eq!(capture.next(ms(100)), frame(2));
    }

    #[test]
    fn a_device_can_be_late_and_state_other_things_than_its_parameters() {
        let (world, mut capture) = bench();
        assert!(capture.open(ms(100)).is_err(), "it is open");
        capture.close().unwrap();
        world.knobs().capture.ready_after = ms(10);
        assert!(capture.open(ms(14)).is_err());
        assert_eq!(world.now(), ms(14));
        assert_eq!(capture.open(ms(30)), Ok(ms(24)));
        world.knobs().capture.lossy = true;
        world.knobs().capture.delivers = Some(PixelFormat::Yuy2);
        let capabilities = capture.capabilities().unwrap();
        assert_eq!(
            (
                capabilities.lossless,
                capabilities.format,
                capabilities.signal
            ),
            (false, PixelFormat::Yuy2, SignalSeen::Locked)
        );
        let Ok(Captured::Frame(frame)) = capture.next(ms(30)) else {
            panic!("a frame has arrived");
        };
        assert_eq!((frame.sequence, frame.bytes), (3, [3, 128].repeat(4 * 2)));
        capture.close().unwrap();
        world.knobs().capture.open_fails = true;
        assert!(capture.open(ms(100)).is_err());
    }

    #[test]
    fn each_format_has_its_own_bytes() {
        let red = vec![255, 0, 0, 0, 0, 0];
        assert_eq!(encoded(red.clone(), PixelFormat::Rgb24), red);
        let rgb32 = encoded(red.clone(), PixelFormat::Rgb32);
        assert_eq!(rgb32, [255, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(encoded(red.clone(), PixelFormat::Yuy2), [53, 114, 0, 192]);
        assert_eq!(encoded(red, PixelFormat::Uyvy), [114, 53, 192, 0]);
        // Two pixels share one colour, so different pictures can give the
        // same bytes.
        let (grey, coloured) = ([100; 6], [102, 100, 100, 100, 100, 100]);
        assert_eq!(yuy2(&grey), [100, 128, 100, 128]);
        assert_eq!(yuy2(&coloured), yuy2(&grey));
        assert_eq!(yuy2(&[255, 0, 0, 255, 0, 0]), [53, 100, 53, 255]);
    }
}
