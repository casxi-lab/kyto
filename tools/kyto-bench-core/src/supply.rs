//! The samples of a stretch of the supply and what a receipt says of them
//! (`docs/bench/formats.md`, measurements in a receipt): which sample stands
//! for which period, the file that keeps them, and the mean, the smallest and
//! the largest value and the energy that they give. No verdict reads them.

use std::fmt::Write as _;

use crate::digest::Sha256;
use crate::instance::Meter;
use crate::plan::Measure;
use crate::power::{command, nanos};
use crate::receipt::{Command, Event, EventKind};
use crate::records::{Measurement, Statistics};

/// How many microvolts times microamperes times nanoseconds are a microjoule.
const ENERGY_UNIT: i128 = 1_000_000_000_000_000;

/// A sample of a meter: the time at which its last value arrived, and the
/// values that it measures.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sample {
    pub at_ns: u64,
    pub voltage_micro: Option<i64>,
    pub current_micro: Option<i64>,
}

/// A stretch of the supply while it is measured, item `planned` of an entry
/// with `meter`.
#[derive(Clone, Debug)]
pub struct Stretch<'a> {
    planned: &'a Measure,
    meter: &'a Meter,
    /// The start and the end, as far as they are known.
    bounds: (Option<u64>, Option<u64>),
    /// The first sample of each period that has one.
    samples: Vec<Sample>,
    failure: Option<String>,
}

impl<'a> Stretch<'a> {
    /// The stretch before it started.
    pub fn new(planned: &'a Measure, meter: &'a Meter) -> Self {
        let (bounds, samples, failure) = ((None, None), Vec::new(), None);
        Self {
            planned,
            meter,
            bounds,
            samples,
            failure,
        }
    }

    /// The item of the plan.
    pub fn planned(&self) -> &'a Measure {
        self.planned
    }

    /// Takes the start and the end, as
    /// [`Progress::stretch`](crate::progress::Progress::stretch) gives them.
    pub fn bound(&mut self, bounds: (Option<u64>, Option<u64>)) {
        self.bounds = bounds;
    }

    /// The period, counted from 0, in which `at_ns` lies.
    fn period(&self, at_ns: u64) -> Option<u64> {
        let since = at_ns.checked_sub(self.bounds.0?)?;
        Some(since / nanos(self.planned.period_ms))
    }

    /// When the next period without a sample begins, which can have passed;
    /// `None` when no sample is wanted: the stretch has not started, it has
    /// ended or the meter stopped.
    pub fn due(&self) -> Option<u64> {
        let from = self.bounds.0?;
        if self.bounds.1.is_some() || self.failure.is_some() {
            return None;
        }
        let last = self.samples.last().and_then(|last| self.period(last.at_ns));
        let next = last.map_or(0, |last| last + 1);
        Some(from.saturating_add(next.saturating_mul(nanos(self.planned.period_ms))))
    }

    /// Takes a sample, which is kept when it is the first of its period. A
    /// sample without a value that the meter measures stops the meter, as
    /// [`Stretch::fail`] does.
    pub fn take(&mut self, sample: Sample) {
        let Meter {
            voltage_range_micro: voltage,
            current_range_micro: current,
            ..
        } = self.meter;
        let sample = Sample {
            voltage_micro: voltage.and(sample.voltage_micro),
            current_micro: current.and(sample.current_micro),
            ..sample
        };
        if (
            sample.voltage_micro.is_some(),
            sample.current_micro.is_some(),
        ) != (voltage.is_some(), current.is_some())
        {
            return self.fail("a sample did not hold every value that the meter measures");
        }
        let last = self.samples.last().and_then(|last| self.period(last.at_ns));
        let period = self.period(sample.at_ns);
        if self.failure.is_none() && period.is_some() && period > last {
            self.samples.push(sample);
        }
    }

    /// Notes that the meter stopped, and why: the first time, as a line of
    /// text.
    pub fn fail(&mut self, detail: &str) {
        let words: Vec<&str> = detail
            .split(|c: char| c.is_control() || c.is_whitespace())
            .filter(|word| !word.is_empty())
            .collect();
        let line = match words.is_empty() {
            true => "it did not say why".into(),
            false => words.join(" "),
        };
        self.failure.get_or_insert(line);
    }

    /// What a receipt says of the stretch in a cold boot that made `events`,
    /// and the text of its samples when it has one, whose file is `file`.
    pub fn finish(self, events: &[Event], file: String) -> (Measurement, Option<String>) {
        let period = nanos(self.planned.period_ms);
        let (from_ns, to_ns) = self.bounds;
        let end = to_ns.or_else(|| cut_at(events)).unwrap_or(0);
        let periods = from_ns.map_or(0, |from| end.saturating_sub(from) / period);
        let inside = |sample: &&Sample| self.period(sample.at_ns).is_some_and(|at| at < periods);
        let kept: Vec<&Sample> = self.samples.iter().filter(inside).collect();
        let beyond = |value: Option<i64>, range: Option<i64>| {
            let reached = |(value, range): (i64, i64)| value.unsigned_abs() >= range.unsigned_abs();
            value.zip(range).is_some_and(reached)
        };
        let saturated = |sample: &&&Sample| {
            beyond(sample.voltage_micro, self.meter.voltage_range_micro)
                || beyond(sample.current_micro, self.meter.current_range_micro)
        };
        let samples = kept.len() as u64;
        let saturated = kept.iter().filter(saturated).count() as u64;
        let lost = periods - samples;
        let whole = to_ns.is_some()
            && samples > 0
            && saturated == 0
            && lost <= u64::from(self.planned.max_lost)
            && self.failure.is_none();
        let of = |value: fn(&Sample) -> Option<i64>| {
            let values: Option<Vec<i64>> = kept.iter().map(|sample| value(sample)).collect();
            values
                .filter(|_| whole)
                .and_then(|values| statistics(&values))
        };
        let voltage = of(|sample| sample.voltage_micro);
        let current = of(|sample| sample.current_micro);
        let energy_micro = voltage.and(current).map(|_| energy(&kept, period));
        let text = (samples > 0).then(|| text(&kept));
        let measurement = Measurement {
            meter: self.planned.meter.clone(),
            from_ns,
            to_ns,
            samples,
            lost,
            saturated,
            failure: self.failure,
            voltage,
            current,
            energy_micro,
            file: text.is_some().then_some(file),
            file_sha256: text.as_ref().map(|text| Sha256::of(text.as_bytes())),
        };
        (measurement, text)
    }
}

