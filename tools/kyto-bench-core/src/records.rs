//! What only a receipt of version 2 records (`docs/bench/formats.md`,
//! receipts of version 2): the part of a series, the devices and what they
//! can do, the pictures of the plan and the measurements of the supply, with
//! the rules that a reader checks of them. [`strip`] takes the new keys out
//! again, for a receipt of version 1.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use serde_json::Value as Json;

use crate::board::Board;
use crate::capability::{self, Capability};
use crate::digest::Sha256;
use crate::document::{check, is_line_text, is_name};
use crate::instance::{Devices, Firmware, Meter, Parameters, SIMULATED, SetBy};
use crate::observe::MarkerSeen;
use crate::plan::{Measure, Picture};
use crate::power::{command, nanos};
use crate::receipt::{Base64, Command, Event, EventKind, ReceiptError, invalid};
use crate::roles::Role;

/// The keys that only version 2 has, as paths from the receipt whose keys
/// are joined by `.`; a list stands for each of its items.
const NEW: [&str; 17] = [
    "series",
    "bench.capabilities",
    "bench.inventory_sha256",
    "bench.devices",
    "inputs.pictures",
    "inputs.instance.format_version",
    "inputs.instance.parameters.board_state",
    "inputs.instance.parameters.meters",
    "inputs.instance.parameters.capture",
    "inputs.instance.parameters.input",
    "entries.cold_boots.boot_method",
    "entries.cold_boots.display",
    "entries.cold_boots.measurements",
    "entries.cold_boots.observations.steps.inject_events",
    "entries.cold_boots.observations.steps.trace",
    "entries.cold_boots.observations.steps.region",
    "entries.cold_boots.observations.system_logs",
];

/// Takes every key that only version 2 has out of `receipt`.
pub(crate) fn strip(receipt: &mut Json) {
    fn remove(value: &mut Json, path: &str) {
        match value {
            Json::Array(items) => items.iter_mut().for_each(|item| remove(item, path)),
            Json::Object(map) => match path.split_once('.') {
                Some((key, rest)) => {
                    if let Some(value) = map.get_mut(key) {
                        remove(value, rest);
                    }
                }
                None => {
                    map.shift_remove(path);
                }
            },
            _ => {}
        }
    }
    NEW.iter().for_each(|path| remove(receipt, path));
}

/// Which part of a longer run a run is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Series {
    pub id: String,
    /// The number of this part, from 0.
    pub index: u64,
    /// How many parts the whole is to have, when that is known.
    pub count: Option<u64>,
    /// The digest of the receipt of the part before; `None` for part 0.
    pub previous_sha256: Option<Sha256>,
    /// How many runs were started as this part and left no receipt.
    pub unrecorded: u64,
}

impl Series {
    /// Part 0 of the series `id`, which is to have `count` parts when that is
    /// known; `unrecorded` runs were started as this part before.
    pub fn first(id: &str, count: Option<u64>, unrecorded: u64) -> Result<Self, ReceiptError> {
        let first = Self {
            id: id.into(),
            index: 0,
            count,
            previous_sha256: None,
            unrecorded,
        };
        first.check().map(|()| first)
    }

    /// The part after this one, whose receipt has the digest `receipt`;
    /// `unrecorded` runs were started as the next part before.
    pub fn next(&self, receipt: Sha256, unrecorded: u64) -> Result<Self, ReceiptError> {
        let next = Self {
            index: self.index.saturating_add(1),
            previous_sha256: Some(receipt),
            unrecorded,
            ..self.clone()
        };
        next.check().map(|()| next)
    }

    pub(crate) fn check(&self) -> Result<(), ReceiptError> {
        check! {
            "/series/id" => is_name(&self.id), "the id is a name";
            "/series/index" => self.count.is_none_or(|count| self.index < count),
                "the index is less than the count";
            "/series/previous_sha256" => (self.index == 0) == self.previous_sha256.is_none(),
                "every part but part 0 names the receipt before";
        }
        Ok(())
    }
}

/// The capabilities of a bench and the version of the list of their names.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Capabilities {
    pub version: u32,
    pub names: Vec<Capability>,
}

/// What a device of a bench is: one of its roles, or an instrument that only
/// measures the supply.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum DeviceRole {
    Role(Role),
    Instrument(InstrumentWord),
}

/// The word for an instrument among the roles.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum InstrumentWord {
    Meter,
}

/// How a bench tells one device of a kind from others.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BoundBy {
    UsbSerial,
    UsbPort,
}

/// A device of the bench.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeviceRecord {
    pub role: DeviceRole,
    /// The name of an instrument, `None` for a role.
    pub name: Option<String>,
    pub kind: String,
    pub model: String,
    pub firmware: Option<Firmware>,
    pub bound_by: Option<BoundBy>,
}

