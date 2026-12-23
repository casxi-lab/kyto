//! The simulated display capture and the display that it captures.

use crate::device::{
    CaptureCapabilities, CaptureError, Captured, Clock, DisplayCapture, Frame, Nanos, PixelFormat,
    Signal,
};

use super::world::SimWorld;

/// What the simulated board shows on its display.
pub struct SimDisplay {
    /// The width in pixels, an even number.
    pub width: u32,
    /// The height in pixels.
    pub height: u32,
    /// The time from one frame to the next. Frame `n`, counted from 0,
    /// arrives when `n` of them have passed since time 0.
    pub frame_period: Nanos,
    /// Gives the pixels of a frame from its number, as
    /// [`PixelFormat::Rgb24`].
    pub picture: Box<dyn FnMut(u64) -> Vec<u8>>,
}

/// A capture device that delivers each frame of a [`SimDisplay`] when it
/// arrives, as RGB and bit for bit, unless a knob changes that.
pub struct SimCapture {
    world: SimWorld,
    display: SimDisplay,
    /// The number of the last frame returned.
    last: Option<u64>,
}

/// Faults of the capture device and of the display.
#[derive(Clone, Debug, Default)]
pub struct CaptureKnobs {
    /// The device delivers [`PixelFormat::Yuy2`], which is lossy.
    pub lossy: bool,
    /// The frames due from this time on do not come, while the signal stays.
    pub stalls_at: Option<Nanos>,
    /// The device loses the signal at this time, and the frames due from then
    /// on do not come.
    pub signal_lost_at: Option<Nanos>,
    /// Every call fails, as when the device is unplugged.
    pub fails: bool,
}

impl CaptureKnobs {
    /// The number of the newest frame that arrived by `at`, if one did.
    fn newest(&self, at: Nanos, frame_period: Nanos) -> Option<u64> {
        let end = [self.stalls_at, self.signal_lost_at]
            .into_iter()
            .flatten()
            .min();
        let at = match end {
            Some(end) if end <= at => end.0.checked_sub(1)?,
            _ => at.0,
        };
        Some(at / frame_period.0)
    }

    fn signal(&self, now: Nanos) -> Signal {
        match self.signal_lost_at {
            Some(lost_at) if lost_at <= now => Signal::Lost,
            _ => Signal::Locked,
        }
    }
}

impl SimCapture {
    /// The device that captures `display`, by the clock of `world`.
    ///
    /// # Panics
    ///
    /// When the width is odd, or the frame period is 0.
    pub fn new(world: &SimWorld, display: SimDisplay) -> Self {
        assert!(display.width.is_multiple_of(2), "the width is even");
        assert!(display.frame_period > Nanos(0), "frames take time");
        Self {
            world: world.clone(),
            display,
            last: None,
        }
    }

    /// The knobs, unless one makes every call fail.
    fn knobs(&self) -> Result<CaptureKnobs, CaptureError> {
        let knobs = self.world.borrow().knobs.capture.clone();
        if knobs.fails {
            return Err(CaptureError {
                detail: "the simulated capture device is unplugged".to_owned(),
            });
        }
        Ok(knobs)
    }

    /// Returns frame `sequence`, which has arrived.
    fn frame(&mut self, sequence: u64, lossy: bool) -> Captured {
        self.last = Some(sequence);
        let pixels = (self.display.picture)(sequence);
        let size = u64::from(self.display.width) * u64::from(self.display.height) * 3;
        assert_eq!(pixels.len() as u64, size, "the picture fills the display");
        Captured::Frame(Frame {
            sequence,
            at: Nanos(sequence * self.display.frame_period.0),
            bytes: if lossy { yuy2(&pixels) } else { pixels },
        })
    }
}

impl DisplayCapture for SimCapture {
    fn capabilities(&mut self) -> Result<CaptureCapabilities, CaptureError> {
        let knobs = self.knobs()?;
        Ok(CaptureCapabilities {
            lossless: !knobs.lossy,
            format: if knobs.lossy {
                PixelFormat::Yuy2
            } else {
                PixelFormat::Rgb24
            },
            width: self.display.width,
            height: self.display.height,
            frame_period: self.display.frame_period,
            signal: knobs.signal(self.world.now()),
        })
    }

    fn next_frame(&mut self, deadline: Nanos) -> Result<Captured, CaptureError> {
        let knobs = self.knobs()?;
        let period = self.display.frame_period;
        let held = knobs.newest(self.world.now(), period);
        if let Some(sequence) = held.filter(|held| Some(*held) > self.last) {
            return Ok(self.frame(sequence, knobs.lossy));
        }
        // No new frame has arrived yet, so the next one is due after now.
        let until = self.world.now().max(deadline);
        let next = self.last.map_or(0, |last| last + 1);
        if knobs.newest(until, period) >= Some(next) {
            self.world.wait_until(Nanos(next * period.0));
            return Ok(self.frame(next, knobs.lossy));
        }
        let at = self.world.wait_until(until);
        let last = self.last;
        Ok(match knobs.signal(at) {
            Signal::Lost => Captured::SignalLost { at, last },
            Signal::Locked | Signal::Unknown => Captured::NoNewFrame { at, last },
        })
    }
}