/// Where a stretch without an end is cut: at the end of the cold boot, else
/// at its last power off, else at its last event.
fn cut_at(events: &[Event]) -> Option<u64> {
    let end = |event: &&Event| matches!(event.event, EventKind::End { .. });
    let off = |event: &&Event| command(event) == Some(Command::Off);
    let end = events.iter().find(end);
    let off = || events.iter().rev().find(off);
    end.or_else(off).or(events.last()).map(|event| event.at_ns)
}

/// The mean, rounded toward zero, the smallest and the largest of `values`,
/// if there are any.
fn statistics(values: &[i64]) -> Option<Statistics> {
    let sum: i128 = values.iter().copied().map(i128::from).sum();
    Some(Statistics {
        // A mean lies between two values, so it fits.
        mean_micro: i64::try_from(sum / values.len().max(1) as i128).ok()?,
        min_micro: values.iter().copied().min()?,
        max_micro: values.iter().copied().max()?,
    })
}

/// The energy of `samples`, each for a period of `period` nanoseconds, in
/// microjoules, rounded toward zero, or the most that fits.
fn energy(samples: &[&Sample], period: u64) -> i64 {
    let power = samples.iter().map(|sample| {
        let [voltage, current] = [sample.voltage_micro, sample.current_micro]
            .map(|value| i128::from(value.unwrap_or(0)));
        voltage * current
    });
    let sum = power.fold(0, i128::saturating_add);
    let energy = sum.saturating_mul(i128::from(period)) / ENERGY_UNIT;
    i64::try_from(energy).unwrap_or(if energy < 0 { i64::MIN } else { i64::MAX })
}

