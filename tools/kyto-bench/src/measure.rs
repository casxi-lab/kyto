//! The measurements of a cold boot: it takes a sample of each stretch of the
//! supply that the entry names whenever one is due, between the other things
//! that the run does. A meter that fails stops its own stretch and nothing
//! else.

use kyto_bench_core::instance::Meter;
use kyto_bench_core::plan::{Entry, Measure};
use kyto_bench_core::progress::Progress;
use kyto_bench_core::receipt::Event;
use kyto_bench_core::records::{Measurement, samples_file};
use kyto_bench_core::supply::Stretch;

use crate::device::Nanos;
use crate::env::Bench;

/// The file of the samples of a stretch: its name and its text.
pub type SamplesFile = (String, String);

/// The stretches of a cold boot, in the order of the plan.
pub struct Measuring<'a>(Vec<Stretch<'a>>);

impl<'a> Measuring<'a> {
    /// The stretches of `entry` on `bench`, whose instance configuration has
    /// `meters`, before the cold boot. The plan was checked: the configuration
    /// has every meter that it names. One that the bench did not find has
    /// failed from the start.
    pub fn new(entry: &'a Entry, meters: &'a [Meter], bench: &Bench) -> Self {
        let stretch = |planned: &'a Measure| {
            let named = |meter: &&Meter| meter.name == planned.meter;
            let mut stretch = Stretch::new(planned, meters.iter().find(named)?);
            if !bench.meters.contains_key(&planned.meter) {
                stretch.fail("the bench did not find this meter");
            }
            Some(stretch)
        };
        Self(entry.measure.iter().filter_map(stretch).collect())
    }

    /// Whether the entry measures anything.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Takes the starts and the ends that `progress` shows.
    pub fn bound(&mut self, progress: &Progress<'_>) {
        for stretch in &mut self.0 {
            stretch.bound(progress.stretch(stretch.planned()));
        }
    }

    /// Takes each sample that is due by `now` with the meters of `bench`.
    pub fn sample(&mut self, bench: &mut Bench, now: Nanos) {
        let due = |stretch: &&mut Stretch<'_>| stretch.due().is_some_and(|due| due <= now.0);
        for stretch in self.0.iter_mut().filter(due) {
            // A meter that is not there has failed: none of its samples is due.
            let Some(meter) = bench.meters.get_mut(&stretch.planned().meter) else {
                continue;
            };
            match meter.sample() {
                Ok(Some(sample)) => stretch.take(sample),
                Ok(None) => {}
                Err(detail) => stretch.fail(&detail),
            }
        }
    }

    /// When the next sample is due.
    pub fn due(&self) -> Option<Nanos> {
        self.0.iter().filter_map(Stretch::due).min().map(Nanos)
    }

    /// What the receipt says of each stretch in cold boot `number` of entry
    /// `index`, which made `events` and which `progress` shows, and the files
    /// of their samples.
    pub fn finish(
        mut self,
        progress: &Progress<'_>,
        events: &[Event],
        index: usize,
        number: usize,
    ) -> (Vec<Measurement>, Vec<SamplesFile>) {
        self.bound(progress);
        let mut files = Vec::new();
        let finished = self.0.into_iter().enumerate().map(|(item, stretch)| {
            let name = samples_file(index, number, item);
            let (measurement, text) = stretch.finish(events, name.clone());
            files.extend(text.map(|text| (name, text)));
            measurement
        });
        (finished.collect(), files)
    }
}