/// RGB pixels as YUY2: a brightness for each pixel, and for each two pixels
/// of a row one colour, that of their mean, by the factors of BT.709.
fn yuy2(rgb: &[u8]) -> Vec<u8> {
    let luma = |[r, g, b]: [i32; 3]| (54 * r + 183 * g + 19 * b) / 256;
    rgb.chunks_exact(6)
        .flat_map(|pair| {
            let pair: [i32; 6] = std::array::from_fn(|i| i32::from(pair[i]));
            let [r0, g0, b0, r1, g1, b1] = pair;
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

    const fn ms(ms: u64) -> Nanos {
        Nanos::from_millis(ms)
    }

    /// The pixels of frame `sequence`: every byte is its number.
    fn picture(sequence: u64) -> Vec<u8> {
        vec![sequence as u8; 4 * 2 * 3]
    }

    /// A display of 4 by 2 pixels with a frame every 10 ms.
    fn bench() -> (SimWorld, SimCapture) {
        let world = SimWorld::new();
        let display = SimDisplay {
            width: 4,
            height: 2,
            frame_period: ms(10),
            picture: Box::new(picture),
        };
        let capture = SimCapture::new(&world, display);
        (world, capture)
    }

    fn frame(sequence: u64) -> Result<Captured, CaptureError> {
        Ok(Captured::Frame(Frame {
            sequence,
            at: ms(sequence * 10),
            bytes: picture(sequence),
        }))
    }

    #[test]
    fn frames_come_in_order_with_their_numbers_and_times() {
        let (world, mut capture) = bench();
        assert_eq!(
            capture.capabilities(),
            Ok(CaptureCapabilities {
                lossless: true,
                format: PixelFormat::Rgb24,
                width: 4,
                height: 2,
                frame_period: ms(10),
                signal: Signal::Locked,
            })
        );
        for sequence in 0..3 {
            assert_eq!(capture.next_frame(ms(100)), frame(sequence));
            assert_eq!(world.now(), ms(sequence * 10));
        }
        // The device keeps its newest frame: the ones that it replaced while
        // nobody asked are missing from the numbers.
        world.wait_until(ms(57));
        assert_eq!(capture.next_frame(ms(100)), frame(5));
        assert_eq!(world.now(), ms(57), "the frame had arrived");
        // A frame due at the deadline comes, and a deadline that has passed
        // gives a frame only when one is there.
        assert_eq!(capture.next_frame(ms(60)), frame(6));
        let none = |at, last| Ok(Captured::NoNewFrame { at, last });
        assert_eq!(capture.next_frame(ms(5)), none(ms(60), Some(6)));
        world.wait_until(ms(70));
        assert_eq!(capture.next_frame(ms(5)), frame(7));
    }

    #[test]
    fn no_new_frame_by_the_deadline_keeps_the_last_number() {
        let (world, mut capture) = bench();
        world.knobs().capture.stalls_at = Some(ms(20));
        assert_eq!(capture.next_frame(ms(5)), frame(0));
        // The next frame is due after this deadline.
        let none = |at, last| Ok(Captured::NoNewFrame { at, last });
        assert_eq!(capture.next_frame(ms(5)), none(ms(5), Some(0)));
        assert_eq!(capture.next_frame(ms(100)), frame(1));
        // The display then stalls: the wait ends at the deadline, each time
        // with the same last number, and the signal is still there.
        assert_eq!(capture.next_frame(ms(100)), none(ms(100), Some(1)));
        assert_eq!(capture.next_frame(ms(200)), none(ms(200), Some(1)));
        assert_eq!(capture.capabilities().unwrap().signal, Signal::Locked);
        // A display that never showed anything has no last number.
        let (world, mut capture) = bench();
        world.knobs().capture.stalls_at = Some(ms(0));
        assert_eq!(capture.next_frame(ms(30)), none(ms(30), None));
    }

    #[test]
    fn a_lost_signal_is_told_from_a_missing_frame() {
        let (world, mut capture) = bench();
        world.knobs().capture.signal_lost_at = Some(ms(15));
        assert_eq!(capture.next_frame(ms(100)), frame(0));
        assert_eq!(capture.next_frame(ms(100)), frame(1));
        assert_eq!(capture.capabilities().unwrap().signal, Signal::Locked);
        // The signal is still there at this deadline, and gone at the next.
        let none = Captured::NoNewFrame {
            at: ms(14),
            last: Some(1),
        };
        assert_eq!(capture.next_frame(ms(14)), Ok(none));
        let lost = Captured::SignalLost {
            at: ms(100),
            last: Some(1),
        };
        assert_eq!(capture.next_frame(ms(100)), Ok(lost));
        assert_eq!(capture.capabilities().unwrap().signal, Signal::Lost);
        // Frames come again with the signal.
        world.knobs().capture.signal_lost_at = None;
        assert_eq!(capture.next_frame(ms(100)), frame(10));
        // An unplugged device is an error, not a lost signal.
        world.knobs().capture.fails = true;
        let error = capture.next_frame(ms(200)).unwrap_err();
        assert_eq!(capture.capabilities(), Err(error));
    }

    #[test]
    fn a_lossy_output_says_that_it_is_lossy() {
        let (world, mut capture) = bench();
        world.knobs().capture.lossy = true;
        let capabilities = capture.capabilities().unwrap();
        assert!(!capabilities.lossless);
        assert_eq!(capabilities.format, PixelFormat::Yuy2);
        let Ok(Captured::Frame(frame)) = capture.next_frame(ms(0)) else {
            panic!("a frame has arrived");
        };
        assert_eq!(frame.bytes, [0, 128].repeat(4 * 2));
        // Two pixels share one colour, so different pictures can give the
        // same bytes.
        let grey = [100; 6];
        let coloured = [102, 100, 100, 100, 100, 100];
        assert_eq!(yuy2(&grey), [100, 128, 100, 128]);
        assert_eq!(yuy2(&coloured), yuy2(&grey));
    }
}