impl DeviceRecord {
    /// The devices of `devices` in the order of the format: those of the
    /// roles, then the instruments. `bound` says how the device whose local
    /// table is `<role>` or `meters.<name>` is bound.
    pub fn list(devices: &Devices, bound: impl Fn(&str) -> Option<BoundBy>) -> Vec<Self> {
        let roles = Role::ALL.into_iter().filter_map(|role| {
            let device = devices.device(role)?;
            Some(Self {
                role: DeviceRole::Role(role),
                name: None,
                kind: device.kind.clone(),
                model: device.model.clone(),
                firmware: device.firmware.clone(),
                bound_by: bound(role.name()),
            })
        });
        let instruments = devices.meters.iter().map(|instrument| Self {
            role: DeviceRole::Instrument(InstrumentWord::Meter),
            name: Some(instrument.name.clone()),
            kind: instrument.kind.clone(),
            model: instrument.model.clone(),
            firmware: instrument.firmware.clone(),
            bound_by: bound(&format!("meters.{}", instrument.name)),
        });
        roles.chain(instruments).collect()
    }
}

/// Whether `devices` has a device of `role`.
pub(crate) fn has_role(devices: &[DeviceRecord], role: Role) -> bool {
    let is = |device: &DeviceRecord| device.role == DeviceRole::Role(role);
    devices.iter().any(is)
}

/// Checks the recorded `devices` and `capabilities` of a bench for `board`,
/// with the recorded `parameters` and whether it is said to be `simulated`.
pub(crate) fn check_bench(
    devices: &[DeviceRecord],
    capabilities: &Capabilities,
    simulated: bool,
    parameters: &Parameters,
    board: &Board,
) -> Result<(), ReceiptError> {
    let place = |device: &DeviceRecord| match device.role {
        DeviceRole::Role(role) => role as usize,
        DeviceRole::Instrument(_) => Role::ALL.len(),
    };
    let given = devices.iter().filter_map(|device| device.name.as_ref());
    let names: BTreeSet<_> = given.clone().collect();
    let distinct = names.len() == given.count();
    let instrument = |device: &DeviceRecord| matches!(device.role, DeviceRole::Instrument(_));
    let confirmation = Role::PowerConfirmation.name();
    let named = |device: &DeviceRecord| match &device.name {
        Some(name) => instrument(device) && is_name(name) && name != confirmation,
        None => !instrument(device),
    };
    let ordered = devices.windows(2).all(|pair| {
        place(&pair[0]) < place(&pair[1]) || (instrument(&pair[0]) && instrument(&pair[1]))
    });
    let has = |role| has_role(devices, role);
    let texts = |device: &DeviceRecord| {
        let version = device.firmware.as_ref().map(|firmware| &firmware.version);
        is_name(&device.kind)
            && is_line_text(&device.model)
            && version.is_none_or(|version| is_line_text(version))
    };
    let held = capability::held(board, parameters, has);
    let measures = |meter: &Meter| meter.device == confirmation || names.contains(&&meter.device);
    let mut signals = parameters.board_state.iter();
    let by_tool = signals.any(|signal| signal.set_by == SetBy::Tool);
    check! {
        "/bench/devices" => ordered && Role::REQUIRED.into_iter().all(has),
            "the devices of the roles in order, those that every bench has among them, then the instruments";
        "/bench/devices" => distinct && devices.iter().all(named), "each instrument has a name of its own and no role has one";
        "/bench/devices" => devices.iter().all(texts), "a kind is a name, a model and a firmware version are lines of text";
        "/bench/devices" => !by_tool || has(Role::BootControl), "the tool sets a signal only with the role boot_control";
        "/bench/devices" => has(Role::Capture) == parameters.capture.is_some()
            && has(Role::Input) == parameters.input.is_some(),
            "the parameters of a capture device and of an injector go with their roles";
        "/inputs/instance/parameters/meters" => parameters.meters.iter().all(measures),
            "each meter is on a device of the bench";
        "/bench/simulated" => simulated == devices.iter().any(|device| device.kind == SIMULATED),
            "whether a device is simulated";
        "/bench/capabilities/version" => capabilities.version == capability::VERSION,
            "a version of the list that this tool knows";
        "/bench/capabilities/names" => capabilities.names == held,
            "what the devices, the parameters and the board description give";
    }
    Ok(())
}

/// A picture of the run plan with its pixels: red, green and blue of each.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PictureRecord {
    pub name: String,
    pub sha256: Sha256,
    pub width: u32,
    pub height: u32,
    pub pixels_base64: Base64,
}