/// The file of `samples`: a line for each, its time, its voltage and its
/// current, with `-` for one that the meter does not measure.
fn text(samples: &[&Sample]) -> String {
    let mut text = String::new();
    let word = |value: Option<i64>| value.map_or("-".into(), |value| value.to_string());
    for sample in samples {
        let (voltage, current) = (word(sample.voltage_micro), word(sample.current_micro));
        // Writing into a string does not fail.
        let _ = writeln!(text, "{} {voltage} {current}", sample.at_ns);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::receipt::EndReason;

    const MS: u64 = 1_000_000;

    fn planned(max_lost: u32) -> Measure {
        Measure {
            meter: "main".into(),
            from: None,
            to: None,
            period_ms: 10,
            max_lost,
        }
    }

    fn meter(voltage: Option<i64>, current: Option<i64>) -> Meter {
        Meter {
            name: "main".into(),
            device: "power_confirmation".into(),
            at: "the input".into(),
            voltage_range_micro: voltage,
            current_range_micro: current,
            averaging_ns: None,
            voltage_error_micro: None,
            voltage_error_ppm: None,
            current_error_micro: None,
            current_error_ppm: None,
            check_record_sha256: None,
        }
    }

    fn sample(at_ns: u64, voltage: i64, current: i64) -> Sample {
        Sample {
            at_ns,
            voltage_micro: Some(voltage),
            current_micro: Some(current),
        }
    }

    fn event(at_ns: u64, event: EventKind) -> Event {
        Event {
            at_ns,
            received: 0,
            event,
        }
    }

    /// What a stretch from 5 ms to `to` with `samples` gives; its measurement
    /// keeps the rules of a receipt.
    fn finished(
        max_lost: u32,
        meter: &Meter,
        to: Option<u64>,
        samples: &[Sample],
    ) -> (Measurement, Option<String>) {
        let planned = planned(max_lost);
        let mut stretch = Stretch::new(&planned, meter);
        stretch.bound((Some(5 * MS), None));
        samples.iter().for_each(|sample| stretch.take(*sample));
        stretch.bound((Some(5 * MS), to));
        let last = EventKind::ConsoleClosed {};
        let (measurement, text) = stretch.finish(&[event(38 * MS, last)], "f".into());
        let checked = measurement.check("", &planned, Some(meter), (Some(5 * MS), to), "f");
        assert_eq!(checked, Ok(()), "{measurement:?}");
        (measurement, text)
    }

    #[test]
    fn the_first_sample_of_each_whole_period_counts() {
        let meter = meter(Some(6_000_000), Some(3_000_000));
        let samples = [
            // Before the stretch, and a second one of the same period.
            sample(4 * MS, 1, 1),
            sample(5 * MS, 5_000_000, 1_000_000),
            sample(14 * MS, 9, 9),
            sample(15 * MS, 5_000_001, 1_000_001),
            sample(34 * MS, 5_000_001, -1_000_000),
            // In the last period, which is not whole.
            sample(36 * MS, 9, 9),
        ];
        let (seen, text) = finished(0, &meter, Some(44 * MS), &samples);
        assert_eq!((seen.samples, seen.lost, seen.saturated), (3, 0, 0));
        assert_eq!(
            text.as_deref(),
            Some("5000000 5000000 1000000\n15000000 5000001 1000001\n34000000 5000001 -1000000\n")
        );
        let voltage = Statistics {
            mean_micro: 5_000_000,
            min_micro: 5_000_000,
            max_micro: 5_000_001,
        };
        assert_eq!(seen.voltage, Some(voltage));
        assert_eq!(
            seen.current.map(|current| current.mean_micro),
            Some(333_333)
        );
        // 5 V times 1 A, 1 A and -1 A for 10 ms each.
        assert_eq!(seen.energy_micro, Some(50_000));
        assert_eq!(seen.file.as_deref(), Some("f"));
        let digest = text.map(|text| Sha256::of(text.as_bytes()));
        assert_eq!(seen.file_sha256, digest);
    }

    #[test]
    fn a_mean_rounds_toward_zero_and_an_energy_that_does_not_fit_is_the_most() {
        assert_eq!(statistics(&[-1, -2]).unwrap().mean_micro, -1);
        assert_eq!(statistics(&[1, 2]).unwrap().mean_micro, 1);
        assert_eq!(statistics(&[]), None);
        let most = sample(0, i64::MAX, i64::MAX);
        assert_eq!(energy(&[&most, &most, &most], 60_000 * MS), i64::MAX);
        let least = sample(0, i64::MAX, i64::MIN);
        assert_eq!(energy(&[&least, &least, &least], 60_000 * MS), i64::MIN);
        // Just under one microjoule, on either side of zero.
        let small = sample(0, 9_999, 10_000);
        assert_eq!(energy(&[&small], 10 * MS), 0);
        let small = sample(0, 9_999, -10_000);
        assert_eq!(energy(&[&small], 10 * MS), 0);
    }

    #[test]
    fn a_stretch_that_is_not_whole_or_reaches_the_range_leaves_no_mean() {
        let meter = meter(Some(6_000_000), Some(3_000_000));
        let (five, one) = (5_000_000, 1_000_000);
        for (voltage, current) in [(6_000_000, one), (-6_000_000, one), (five, -3_000_000)] {
            let samples = [sample(5 * MS, voltage, current), sample(15 * MS, five, one)];
            let (seen, text) = finished(0, &meter, Some(25 * MS), &samples);
            assert_eq!(
                (seen.saturated, seen.voltage, seen.current),
                (1, None, None)
            );
            assert_eq!(seen.energy_micro, None);
            // The file holds the saturated sample too.
            assert_eq!(text.unwrap().lines().count(), 2);
        }
        let samples = [sample(5 * MS, five, one)];
        let (seen, _) = finished(0, &meter, Some(25 * MS), &samples);
        assert_eq!((seen.samples, seen.lost, seen.voltage), (1, 1, None));
        let (seen, _) = finished(1, &meter, Some(25 * MS), &samples);
        assert!(seen.voltage.is_some() && seen.energy_micro.is_some());
        // Neither does a stretch that did not end, nor one whose meter
        // stopped, however few periods are lost.
        let (seen, _) = finished(9, &meter, None, &samples);
        assert_eq!((seen.samples, seen.lost, seen.voltage), (1, 2, None));
        let half = Sample {
            current_micro: None,
            ..sample(15 * MS, five, one)
        };
        let (seen, _) = finished(9, &meter, Some(25 * MS), &[samples[0], half]);
        assert_eq!((seen.samples, seen.lost, seen.voltage), (1, 1, None));
        assert!(seen.failure.is_some());
        let (seen, text) = finished(9, &meter, Some(25 * MS), &[]);
        assert_eq!((seen.samples, seen.lost, seen.voltage), (0, 2, None));
        assert_eq!((seen.file, seen.file_sha256, text), (None, None, None));
    }

    #[test]
    fn a_meter_gives_only_what_it_measures() {
        let current = meter(None, Some(3_000_000));
        let samples = [sample(5 * MS, 7, 1_000_000)];
        let (seen, text) = finished(0, &current, Some(15 * MS), &samples);
        assert_eq!((seen.voltage, seen.energy_micro), (None, None));
        assert!(seen.current.is_some());
        assert_eq!(text.as_deref(), Some("5000000 - 1000000\n"));
        let both = meter(Some(6_000_000), Some(3_000_000));
        let half = Sample {
            current_micro: None,
            ..samples[0]
        };
        let (seen, _) = finished(0, &both, Some(15 * MS), &[half]);
        assert_eq!((seen.samples, seen.lost), (0, 1));
        assert!(seen.failure.is_some());
    }

    #[test]
    fn a_stretch_without_an_end_is_cut_where_the_cold_boot_ended() {
        let meter = meter(None, Some(3_000_000));
        let off = EventKind::Power {
            command: Command::Off,
            relay: None,
        };
        let end = EventKind::End {
            reason: EndReason::StepTimeout,
        };
        let events = [
            event(35 * MS, end),
            event(40 * MS, off.clone()),
            event(45 * MS, off),
            event(65 * MS, EventKind::ConsoleClosed {}),
        ];
        // The end, the last of two power offs, and the last event.
        for (events, periods) in [(&events[..], 3), (&events[1..], 4), (&events[3..], 6)] {
            let planned = planned(0);
            let mut stretch = Stretch::new(&planned, &meter);
            // Nothing is due before the stretch starts, and it counts none.
            assert_eq!(stretch.due(), None);
            let (seen, _) = stretch.clone().finish(events, "f".into());
            assert_eq!((seen.from_ns, seen.samples, seen.lost), (None, 0, 0));
            stretch.bound((Some(5 * MS), None));
            assert_eq!(stretch.due(), Some(5 * MS));
            stretch.take(sample(16 * MS, 0, 1));
            assert_eq!(stretch.due(), Some(25 * MS));
            // Nor is anything due once it has ended.
            stretch.bound((Some(5 * MS), Some(20 * MS)));
            assert_eq!(stretch.due(), None);
            stretch.bound((Some(5 * MS), None));
            stretch.fail(" the bridge\nis gone ");
            stretch.fail("again");
            stretch.take(sample(26 * MS, 0, 1));
            assert_eq!(stretch.due(), None);
            let (seen, _) = stretch.finish(events, "f".into());
            assert_eq!(
                (seen.to_ns, seen.samples, seen.lost),
                (None, 1, periods - 1)
            );
            assert_eq!(seen.failure.as_deref(), Some("the bridge is gone"));
            assert_eq!(
                seen.check("", &planned, Some(&meter), (Some(5 * MS), None), "f"),
                Ok(())
            );
        }
    }
}
