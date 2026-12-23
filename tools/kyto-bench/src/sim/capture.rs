//! The simulated display capture and the display that it captures.

use std::ops::Range;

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
    /// The time from one frame to the next. Frame `n`, counted from 0, is due
    /// when `n` of them have passed since time 0.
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
    /// While the display stalls: a frame that is due in this range of time
    /// never comes, and the signal stays. Set the range before it begins, and
    /// keep it until a frame that is due after it was returned.
    pub stalled: Range<Nanos>,
    /// While the device has no signal: a frame that is due in this range of
    /// time never comes either. Set and keep the range like the one above.
    pub no_signal: Range<Nanos>,
    /// Every call fails, as when the device is unplugged.
    pub fails: bool,
}

impl CaptureKnobs {
    /// The range that keeps a frame due at `at` from coming, if one does.
    fn gap(&self, at: Nanos) -> Option<&Range<Nanos>> {
        let mut gaps = [&self.stalled, &self.no_signal].into_iter();
        gaps.find(|gap| gap.contains(&at))
    }

    /// The number of the newest frame that came by `now`, if one did.
    fn newest(&self, now: Nanos, period: Nanos) -> Option<u64> {
        let mut number = now.0 / period.0;
        while let Some(gap) = self.gap(Nanos(number * period.0)) {
            number = gap.start.0.checked_sub(1)? / period.0;
        }
        Some(number)
    }

    /// The number of the first frame that comes after `now`, if one does.
    fn next(&self, now: Nanos, period: Nanos) -> Option<u64> {
        let mut number = (now.0 / period.0).checked_add(1)?;
        while let Some(gap) = self.gap(Nanos(number.checked_mul(period.0)?)) {
            number = gap.end.0.div_ceil(period.0);
        }
        Some(number)
    }

    fn signal(&self, now: Nanos) -> Signal {
        if self.no_signal.contains(&now) {
            Signal::Lost
        } else {
            Signal::Locked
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
        let now = self.world.now();
        let held = knobs.newest(now, period);
        let coming = knobs.next(now, period);
        let Some(sequence) = held
            .filter(|held| Some(*held) > self.last)
            .or(coming.filter(|next| Nanos(next * period.0) <= deadline))
        else {
            let at = self.world.wait_until(deadline);
            let last = self.last;
            return Ok(match knobs.signal(at) {
                Signal::Lost => Captured::SignalLost { at, last },
                Signal::Locked | Signal::Unknown => Captured::NoNewFrame { at, last },
            });
        };
        let at = Nanos(sequence * period.0);
        self.world.wait_until(at);
        self.last = Some(sequence);
        let pixels = (self.display.picture)(sequence);
        let size = u64::from(self.display.width) * u64::from(self.display.height) * 3;
        assert_eq!(pixels.len() as u64, size, "the picture fills the display");
        Ok(Captured::Frame(Frame {
            sequence,
            at,
            bytes: if knobs.lossy { yuy2(&pixels) } else { pixels },
        }))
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
        world.knobs().capture.stalled = ms(20)..ms(250);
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
        // A frame that comes again before the deadline ends the wait.
        assert_eq!(capture.next_frame(ms(400)), frame(25));
        assert_eq!(world.now(), ms(250));
        // A display that never showed anything has no last number.
        let (world, mut capture) = bench();
        world.knobs().capture.stalled = ms(0)..Nanos(u64::MAX);
        assert_eq!(capture.next_frame(ms(30)), none(ms(30), None));
    }

    #[test]
    fn a_lost_signal_is_told_from_a_missing_frame() {
        let (world, mut capture) = bench();
        world.knobs().capture.no_signal = ms(15)..ms(125);
        assert_eq!(capture.next_frame(ms(100)), frame(0));
        assert_eq!(capture.next_frame(ms(100)), frame(1));
        assert_eq!(capture.capabilities().unwrap().signal, Signal::Locked);
        // The signal is still there at this deadline, and gone at the next.
        let none = Captured::NoNewFrame {
            at: ms(14),
            last: Some(1),
        };
        assert_eq!(capture.next_frame(ms(14)), Ok(none));
        let lost = |at, last| Ok(Captured::SignalLost { at, last });
        assert_eq!(capture.next_frame(ms(100)), lost(ms(100), Some(1)));
        assert_eq!(capture.capabilities().unwrap().signal, Signal::Lost);
        // Without a signal from the start, a wait still lasts until its
        // deadline, unless the signal comes back with a frame before that.
        assert_eq!(capture.next_frame(ms(110)), lost(ms(110), Some(1)));
        assert_eq!(capture.next_frame(ms(200)), frame(13));
        assert_eq!(world.now(), ms(130));
        assert_eq!(capture.capabilities().unwrap().signal, Signal::Locked);
        // A signal that is lost at the deadline is lost.
        world.knobs().capture.no_signal = ms(135)..ms(150);
        assert_eq!(capture.next_frame(ms(135)), lost(ms(135), Some(13)));
        assert_eq!(capture.next_frame(ms(200)), frame(15));
        // A frame that came before the signal was lost is still there.
        world.knobs().capture.no_signal = ms(165)..ms(200);
        world.wait_until(ms(170));
        assert_eq!(capture.next_frame(ms(170)), frame(16));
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
        assert_eq!(yuy2(&[255, 0, 0, 0, 0, 0]), [53, 114, 0, 192]);
        assert_eq!(yuy2(&[255, 0, 0, 255, 0, 0]), [53, 100, 53, 255]);
    }
}