impl PictureRecord {
    /// The record of `picture`, whose file holds `pixels`.
    pub fn new(picture: &Picture, pixels: Vec<u8>) -> Self {
        Self {
            name: picture.name.clone(),
            sha256: picture.sha256.clone(),
            width: picture.width,
            height: picture.height,
            pixels_base64: Base64(pixels),
        }
    }

    /// Whether this is the record of `picture` and holds its pixels.
    pub(crate) fn is_of(&self, picture: &Picture) -> bool {
        let pixels = &self.pixels_base64.0;
        self == &Self::new(picture, pixels.clone()) && picture.is(pixels)
    }
}

/// The mean, the smallest and the largest of the samples of a quantity.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Statistics {
    pub mean_micro: i64,
    pub min_micro: i64,
    pub max_micro: i64,
}

/// What a meter measured over a stretch of a cold boot.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Measurement {
    pub meter: String,
    /// The start and the end of the stretch.
    pub from_ns: Option<u64>,
    pub to_ns: Option<u64>,
    /// How many periods have a sample, how many have none, and how many
    /// samples are at or above the range of the meter.
    pub samples: u64,
    pub lost: u64,
    pub saturated: u64,
    /// Why the meter stopped, if it did.
    pub failure: Option<String>,
    pub voltage: Option<Statistics>,
    pub current: Option<Statistics>,
    pub energy_micro: Option<i64>,
    /// The file of the samples, beside the receipt.
    pub file: Option<String>,
    pub file_sha256: Option<Sha256>,
}

/// The start and the end of the stretch of the supply that `measure` names in
/// a cold boot with `events`, where `line` gives the first complete line of a
/// marker that starts at an offset or after: from the power on or the first
/// line of `from`, to the end of the cold boot or the first line of `to` that
/// starts after that.
pub fn stretch<'a>(
    measure: &Measure,
    events: &[Event],
    line: impl Fn(&str, u64) -> Option<&'a MarkerSeen>,
) -> (Option<u64>, Option<u64>) {
    let find = |is: fn(&Event) -> bool| events.iter().find(|event| is(event));
    let (from, after) = match &measure.from {
        None => {
            let on = find(|event| command(event) == Some(Command::On));
            (on.map(|on| on.at_ns), on.map_or(0, |on| on.received))
        }
        Some(name) => {
            let first = line(name, 0);
            let after = first.map_or(0, |first| first.line.saturating_add(1));
            (first.map(|first| first.at_ns), after)
        }
    };
    let to = from.and_then(|_| match &measure.to {
        None => find(|event| matches!(event.event, EventKind::End { .. })).map(|end| end.at_ns),
        Some(name) => line(name, after).map(|line| line.at_ns),
    });
    (from, to)
}

/// The name of the file of the samples of item `item` of `measure` in cold
/// boot `cold_boot` of entry `entry`.
pub fn samples_file(entry: usize, cold_boot: usize, item: usize) -> String {
    format!("supply-{entry}-{cold_boot}-{item}.txt")
}

impl Measurement {
    /// Checks that this is a measurement of `planned` with `meter` over the
    /// stretch `bounds`, whose file is `file`: its values are `null` exactly
    /// when the stretch, the samples or the meter do not give them.
    pub(crate) fn check(
        &self,
        at: &str,
        planned: &Measure,
        meter: Option<&Meter>,
        (from, to): (Option<u64>, Option<u64>),
        file: &str,
    ) -> Result<(), ReceiptError> {
        let at = |key: &str| format!("{at}/{key}");
        let bounds = from.zip(to);
        let whole = bounds.is_some()
            && self.samples > 0
            && self.saturated == 0
            && self.lost <= u64::from(planned.max_lost)
            && self.failure.is_none();
        let ranges = meter.map(|meter| (meter.voltage_range_micro, meter.current_range_micro));
        let (voltage, current) = ranges.unwrap_or_default();
        let (voltage, current) = (voltage.is_some() && whole, current.is_some() && whole);
        let periods = bounds.map(|(from, to)| to.saturating_sub(from) / nanos(planned.period_ms));
        check! {
            at("meter") => self.meter == planned.meter && meter.is_some(), "the meter of the plan's item";
            at("from_ns") => self.from_ns == from, "the start of the stretch, null when it did not come";
            at("to_ns") => self.to_ns == to, "the end of the stretch, null when it did not come";
            at("samples") => from.is_some() || (self.samples == 0 && self.lost == 0),
                "a stretch that did not start has no period";
            at("samples") => periods.is_none_or(|periods| self.samples.checked_add(self.lost) == Some(periods)),
                "each whole period of the stretch has a sample or lost it";
            at("saturated") => self.saturated <= self.samples, "at most the samples";
            at("failure") => self.failure.as_deref().is_none_or(is_line_text), "a line of text";
            at("voltage") => self.voltage.is_some() == voltage, GIVEN;
            at("current") => self.current.is_some() == current, GIVEN;
            at("energy_micro") => self.energy_micro.is_some() == (voltage && current), GIVEN;
            at("file") => self.file.as_deref() == (self.samples > 0).then_some(file),
                "the file of the samples, when there is one";
            at("file_sha256") => self.file.is_some() == self.file_sha256.is_some(), "the digest of the file";
        }
        Ok(())
    }
}

const GIVEN: &str = "given exactly when the stretch, its samples and the meter give it";

/// Where the console output has a copy of the record that the system under
/// test keeps of itself: the event that asked for it, and its first and last
/// lines, each `None` when it did not come.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SystemLogSeen {
    pub request_event: usize,
    pub from_line: Option<u64>,
    pub to_line: Option<u64>,
}

/// Whether only version 2 has `event`.
pub(crate) fn is_new(event: &Event) -> bool {
    match &event.event {
        EventKind::Power { .. }
        | EventKind::Reading { .. }
        | EventKind::ConsoleReady {}
        | EventKind::ConsoleClosed {}
        | EventKind::Send { .. }
        | EventKind::Switch { .. } => false,
        EventKind::End { reason } => reason.is_new(),
        EventKind::DeviceError { role, .. } => role.is_new(),
        EventKind::SetSignal { .. }
        | EventKind::CaptureReady {}
        | EventKind::DisplaySignal { .. }
        | EventKind::DeliveryReady {}
        | EventKind::UsbLoad { .. }
        | EventKind::Attach { .. }
        | EventKind::Detach { .. }
        | EventKind::Inject { .. }
        | EventKind::AwaitRegion { .. }
        | EventKind::LogRequest { .. } => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::instance::Instance;
    use crate::plan::RunPlan;

    const INSTANCE: &str = include_str!("../../kyto-bench/tests/data/version-2/instance.toml");
    const PLAN: &str = include_str!("../../kyto-bench/tests/data/version-2/run-plan.toml");

    #[test]
    fn a_stretch_ends_at_the_first_line_after_the_one_that_starts_it() {
        let plan = RunPlan::parse(PLAN).unwrap();
        let line = |name: &str, line: u64, at_ns: u64| MarkerSeen {
            name: name.into(),
            line,
            at_ns,
        };
        let markers = [
            line("halted", 0, 1),
            line("ready", 8, 2),
            line("ready", 15, 3),
            line("halted", 22, 4),
        ];
        let mut planned = plan.entries[0].measure[1].clone();
        let first = |name: &str, from: u64| {
            let mut markers = markers.iter();
            markers.find(|marker| marker.name == name && marker.line >= from)
        };
        let on = Event {
            at_ns: 2,
            received: 8,
            event: EventKind::Power {
                command: Command::On,
                relay: None,
            },
        };
        let bounds = |planned: &Measure| stretch(planned, std::slice::from_ref(&on), first);
        assert_eq!(bounds(&planned), (Some(2), Some(4)));
        planned.to = planned.from.clone();
        assert_eq!(bounds(&planned), (Some(2), Some(3)));
        planned.from = Some("record".into());
        assert_eq!(bounds(&planned), (None, None));
        // From the power on, a line that came before it is not the end.
        (planned.from, planned.to) = (None, Some("halted".into()));
        assert_eq!(bounds(&planned), (Some(2), Some(4)));
    }

    #[test]
    fn a_stretch_that_did_not_start_has_no_period() {
        let (plan, instance) = (
            RunPlan::parse(PLAN).unwrap(),
            Instance::parse(INSTANCE).unwrap(),
        );
        let planned = &plan.entries[0].measure[1];
        let mut meters = instance.parameters().meters.iter();
        let meter = meters.find(|meter| meter.name == planned.meter);
        let checked = |samples: u64, lost: u64| {
            let file = "supply-0-0-1.txt";
            let some = samples > 0;
            let seen = Measurement {
                meter: planned.meter.clone(),
                from_ns: None,
                to_ns: None,
                samples,
                lost,
                saturated: 0,
                failure: None,
                voltage: None,
                current: None,
                energy_micro: None,
                file: some.then(|| file.into()),
                file_sha256: some.then(|| Sha256::of(b"")),
            };
            seen.check("", planned, meter, (None, None), file)
        };
        assert_eq!(checked(0, 0), Ok(()));
        for (samples, lost) in [(1, 0), (0, 1), (1, u64::MAX), (u64::MAX, 1)] {
            let found = checked(samples, lost);
            assert!(
                matches!(&found, Err(ReceiptError::Invalid { at, .. }) if at == "/samples"),
                "{samples} {lost}: {found:?}"
            );
        }
    }
}
