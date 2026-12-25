//! Runs with the documents of version 2 (`tests/data/version-2`) on simulated
//! devices, each one call of the command line that the binary calls: a run
//! that fills every new key of a receipt, one that leaves every one of them
//! empty, and what a device that fails, a board that does not answer and an
//! option of `run` make of a run. The simulated board shows a field on its
//! display that a key changes. Every time is one of the bench clock.

use std::cell::RefCell;
use std::collections::{BTreeSet, VecDeque};
use std::ffi::OsString;
use std::fs;
use std::ops::Range;
use std::panic::{self, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI32, AtomicU64, Ordering};

use kyto_bench::cli;
use kyto_bench::device::{
    Answer, CaptureCapabilities, Captured, Clock, Console, DeviceError, DisplayCapture, Doubt,
    Frame, Key, KeyInjector, LinkSaid, Measurement, MeterConfirm, Nanos, PixelFormat, PowerConfirm,
    PowerState, Quantity, Received, Report, Sample, SignalSeen, SupplyMeter, Word,
};
use kyto_bench::env::{self, Bench, Env, Interrupt};
use kyto_bench::sim::{
    Knobs, ON_CURRENT_MICRO, ON_MICRO, Picture, Responder, Script, ScriptProvider, SimCapture,
    SimConsole, SimInjector, SimSupplyMeter, SimWorld,
};
use kyto_bench_core::board::{Board, Level, RASPBERRY_PI_5};
use kyto_bench_core::digest::Sha256;
use kyto_bench_core::instance::{Instance, Role};
use kyto_bench_core::public::PublicReceipt;
use kyto_bench_core::receipt::{
    ColdBootRecord, Command, EndReason, Event, EventKind, KeyAction, Outcome, Receipt, Taken,
    UsbLoad, UsbState, Verdict,
};
use kyto_bench_core::records::BoundBy;
use kyto_bench_core::rejudge::rejudge;

const BOARD: &str = include_str!("data/version-2/board.toml");
const INSTANCE: &str = include_str!("data/version-2/instance.toml");
const PLAN: &str = include_str!("data/version-2/run-plan.toml");

const MS: u64 = 1_000_000;

/// The size of a frame.
const WIDTH: usize = 640;
const HEIGHT: usize = 480;

/// The brightness of the background, of the field before a key, of the field
/// that the key shows, and of the picture that the field is compared with.
const GREY: u8 = 30;
const OLD: u8 = 60;
const NEW: u8 = 200;
const PICTURE: u8 = 203;

/// The usage of the key that changes the field, and how long the board takes
/// to show it.
const ONE: u16 = 0x1E;
const DRAWS: u64 = 40 * MS;

/// An entry that boots over the network and is measured, for the set of
/// documents.
const NETWORK: &str = "\n[[entries]]\nname = \"net\"\npayload_dir = \"keys\"\n\
    payload = [{ name = \"board-b.dtb\", sha256 = \"PAYLOAD\" }]\ncold_boots = 1\n\
    boot_timeout_ms = 1000\nend = { marker = \"board.handoff\" }\nsends = false\n\
    expect = [{ marker = \"board.net\", count = 1 }]\n\
    measure = [{ meter = \"running\", period_ms = 100 }]\n";

/// The payload of the entries.
const PAYLOAD: &[u8] = b"a device tree";

const fn ms(ms: u64) -> Nanos {
    Nanos::from_millis(ms)
}

/// `text` with `from`, which occurs exactly once, replaced by `to`.
#[track_caller]
fn edited(text: &str, from: &str, to: &str) -> String {
    assert_eq!(text.matches(from).count(), 1, "{from:?} is there once");
    text.replacen(from, to, 1)
}

/// The pixels of the field or of a picture of it, all of one brightness.
fn field(brightness: u8) -> Vec<u8> {
    vec![brightness; 3 * 400 * 48]
}

/// A frame with the cells of the plan's pattern in the region `code` and
/// `brightness` in the region `field`.
fn frame(brightness: u8) -> Vec<u8> {
    let mut bytes = vec![GREY; 3 * WIDTH * HEIGHT];
    let mut fill = |x: usize, y: usize, width: usize, height: usize, value: u8| {
        for row in y..y + height {
            let start = 3 * (row * WIDTH + x);
            bytes[start..start + 3 * width].fill(value);
        }
    };
    for (cell, digit) in "01011010".bytes().enumerate() {
        let value = if digit == b'1' { 255 } else { 0 };
        fill(16 * (cell % 4), 16 * (cell / 4), 16, 16, value);
    }
    fill(40, 400, 400, 48, brightness);
    bytes
}

/// What the display of the board on `world` shows: the field changes for good
/// once the board has had [`DRAWS`] after it took the key [`ONE`].
fn picture(world: &SimWorld) -> Picture {
    let world = world.clone();
    Box::new(move |_, at| {
        let shown = world.key_reports().iter().any(|(taken, keys)| {
            keys.iter().any(|key| key.usage == ONE) && taken.0 + DRAWS <= at.0
        });
        frame(if shown { NEW } else { OLD })
    })
}

fn chunk(at: u64, line: &str) -> (Nanos, Vec<u8>) {
    (ms(at), format!("{line}\r\n").into_bytes())
}

/// The console output of the board: a boot over USB at every odd power on,
/// one over the network at every even one.
fn script() -> ScriptProvider {
    Box::new(|power_on, _| {
        let network = Script {
            chunks: vec![
                chunk(1, "syn rom v3"),
                chunk(2, "syn boot via net code=7"),
                chunk(3, "syn got rack-a/board-b.dtb size 13"),
                chunk(300, "syn handoff"),
            ],
            responders: Vec::new(),
        };
        let answer = |trigger: &str, bytes: &str| Responder {
            trigger: trigger.into(),
            delay: ms(1),
            bytes: bytes.into(),
        };
        let usb = Script {
            chunks: vec![
                chunk(1, "syn waits for usb"),
                chunk(300, "ready"),
                chunk(1500, "key seq=7"),
                chunk(2500, "ready"),
            ],
            responders: vec![
                answer("?\r", "STATS seq=1\r\n"),
                answer("record\r", "record begins\r\nrecord ends\r\nhalted\r\n"),
            ],
        };
        if power_on % 2 == 0 { network } else { usb }
    })
}

/// What a test changes on a bench.
type Change = Box<dyn FnOnce(&mut Bench)>;

/// Surroundings whose bench has a simulated device for each role and meter of
/// the instance configuration, on `world`, but for what `change` changes.
struct TestEnv {
    world: SimWorld,
    boards: [&'static str; 2],
    script: RefCell<Option<ScriptProvider>>,
    change: RefCell<Option<Change>>,
    said: RefCell<Vec<String>>,
}

impl TestEnv {
    /// The surroundings with the knobs that `set` sets.
    fn new(set: impl FnOnce(&mut Knobs)) -> Self {
        let world = SimWorld::new();
        world.knobs().loader.takes = ms(20);
        set(&mut world.knobs());
        Self {
            world,
            boards: [RASPBERRY_PI_5, BOARD],
            script: RefCell::new(Some(script())),
            change: RefCell::default(),
            said: RefCell::default(),
        }
    }
}

impl Env for TestEnv {
    fn open_bench(&self, _: &Board, instance: &Instance, _: &Path) -> Result<Bench, String> {
        let script = self.script.borrow_mut().take().ok_or("the bench is open")?;
        let picture = picture(&self.world);
        let mut bench = env::simulated_as(&self.world, script, instance, picture);
        if let Some(change) = self.change.borrow_mut().take() {
            change(&mut bench);
        }
        Ok(bench)
    }

    fn boards(&self) -> &[&'static str] {
        &self.boards
    }

    fn say(&self, message: &str) {
        self.said.borrow_mut().push(message.into());
    }
}

/// The files of a run in the scratch directory of a test.
struct Files {
    dir: PathBuf,
}

impl Files {
    /// The set of documents with `plan` and `instance` made of it, and the
    /// payload and the picture that the plan names.
    fn new(name: &str, plan: &str, instance: &str) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("version-2")
            .join(name);
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("payload/keys")).unwrap();
        fs::write(dir.join("payload/keys/board-b.dtb"), PAYLOAD).unwrap();
        fs::write(dir.join("payload/field-one.rgb"), field(PICTURE)).unwrap();
        fs::write(dir.join("plan.toml"), plan).unwrap();
        fs::write(dir.join("instance.toml"), instance).unwrap();
        Self { dir }
    }

    /// One call of `kyto-bench run` into the directory `out`, with `options`.
    fn run(&self, out: &str, options: &[&str], env: &TestEnv) -> Ran {
        let paths = [
            ("--plan", "plan.toml"),
            ("--instance", "instance.toml"),
            ("--payload-root", "payload"),
            ("--out", out),
        ];
        let mut line: Vec<OsString> = vec!["kyto-bench".into(), "run".into()];
        for (name, path) in paths {
            line.extend([name.into(), self.dir.join(path).into()]);
        }
        line.extend(options.iter().map(OsString::from));
        let status = cli::run(line, env);
        let out = self.dir.join(out);
        Ran { status, out }
    }
}

/// What a run left in its output directory.
struct Ran {
    status: u8,
    out: PathBuf,
}

impl Ran {
    /// The receipt, which is read, re-derives to itself and has a public
    /// version.
    fn receipt(&self) -> Receipt {
        let receipt = Receipt::parse(&fs::read(self.out.join("receipt.json")).unwrap()).unwrap();
        assert_eq!(rejudge(&receipt).unwrap(), receipt);
        let public = fs::read(self.out.join("receipt.public.json")).unwrap();
        PublicReceipt::parse(&public).unwrap();
        receipt
    }
}

/// The plan of the set of documents with the digests of the payload, of the
/// field that the key shows and of the picture.
fn plan() -> String {
    let empty = Sha256::of(b"");
    let edits = [
        ("file = \"field-one.rgb\"\n", field(PICTURE)),
        ("name = \"board-b.dtb\", ", PAYLOAD.to_vec()),
        ("method = \"exact\", ", field(NEW)),
    ];
    edits
        .iter()
        .fold(PLAN.to_string(), |text, (before, bytes)| {
            let from = format!("{before}sha256 = \"{empty}\"");
            edited(
                &text,
                &from,
                &format!("{before}sha256 = \"{}\"", Sha256::of(bytes)),
            )
        })
}

/// The instance configuration of the set of documents with the digest of the
/// picture that the simulated capture device shows by itself.
fn instance() -> String {
    let own = Sha256::of(&[SimCapture::OWN_PICTURE; 3 * 8 * 8]);
    let part = "width = 8, height = 8, sha256 = ";
    let from = format!("{part}\"{}\"", Sha256::of(b""));
    edited(INSTANCE, &from, &format!("{part}\"{own}\""))
}

/// The steps of the plan of the set of documents replaced by `steps`, with
/// the keys of its entry that need the others left out.
fn plan_of(steps: &str) -> String {
    let plan = plan();
    let from = plan.find("steps = [").unwrap();
    let to = plan.find("measure = [").unwrap();
    let text = [&plan[..from], "steps = [\n", steps, "]\n", &plan[to..]].concat();
    edited(&text, "after_failed_step = \"continue\"\n", "")
}

/// The one cold boot of a run of `plan` with `instance` and the knobs that
/// `set` sets, with the receipt and the exit status of the run.
fn boot(
    name: &str,
    plan: &str,
    instance: &str,
    set: impl FnOnce(&mut Knobs),
) -> (ColdBootRecord, Receipt, u8) {
    let ran = Files::new(name, plan, instance).run("out", &[], &TestEnv::new(set));
    let receipt = ran.receipt();
    let [cold_boot] = &receipt.entries[0].cold_boots[..] else {
        panic!("one cold boot: {receipt:?}");
    };
    (cold_boot.clone(), receipt, ran.status)
}

/// The checks of `cold_boot` that did not pass.
fn failures(cold_boot: &ColdBootRecord) -> Vec<(&str, &str, Outcome)> {
    let checks = cold_boot.checks.iter();
    let failed = checks.filter(|check| check.result != Outcome::Pass);
    failed
        .map(|check| (&check.rule[..], &check.subject[..], check.result))
        .collect()
}

fn end(cold_boot: &ColdBootRecord) -> Option<EndReason> {
    let mut events = cold_boot.events.iter();
    events.find_map(|event| match event.event {
        EventKind::End { reason } => Some(reason),
        _ => None,
    })
}

/// The names of `events` in receipts.
fn names(events: &[Event]) -> Vec<String> {
    let kind = |event: &Event| format!("{:?}", event.event);
    let name = |text: String| text.split([' ', '{']).next().unwrap().to_string();
    events.iter().map(kind).map(name).collect()
}

fn is_power_on(event: &Event) -> bool {
    matches!(
        event.event,
        EventKind::Power {
            command: Command::On,
            ..
        }
    )
}

fn powered(cold_boot: &ColdBootRecord) -> bool {
    cold_boot.events.iter().any(is_power_on)
}

/// How long after the power on `cold_boot` ended.
fn lasted(cold_boot: &ColdBootRecord) -> u64 {
    let at = |is: fn(&Event) -> bool| cold_boot.events.iter().find(|event| is(event));
    let end = at(|event| matches!(event.event, EventKind::End { .. }));
    end.unwrap().at_ns - at(is_power_on).unwrap().at_ns
}

/// The devices of `cold_boot` that failed and what the receipt says of it.
fn broken(cold_boot: &ColdBootRecord) -> Vec<(Role, &str)> {
    let events = cold_boot.events.iter();
    let failed = events.filter_map(|event| match &event.event {
        EventKind::DeviceError { role, detail } => Some((*role, &detail[..])),
        _ => None,
    });
    failed.collect()
}

/// The keys of a receipt that only version 2 has, and the events.
const NEW_KEYS: [&str; 19] = [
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
    "start.events",
    "entries.cold_boots.boot_method",
    "entries.cold_boots.display",
    "entries.cold_boots.measurements",
    "entries.cold_boots.events",
    "entries.cold_boots.observations.steps.inject_events",
    "entries.cold_boots.observations.steps.trace",
    "entries.cold_boots.observations.steps.region",
    "entries.cold_boots.observations.system_logs",
];

/// The paths of the keys of the receipt `text` that hold nothing somewhere,
/// and of those that hold something somewhere; a list stands for its items. A
/// receipt has one key a line, indented by its depth.
fn sorted_keys(text: &str) -> [BTreeSet<String>; 2] {
    let mut seen = [BTreeSet::new(), BTreeSet::new()];
    // The keys that the line stands below, each with its indentation.
    let mut above: Vec<(usize, &str)> = Vec::new();
    for line in text.lines() {
        let item = line.trim_start();
        let depth = line.len() - item.len();
        above.retain(|(of, _)| *of < depth);
        let pair = item
            .strip_prefix('"')
            .and_then(|item| item.split_once("\": "));
        let is_key = |key: &str| key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
        let Some((key, value)) = pair.filter(|(key, _)| is_key(key)) else {
            continue;
        };
        above.push((depth, key));
        let path: Vec<&str> = above.iter().map(|(_, key)| *key).collect();
        let holds = !matches!(value.trim_end_matches(','), "null" | "[]");
        seen[usize::from(holds)].insert(path.join("."));
    }
    seen
}

#[test]
fn a_run_with_every_new_key_filled_passes_and_writes_its_samples() {
    let plan = plan() + &NETWORK.replace("PAYLOAD", Sha256::of(PAYLOAD).as_str());
    let files = Files::new("every-key", &plan, &instance());
    let answers = |knobs: &mut Knobs| knobs.tftp.answers = Some(true);
    let first = files.run(
        "0",
        &["--series", "endurance", "--count", "3"],
        &TestEnv::new(answers),
    );
    // The meter stops while the board boots over the network.
    let on = first.receipt().entries[1].cold_boots[0].events.clone();
    let on = on.iter().position(is_power_on).map(|index| on[index].at_ns);
    let env = TestEnv::new(|knobs| {
        answers(knobs);
        knobs.meter.stops_at = on.map(|on| Nanos(on + 150 * MS));
    });
    let before = files.dir.join("0/receipt.json");
    let options = ["--after", before.to_str().unwrap(), "--unrecorded", "1"];
    let ran = files.run("1", &options, &env);
    let receipt = ran.receipt();
    let failed: Vec<_> = receipt
        .entries
        .iter()
        .flat_map(|e| &e.cold_boots)
        .map(failures)
        .collect();
    assert_eq!(failed, [[], []], "{:?}", env.said.borrow());
    assert_eq!((first.status, ran.status), (cli::PASS, cli::PASS));

    // The series, whose first part names no receipt before it.
    let part = |receipt: &Receipt| receipt.series.clone().unwrap();
    let (zero, one) = (part(&first.receipt()), part(&receipt));
    assert_eq!(
        (zero.index, zero.previous_sha256, zero.unrecorded),
        (0, None, 0)
    );
    assert_eq!(
        (&one.id[..], one.index, one.count),
        ("endurance", 1, Some(3))
    );
    let digest = Sha256::of(&fs::read(&before).unwrap());
    assert_eq!((one.previous_sha256, one.unrecorded), (Some(digest), 1));

    // The bench and the pictures.
    let bench = &receipt.bench;
    assert_eq!(bench.capabilities.names.len(), 10);
    assert!(bench.inventory_sha256.is_some());
    assert_eq!(bench.devices.len(), 9);
    let bound = bench.devices.iter().filter_map(|device| device.bound_by);
    let bound: Vec<BoundBy> = bound.collect();
    assert!(bound.contains(&BoundBy::UsbSerial) && bound.contains(&BoundBy::UsbPort));
    assert_eq!(receipt.inputs.pictures[0].pixels_base64.0, field(PICTURE));

    // Every new key, and every key of an event but the relay of a simulated
    // switch, holds something somewhere.
    let text = fs::read_to_string(ran.out.join("receipt.json")).unwrap();
    let [empty, filled] = &sorted_keys(&text);
    let new = |path: &&String| {
        let mut keys = NEW_KEYS.iter().filter_map(|key| path.strip_prefix(*key));
        let below = keys.any(|rest| rest.is_empty() || rest.starts_with('.'));
        below && !path.ends_with(".relay")
    };
    let never: Vec<&String> = empty.difference(filled).filter(new).collect();
    assert!(never.is_empty(), "{never:?}");
    for key in NEW_KEYS {
        assert!(filled.contains(key), "{key}");
    }

    // Every new event is there.
    let entries = &receipt.entries;
    let cold_boots = [&entries[0].cold_boots[0], &entries[1].cold_boots[0]];
    let mut seen = names(&receipt.start.events);
    cold_boots
        .iter()
        .for_each(|cold_boot| seen.extend(names(&cold_boot.events)));
    for name in [
        "SetSignal",
        "CaptureReady",
        "DisplaySignal",
        "DeliveryReady",
        "UsbLoad",
        "Attach",
        "Detach",
        "Inject",
        "AwaitRegion",
        "LogRequest",
    ] {
        assert!(seen.iter().any(|seen| seen == name), "{name}: {seen:?}");
    }
    let boot_methods = cold_boots.map(|cold_boot| &cold_boot.boot_method[..]);
    assert_eq!(boot_methods, ["usb", "network"]);
    // The board waited for a boot over USB only while it was told to.
    let set: Vec<_> = env
        .world
        .signals_set()
        .into_iter()
        .map(|set| set.2)
        .collect();
    assert_eq!(set, [Level::Low, Level::High, Level::High]);
    assert_eq!(env.world.loaded().len(), 1);

    // The display and the steps.
    let cold_boot = cold_boots[0];
    let display = cold_boot.display.as_ref().unwrap();
    assert!(display.frames > 100 && display.lost == 0);
    let looks = &display.looks;
    assert!(looks.iter().any(|look| look.brightness.is_some()));
    assert!(looks.iter().any(|look| look.outliers.is_some()));
    assert!(looks.iter().any(|look| look.pixels_base64.is_some()));
    let observed = &cold_boot.observations;
    let steps = &observed.steps;
    assert_eq!(steps.len(), 8);
    assert_eq!(
        steps[5].inject_events.len(),
        2,
        "a hold presses and releases"
    );
    assert_eq!(steps[2].trace.as_ref().unwrap().value, "7");
    let clocks = |event: &Event| match event.event {
        EventKind::Inject { injector_ns, .. } => injector_ns.is_some(),
        _ => true,
    };
    assert!(cold_boot.events.iter().all(clocks));
    let latency = steps[3].region.as_ref().unwrap().latency.unwrap();
    // From 40 ms to one frame later, less the range of the capture device.
    assert!(
        latency.min_ns < 40 * MS as i64 && latency.max_ns > 0,
        "{latency:?}"
    );
    let logs = observed.system_logs.as_ref().unwrap();
    assert!(logs.len() == 1 && logs[0].to_line.is_some());

    // The measurements and the files of their samples.
    let [running, core] = &cold_boot.measurements[..] else {
        panic!("two stretches");
    };
    assert_eq!((running.lost, running.saturated), (0, 0));
    let (voltage, current) = (running.voltage.unwrap(), running.current.unwrap());
    assert_eq!(
        (voltage.mean_micro, current.max_micro),
        (ON_MICRO, ON_CURRENT_MICRO)
    );
    // 3.06 W for as many tenths of a second as there are samples.
    let energy = 306_000 * i64::try_from(running.samples).unwrap();
    assert_eq!(running.energy_micro, Some(energy));
    assert_eq!(
        (core.samples, core.voltage, core.energy_micro),
        (2, None, None)
    );
    for (item, seen) in [running, core].into_iter().enumerate() {
        let name = format!("supply-0-0-{item}.txt");
        assert_eq!(seen.file.as_deref(), Some(&name[..]));
        let text = fs::read(ran.out.join(name)).unwrap();
        assert_eq!(seen.file_sha256, Some(Sha256::of(&text)));
        assert_eq!(
            text.iter().filter(|byte| **byte == b'\n').count() as u64,
            seen.samples
        );
    }
    assert!(cold_boots[1].display.is_none());
    let [stopped] = &cold_boots[1].measurements[..] else {
        panic!("one stretch");
    };
    assert_eq!((stopped.samples, stopped.voltage), (2, None));
    assert!(stopped.failure.is_some());
    assert_eq!(fs::read_dir(&ran.out).unwrap().count(), 5);
}

/// The example plan and instance configuration, of version 1, and the same
/// with version 2 and none of its keys: the receipt has every new key, each
/// with the value of nothing, and the same cold boots.
#[test]
fn a_run_with_no_new_key_leaves_every_one_of_them_empty() {
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../examples");
    let [plan, instance] = ["run-plan.toml", "instance.toml"]
        .map(|name| fs::read_to_string(examples.join(name)).unwrap());
    let replayed = |name: &str, text: &str, out: &str| {
        let files = Files::new(name, text, &instance);
        let captures = examples.join("captures").to_str().unwrap().to_string();
        let instance = instance.replace("\"captures/", &format!("\"{captures}/"));
        fs::write(files.dir.join("instance.toml"), &instance).unwrap();
        let line = [
            "kyto-bench".into(),
            "run".into(),
            "--plan".into(),
            files.dir.join("plan.toml").into_os_string(),
            "--instance".into(),
            files.dir.join("instance.toml").into_os_string(),
            "--payload-root".into(),
            examples.join("payload").into_os_string(),
            "--out".into(),
            files.dir.join(out).into_os_string(),
        ];
        let (status, out) = (cli::run(line, &env::HostEnv), files.dir.join(out));
        let ran = Ran { status, out };
        assert_eq!(ran.status, cli::PASS);
        ran.receipt()
    };
    let first = replayed("no-key-1", &plan, "out");
    let newer = edited(&plan, "format_version = 1", "format_version = 2");
    let second = replayed("no-key-2", &newer, "out");
    assert_eq!(first.entries, second.entries);
    for receipt in [first, second] {
        let bench = &receipt.bench;
        assert!(receipt.series.is_none() && bench.inventory_sha256.is_none());
        assert_eq!(bench.capabilities.names.len(), 3);
        let bare = |device: &kyto_bench_core::records::DeviceRecord| {
            device.name.is_none() && device.firmware.is_none() && device.bound_by.is_none()
        };
        assert!(bench.devices.len() == 4 && bench.devices.iter().all(bare));
        assert!(receipt.inputs.pictures.is_empty());
        let parameters = &receipt.inputs.instance.parameters;
        assert!(parameters.board_state.is_empty() && parameters.meters.is_empty());
        assert!(parameters.capture.is_none() && parameters.input.is_none());
        for cold_boot in receipt.entries.iter().flat_map(|entry| &entry.cold_boots) {
            assert_eq!(cold_boot.boot_method, "network");
            assert!(cold_boot.display.is_none() && cold_boot.measurements.is_empty());
            let observed = &cold_boot.observations;
            assert!(observed.system_logs.is_none());
            for step in &observed.steps {
                assert!(step.inject_events.is_empty());
                assert!(step.trace.is_none() && step.region.is_none());
            }
        }
    }
}

/// A step that presses [`ONE`] once the board is ready, and one that waits
/// for the field that it shows.
const PRESS: &str = "{ after = \"ready\", inject = \"press\", usage = 0x1E, taken_within_ms = 100, wait_ms = 100 },\n";

fn shows(brightness: u8, timeout_ms: u64) -> String {
    let sha256 = Sha256::of(&field(brightness));
    format!(
        "{{ expect_region = \"field\", method = \"exact\", sha256 = \"{sha256}\", timeout_ms = {timeout_ms} }},\n"
    )
}

/// The plan that presses a key and waits for the field that it shows, and
/// ends 1 s later at the latest.
fn pressing() -> String {
    let plan = plan_of(&(PRESS.to_string() + &shows(NEW, 500)));
    let plan = edited(&plan, "boot_timeout_ms = 60000", "boot_timeout_ms = 1500");
    edited(
        &plan,
        "end = { marker = \"halted\" }",
        "end = { marker = \"ready\" }",
    )
}

/// What an injector says of a report that the board took at `at`.
fn says(at: Nanos, usb: UsbState) -> Answer {
    Answer {
        word: Word::Taken(at),
        usb: Some(usb),
        injector_ns: Some(1),
    }
}

/// A step that holds one key once the board is ready.
const HOLD: &str = "{ after = \"ready\", inject = \"hold\", usage = 0x1E, hold_ms = 500, taken_within_ms = 100 },\n";

/// A plan of the one step `step`, which looks at no region.
fn alone(step: &str) -> String {
    let plan = plan_of(step).replace("boot_timeout_ms = 60000", "boot_timeout_ms = 1500");
    let regions = plan.find("regions = [").unwrap();
    let steps = plan.find("steps = [").unwrap();
    [&plan[..regions], &plan[steps..]].concat()
}

/// The time of the first event `name` in the cold boot of [`pressing`] on
/// devices that all work, in the scratch directory `dir`. A run whose devices
/// fail later is the same until then.
fn moment(dir: &str, name: &str) -> u64 {
    let (cold_boot, _, status) = boot(dir, &pressing(), &instance(), |_| {});
    assert_eq!(status, cli::PASS);
    let at = names(&cold_boot.events)
        .iter()
        .position(|seen| seen == name);
    cold_boot.events[at.unwrap()].at_ns
}

/// What the injector said of each report of `cold_boot`.
fn reports(cold_boot: &ColdBootRecord) -> Vec<(Taken, Option<UsbState>)> {
    let events = cold_boot.events.iter();
    let said = events.filter_map(|event| match event.event {
        EventKind::Inject { taken, usb, .. } => Some((taken, usb)),
        _ => None,
    });
    said.collect()
}

#[test]
fn a_key_that_the_board_does_not_take_fails_its_step() {
    let untaken = |knobs: &mut Knobs| knobs.injector.never_taken = true;
    let (cold_boot, _, status) = boot("untaken", &pressing(), &instance(), untaken);
    assert_eq!(
        (end(&cold_boot), status),
        (Some(EndReason::StepTimeout), cli::FAIL)
    );
    let failed = [
        ("step.taken", "0", Outcome::Fail),
        ("step.region", "1", Outcome::Fail),
    ];
    assert_eq!(failures(&cold_boot), failed);
    let untaken_report = (Taken::No, Some(UsbState::Configured));
    assert_eq!(reports(&cold_boot), [untaken_report]);

    // Nor does it when the word comes only after the time for it, from an
    // injector that waits longer than it is asked to.
    let late = |knobs: &mut Knobs| {
        knobs.injector.taken_after = ms(101);
        knobs.injector.overruns = ms(20);
    };
    let (cold_boot, _, status) = boot("late", &pressing(), &instance(), late);
    assert_eq!(
        (end(&cold_boot), status),
        (Some(EndReason::StepTimeout), cli::FAIL)
    );
    assert_eq!(reports(&cold_boot), [untaken_report]);

    // The whole plan goes on after a step that failed: the release of the
    // hold is sent all the same, and the record of the system comes.
    let (cold_boot, _, status) = boot("untaken-on", &plan(), &instance(), untaken);
    assert_eq!(
        (end(&cold_boot), status),
        (Some(EndReason::EndCondition), cli::FAIL)
    );
    let actions: Vec<_> = cold_boot
        .events
        .iter()
        .filter_map(|event| match event.event {
            EventKind::Inject { step, action, .. } => Some((step, action)),
            _ => None,
        })
        .collect();
    let sent = [
        (2, KeyAction::Press),
        (4, KeyAction::Release),
        (5, KeyAction::Press),
        (5, KeyAction::Release),
        (7, KeyAction::ReleaseAll),
    ];
    assert_eq!(actions, sent);
    let hold: Vec<u64> = cold_boot
        .events
        .iter()
        .filter(|event| matches!(event.event, EventKind::Inject { step: 5, .. }))
        .map(|event| event.at_ns)
        .collect();
    assert_eq!(hold[1] - hold[0], 500 * MS);
    let failed: Vec<_> = failures(&cold_boot)
        .iter()
        .map(|check| (check.0, check.1))
        .collect();
    let steps = ["2", "4", "5", "7"].map(|step| ("step.taken", step));
    assert!(steps.iter().all(|step| failed.contains(step)), "{failed:?}");
    assert!(
        cold_boot.observations.system_logs.unwrap()[0]
            .to_line
            .is_some()
    );

    // Without that, the cold boot ends at the press of a hold.
    let (cold_boot, ..) = boot("untaken-hold", &alone(HOLD), &instance(), untaken);
    assert_eq!(end(&cold_boot), Some(EndReason::StepTimeout));
    assert_eq!(cold_boot.observations.steps[0].inject_events.len(), 1);
    assert!(failures(&cold_boot).contains(&("step.taken", "0", Outcome::Fail)));
}

#[test]
fn a_region_that_does_not_show_what_the_key_does_fails_its_step() {
    let none = |_: &mut Knobs| {};
    let (cold_boot, _, status) = boot("shown", &pressing(), &instance(), none);
    assert_eq!((failures(&cold_boot), status), (Vec::new(), cli::PASS));
    // The field never shows what the step expects.
    let plan = pressing().replace(
        Sha256::of(&field(NEW)).as_str(),
        Sha256::of(&field(NEW + 1)).as_str(),
    );
    let (cold_boot, ..) = boot("never-shown", &plan, &instance(), none);
    assert_eq!(end(&cold_boot), Some(EndReason::StepTimeout));
    assert_eq!(failures(&cold_boot), [("step.region", "1", Outcome::Fail)]);
    let looks = &cold_boot.display.as_ref().unwrap().looks;
    assert_eq!(
        looks.last().unwrap().pixels_base64.as_ref().unwrap().0,
        field(NEW)
    );
    // It showed it before the key: the step fails before its time is up.
    let plan = pressing().replace(
        Sha256::of(&field(NEW)).as_str(),
        Sha256::of(&field(OLD)).as_str(),
    );
    let (cold_boot, ..) = boot("shown-before", &plan, &instance(), none);
    assert_eq!(end(&cold_boot), Some(EndReason::StepFailed));
    assert_eq!(failures(&cold_boot), [("step.region", "1", Outcome::Fail)]);
}

#[test]
fn frames_before_and_after_a_lost_signal_are_no_one_look() {
    // The board takes the key 300 ms after it was sent, so the field stays as
    // it was for that long.
    let plan = edited(
        &pressing(),
        "taken_within_ms = 100",
        "taken_within_ms = 400",
    );
    let sent = moment("look-at", "Inject");
    let looks = |dir: &str, gone: Range<Nanos>| {
        let (cold_boot, ..) = boot(dir, &plan, &instance(), |knobs| {
            knobs.injector.taken_after = ms(300);
            knobs.capture.no_signal = gone;
        });
        let display = cold_boot.display.unwrap();
        // A frame that the board did not send is not a lost one.
        assert_eq!(display.lost, 0, "{dir}");
        display.looks.iter().filter(|look| look.step == 1).count()
    };
    let whole = looks("one-look", Nanos(0)..Nanos(0));
    let gone = Nanos(sent + 100 * MS)..Nanos(sent + 150 * MS);
    assert_eq!(looks("two-looks", gone), whole + 1);
}

#[test]
fn a_capture_device_without_frames_is_a_fault_and_a_board_without_a_signal_can_fail() {
    // The signal is there and no frame comes once the board has the key.
    let never = ms(3_600_000);
    let sent = Nanos(moment("stalled-at", "Inject") + 10 * MS);
    let stalls = |knobs: &mut Knobs| knobs.capture.stalled = sent..never;
    let (cold_boot, _, status) = boot("stalled", &pressing(), &instance(), stalls);
    assert_eq!(status, cli::BENCH_FAULT);
    let failed = failures(&cold_boot);
    assert!(
        failed.contains(&("display.no_signal", "capture", Outcome::Fault)),
        "{failed:?}"
    );
    // The board never sends a signal, though it takes the key.
    let dark = |knobs: &mut Knobs| knobs.capture.signal_after = never;
    let (cold_boot, ..) = boot("dark", &pressing(), &instance(), dark);
    let failed = failures(&cold_boot);
    assert!(
        failed.contains(&("display.no_signal", "capture", Outcome::Fault)),
        "{failed:?}"
    );
    // It sent one in the cold boot before.
    let twice = edited(&pressing(), "cold_boots = 1", "cold_boots = 2");
    let script_twice = |power_on: u32| if power_on == 2 { 3 } else { power_on };
    let over = Nanos(moment("dark-from", "ConsoleClosed"));
    let env = TestEnv::new(|knobs| knobs.capture.no_signal = over..never);
    let mut inner = script();
    let odd: ScriptProvider = Box::new(move |power_on, files| inner(script_twice(power_on), files));
    env.script.replace(Some(odd));
    let ran = Files::new("dark-later", &twice, &instance()).run("out", &[], &env);
    let receipt = ran.receipt();
    let cold_boots = &receipt.entries[0].cold_boots;
    assert_eq!(
        (cold_boots.len(), cold_boots[0].verdict),
        (2, Verdict::Pass)
    );
    // Each of the two got the payload.
    assert_eq!(env.world.loaded().len(), 2);
    let failed = failures(&cold_boots[1]);
    assert!(
        failed.contains(&("display.no_signal", "capture", Outcome::Fail)),
        "{failed:?}"
    );
    assert_eq!(ran.status, cli::FAIL);
}

#[test]
fn a_signal_that_is_lost_while_the_run_sends_is_recorded_when_it_was() {
    let slow = |knobs: &mut Knobs| {
        knobs.console.sends_take = ms(100);
        knobs.signals.takes = ms(100);
        knobs.injector.sends_after = ms(100);
    };
    let (whole, _, status) = boot("slow-sends", &plan(), &instance(), slow);
    assert_eq!((failures(&whole), status), (Vec::new(), cli::PASS));
    let place = |cold_boot: &ColdBootRecord, name: &str| {
        let names = names(&cold_boot.events);
        names.iter().rposition(|seen| seen == name).unwrap()
    };
    // The last signal is set while the board starts, after the payload.
    for name in ["SetSignal", "Attach", "Send", "LogRequest", "Inject"] {
        let sent = whole.events[place(&whole, name)].at_ns;
        let gone = Nanos(sent - 70 * MS)..Nanos(sent - 40 * MS);
        let (cold_boot, ..) = boot(&format!("lost-in-{name}"), &plan(), &instance(), |knobs| {
            slow(knobs);
            knobs.capture.no_signal = gone.clone();
        });
        let at = place(&cold_boot, name);
        let [lost, locked, send] = &cold_boot.events[at - 2..=at] else {
            panic!("three events");
        };
        let state = SignalSeen::Lost;
        assert_eq!(lost.event, EventKind::DisplaySignal { state });
        assert!(gone.contains(&Nanos(lost.at_ns)), "{lost:?}");
        let state = SignalSeen::Locked;
        assert_eq!(locked.event, EventKind::DisplaySignal { state });
        assert!(
            gone.end.0 <= locked.at_ns && locked.at_ns < sent,
            "{locked:?}"
        );
        assert_eq!(send.at_ns, sent);
    }
}

#[test]
fn a_change_of_the_signal_stands_before_the_power_on_that_came_after_it() {
    let slow = |knobs: &mut Knobs| knobs.relay.sends_after = ms(100);
    let (whole, ..) = boot("slow-relay", &pressing(), &instance(), slow);
    let on = whole.events.iter().position(is_power_on).unwrap();
    let came = whole.events[on].at_ns - 50 * MS;
    static CAME: AtomicU64 = AtomicU64::new(0);
    CAME.store(came, Ordering::SeqCst);
    let state = SignalSeen::Locked;
    let once: fn(Nanos) -> Captured = |at| match CAME.swap(0, Ordering::SeqCst) {
        0 => Captured::Deadline { at },
        came => Captured::Signal {
            at: Nanos(came),
            state: SignalSeen::Locked,
        },
    };
    let (cold_boot, ..) = boot("lost-before-on", &pressing(), &instance(), |knobs| {
        slow(knobs);
        knobs.capture.gives = Some((Nanos(came), once));
    });
    let on = cold_boot.events.iter().position(is_power_on).unwrap();
    let change = &cold_boot.events[on - 1];
    assert_eq!(change.at_ns, came);
    assert_eq!(change.event, EventKind::DisplaySignal { state });
}

#[test]
fn a_change_of_the_signal_stands_before_the_reading_that_came_after_it() {
    // The frame at 83.3 ms arrives between the last time the run takes frames
    // before the first reading that follows the power on and that reading.
    let polls = edited(&instance(), "poll_ms = 100", "poll_ms = 84");
    let (whole, ..) = boot("polls", &pressing(), &polls, |_| {});
    let on = whole.events.iter().position(is_power_on).unwrap();
    let on = whole.events[on].at_ns;
    let gone = Nanos((on + 84 * MS) / 16_666_666 * 16_666_666);
    assert!(gone.0 > on + 80 * MS);
    let set = |knobs: &mut Knobs| knobs.capture.no_signal = gone..Nanos(gone.0 + 1);
    let (cold_boot, ..) = boot("lost-before-reading", &pressing(), &polls, set);
    let state = SignalSeen::Lost;
    let lost = EventKind::DisplaySignal { state };
    let at = cold_boot
        .events
        .iter()
        .rposition(|event| event.event == lost);
    let [lost, reading] = &cold_boot.events[at.unwrap()..][..2] else {
        panic!("two events");
    };
    assert_eq!(lost.at_ns, gone.0);
    assert!(matches!(reading.event, EventKind::Reading { .. }));
    assert_eq!(reading.at_ns, on + 84 * MS);
}

#[test]
fn a_picture_of_the_capture_device_itself_is_no_frame_of_the_board() {
    let instance = instance();
    let cannot_tell = |knobs: &mut Knobs| {
        knobs.capture.cannot_tell = true;
        knobs.capture.signal_after = ms(250);
    };
    let (cold_boot, _, status) = boot("cannot-tell", &pressing(), &instance, cannot_tell);
    assert_eq!((failures(&cold_boot), status), (Vec::new(), cli::PASS));
    let states: Vec<String> = cold_boot
        .events
        .iter()
        .filter_map(|event| match event.event {
            EventKind::DisplaySignal { state } => Some(format!("{state:?}")),
            _ => None,
        })
        .collect();
    assert_eq!(states, ["Unknown", "Lost", "Locked"]);
    // Nor is one that the device had before it was ready.
    let early = |knobs: &mut Knobs| {
        cannot_tell(knobs);
        knobs.capture.ready_after = ms(100);
        knobs.capture.early = ms(50);
    };
    let (cold_boot, _, status) = boot("cannot-tell-early", &pressing(), &instance, early);
    assert_eq!((failures(&cold_boot), status), (Vec::new(), cli::PASS));
    // One that it has from the moment on is.
    let opened = moment("cannot-tell-opened", "CaptureReady");
    let ready = (opened / 16_666_666 + 6) * 16_666_666;
    let at_once = |knobs: &mut Knobs| {
        cannot_tell(knobs);
        knobs.capture.ready_after = Nanos(ready - opened);
        knobs.capture.early = Nanos(1);
    };
    let (cold_boot, ..) = boot("cannot-tell-at-once", &pressing(), &instance, at_once);
    let state = SignalSeen::Lost;
    let lost = EventKind::DisplaySignal { state };
    let own = cold_boot.events.iter().find(|event| event.event == lost);
    assert_eq!(own.unwrap().at_ns, ready);
    // A device that cannot tell needs such a picture.
    let from = instance.find("no_signal = [").unwrap();
    let to = from + instance[from..].find('\n').unwrap() + 1;
    let unlisted = [&instance[..from], &instance[to..]].concat();
    let (cold_boot, _, status) = boot("cannot-tell-2", &pressing(), &unlisted, cannot_tell);
    assert_eq!(status, cli::BENCH_FAULT);
    assert!(!powered(&cold_boot));
    // It always gives a picture, so it has failed once none came for as long
    // as it may take to be ready, though it had given its own before.
    let short = edited(
        &instance,
        "ready_timeout_ms = 5000",
        "ready_timeout_ms = 300",
    );
    let on = Nanos(moment("cannot-tell-on", "Power"));
    for (dir, stalled, fails) in [
        ("cannot-tell-3", false, false),
        ("cannot-tell-4", true, true),
    ] {
        let knobs = |knobs: &mut Knobs| {
            cannot_tell(knobs);
            if stalled {
                knobs.capture.stalled = on..ms(3_600_000);
            }
        };
        let (cold_boot, _, status) = boot(dir, &pressing(), &short, knobs);
        let failed = failures(&cold_boot).contains(&("device.error", "capture", Outcome::Fault));
        assert_eq!(
            (failed, status == cli::BENCH_FAULT),
            (fails, fails),
            "{dir}"
        );
    }
    // One that gives none at all fails at that time.
    let (cold_boot, ..) = boot("cannot-tell-5", &pressing(), &short, |knobs| {
        cannot_tell(knobs);
        knobs.capture.stalled = Nanos(0)..ms(3_600_000);
    });
    let at = |is: fn(&Event) -> bool| {
        let event = cold_boot.events.iter().find(|event| is(event));
        event.unwrap().at_ns
    };
    let ready = at(|event| matches!(event.event, EventKind::CaptureReady {}));
    let failed = at(|event| matches!(event.event, EventKind::DeviceError { .. }));
    assert_eq!(failed - ready, 300 * MS);
}

#[test]
fn a_device_that_is_not_ready_before_the_power_on_keeps_the_supply_off() {
    type Break = fn(&mut Knobs);
    let set: [(&str, Break, &str, Role, &str); 6] = [
        (
            "closed",
            |knobs| knobs.capture.open_fails = true,
            "capture.not_ready",
            Role::Capture,
            "could not be opened",
        ),
        (
            "late",
            |knobs| knobs.capture.ready_after = ms(5_001),
            "capture.not_ready",
            Role::Capture,
            "was not ready by the deadline",
        ),
        (
            "format",
            |knobs| knobs.capture.delivers = Some(PixelFormat::Rgb32),
            "capture.not_ready",
            Role::Capture,
            "it delivers another format",
        ),
        (
            "lossy",
            |knobs| knobs.capture.lossy = true,
            "capture.not_ready",
            Role::Capture,
            "it is lossy",
        ),
        (
            "signal",
            |knobs| knobs.signals.fails_from = Some(0),
            "signal.not_set",
            Role::BootControl,
            "could not send the command",
        ),
        (
            "console",
            |knobs| knobs.console.open_fails = true,
            "console.not_ready",
            Role::Console,
            "could not be opened",
        ),
    ];
    for (name, knobs, rule, role, detail) in set {
        let (cold_boot, _, status) = boot(name, &pressing(), &instance(), knobs);
        assert_eq!(
            (status, end(&cold_boot)),
            (cli::BENCH_FAULT, None),
            "{name}"
        );
        assert!(!powered(&cold_boot), "{name}");
        let [(failed, said)] = broken(&cold_boot)[..] else {
            panic!("{name}: one device failed");
        };
        assert!(failed == role && said.contains(detail), "{name}: {said}");
        let failed = failures(&cold_boot);
        assert!(
            failed.iter().any(|check| check.0 == rule),
            "{name}: {failed:?}"
        );
        assert!(
            failed.iter().any(|check| check.0 == "device.error"),
            "{name}"
        );
    }
    // The capture device was ready and is unplugged while the console opens.
    let gone = Nanos(moment("capture-at", "CaptureReady") + 100 * MS);
    let set = |knobs: &mut Knobs| {
        knobs.console.ready_after = ms(300);
        knobs.capture.fails_from = Some(gone);
    };
    let (cold_boot, _, status) = boot("unplugged", &pressing(), &instance(), set);
    assert_eq!((status, end(&cold_boot)), (cli::BENCH_FAULT, None));
    assert!(!powered(&cold_boot));
    let unplugged = "the simulated capture device is unplugged";
    assert!(broken(&cold_boot).contains(&(Role::Capture, unplugged)));
}

#[test]
fn a_payload_over_usb_ends_the_cold_boot_when_it_is_not_handed_over() {
    let loads = |cold_boot: &ColdBootRecord| -> Vec<UsbLoad> {
        let events = cold_boot.events.iter();
        let loads = events.filter_map(|event| match event.event {
            EventKind::UsbLoad { result } => Some(result),
            _ => None,
        });
        loads.collect()
    };
    // How long after the end the power off was sent.
    let off = |cold_boot: &ColdBootRecord| {
        let mut events = cold_boot.events.iter();
        let ended = events.find(|event| matches!(event.event, EventKind::End { .. }));
        let off = events.find(|event| matches!(event.event, EventKind::Power { .. }));
        off.unwrap().at_ns - ended.unwrap().at_ns
    };
    // No board waits for one until the boot timeout. The cold boot has ended
    // then, with every sample in it, and the power off does not wait for a
    // loader that takes long to stop.
    let nobody = |knobs: &mut Knobs| knobs.loader.no_board = true;
    let (cold_boot, ..) = boot("nobody-at-once", &pressing(), &instance(), nobody);
    let soon = off(&cold_boot);
    let nobody = |knobs: &mut Knobs| {
        nobody(knobs);
        knobs.loader.stop_takes = ms(2_000);
    };
    let (cold_boot, _, status) = boot("nobody", &pressing(), &instance(), nobody);
    assert_eq!((lasted(&cold_boot), off(&cold_boot)), (1_500 * MS, soon));
    let running = &cold_boot.measurements[0];
    assert!(running.samples == 15 && running.lost == 0, "{running:?}");
    assert_eq!(
        (status, end(&cold_boot)),
        (cli::BENCH_FAULT, Some(EndReason::BootTimeout))
    );
    assert_eq!(loads(&cold_boot), [UsbLoad::NoBoard]);
    // What the board says at the boot timeout comes too late.
    let said = String::from_utf8_lossy(&cold_boot.serial.bytes_base64.0);
    assert!(
        said.contains("ready") && !said.contains("key seq"),
        "{said}"
    );
    let failed = failures(&cold_boot);
    assert!(
        failed.contains(&("boot.usb_load", "usb_loader", Outcome::Fault)),
        "{failed:?}"
    );
    // One waits and does not get all of it: that is the board's failure.
    let slow = |knobs: &mut Knobs| knobs.loader.takes = ms(5_000);
    let (cold_boot, _, status) = boot("slow", &pressing(), &instance(), slow);
    assert_eq!(
        (status, end(&cold_boot)),
        (cli::FAIL, Some(EndReason::BootTimeout))
    );
    assert_eq!(loads(&cold_boot), []);
    let failed = failures(&cold_boot);
    assert!(
        failed.contains(&("boot.usb_load", "usb_loader", Outcome::Fail)),
        "{failed:?}"
    );
    // One that has all of it at the boot timeout got it in time, and one that
    // has it a nanosecond later did not.
    let takes = |takes: u64| move |knobs: &mut Knobs| knobs.loader.takes = Nanos(takes);
    let (cold_boot, ..) = boot("handed-over", &pressing(), &instance(), takes(0));
    let at = |name: &str| {
        let place = names(&cold_boot.events)
            .iter()
            .position(|seen| seen == name);
        cold_boot.events[place.unwrap()].at_ns
    };
    let whole = at("Power") + 1_500 * MS - at("UsbLoad");
    for (dir, late, seen) in [
        ("handed-over-last", 0, &[UsbLoad::Complete][..]),
        ("handed-over-late", 1, &[]),
    ] {
        let (cold_boot, ..) = boot(dir, &pressing(), &instance(), takes(whole + late));
        assert_eq!(end(&cold_boot), Some(EndReason::BootTimeout), "{dir}");
        assert_eq!(loads(&cold_boot), seen, "{dir}");
    }
    // The loader fails.
    let fails = |knobs: &mut Knobs| knobs.loader.fails = true;
    let (cold_boot, _, status) = boot("loader", &pressing(), &instance(), fails);
    assert_eq!(
        (status, end(&cold_boot)),
        (cli::BENCH_FAULT, Some(EndReason::DeviceError))
    );
    let failed: Vec<Role> = broken(&cold_boot).iter().map(|error| error.0).collect();
    assert_eq!(failed, [Role::UsbLoader]);
    // The supply is confirmed on only at the boot timeout: the loader is asked
    // all the same before the receipt says that no board waited.
    let step = shows(OLD, 500).replace(" },", ", since = \"none\" },");
    let step = edited(&step, "{ ", "{ after = \"ready\", ");
    let at_once = edited(
        &plan_of(&step),
        "boot_timeout_ms = 60000",
        "boot_timeout_ms = 200",
    );
    for (dir, no_board, seen) in [
        ("asked-once", false, &[][..]),
        ("asked-nobody", true, &[UsbLoad::NoBoard]),
    ] {
        let set = |knobs: &mut Knobs| knobs.loader.no_board = no_board;
        let (cold_boot, ..) = boot(dir, &at_once, &instance(), set);
        assert_eq!(end(&cold_boot), Some(EndReason::BootTimeout), "{dir}");
        assert_eq!(loads(&cold_boot), seen, "{dir}");
    }
    // One that has all of it only after the boot timeout did not get it in time,
    // and no signal that comes only then counts.
    let late = edited(&at_once, "boot_timeout_ms = 200", "boot_timeout_ms = 150");
    let set = |knobs: &mut Knobs| {
        knobs.loader.takes = Nanos(0);
        knobs.capture.signal_after = ms(170);
    };
    let (cold_boot, _, status) = boot("asked-late", &late, &instance(), set);
    assert_eq!(
        (status, end(&cold_boot)),
        (cli::FAIL, Some(EndReason::BootTimeout))
    );
    assert_eq!(loads(&cold_boot), []);
    let state = SignalSeen::Locked;
    let locked = EventKind::DisplaySignal { state };
    assert!(cold_boot.events.iter().all(|event| event.event != locked));
    // The keyboard is not connected any more by then.
    let keys = edited(
        &pressing(),
        "boot_timeout_ms = 1500",
        "boot_timeout_ms = 200",
    );
    let (cold_boot, _, status) = boot("no-time-for-keys", &keys, &instance(), |_| {});
    assert_eq!(
        (status, end(&cold_boot), lasted(&cold_boot)),
        (cli::BENCH_FAULT, Some(EndReason::BootTimeout), 200 * MS)
    );
    assert!(!names(&cold_boot.events).contains(&"Attach".into()));
    assert_eq!(broken(&cold_boot), []);
    let mut checks = cold_boot.checks.iter();
    let link = checks.find(|check| check.rule == "input.link").unwrap();
    let untold = "no event says that the injector was told to";
    assert_eq!(link.detail.as_deref(), Some(untold));
    // A board that has all of it does not wait for a loader that takes long to
    // stop either. One that does not stop at all has failed.
    let slowly = |knobs: &mut Knobs| knobs.loader.stop_takes = ms(2_000);
    let (cold_boot, _, status) = boot("slow-stop", &pressing(), &instance(), slowly);
    assert_eq!((status, off(&cold_boot)), (cli::PASS, soon));
    let stuck = |knobs: &mut Knobs| knobs.loader.stop_fails = true;
    let (cold_boot, _, status) = boot("stuck-loader", &pressing(), &instance(), stuck);
    assert_eq!(
        (status, end(&cold_boot)),
        (cli::BENCH_FAULT, Some(EndReason::EndCondition))
    );
    assert_eq!(loads(&cold_boot), [UsbLoad::Complete]);
    let detail = "the simulated loader does not stop";
    assert_eq!(broken(&cold_boot), [(Role::UsbLoader, detail)]);
    // The console closes meanwhile: the bench failed, not the board.
    let gone = Nanos(moment("gone-at", "Power") + 400 * MS);
    let gone = |knobs: &mut Knobs| {
        slow(knobs);
        knobs.console.closes_at = Some(gone);
    };
    let (cold_boot, _, status) = boot("gone", &pressing(), &instance(), gone);
    assert_eq!(
        (status, end(&cold_boot)),
        (cli::BENCH_FAULT, Some(EndReason::DeviceError))
    );
    assert_eq!(broken(&cold_boot), [(Role::Console, "the console closed")]);
    assert!(lasted(&cold_boot) < 410 * MS);
    // The signal that is held for the boot cannot be released after it.
    let held = |knobs: &mut Knobs| knobs.signals.fails_from = Some(1);
    let (cold_boot, _, status) = boot("held", &pressing(), &instance(), held);
    assert_eq!(
        (status, end(&cold_boot)),
        (cli::BENCH_FAULT, Some(EndReason::DeviceError))
    );
    let failed = failures(&cold_boot);
    assert!(
        failed.contains(&("signal.not_set", "usb_boot", Outcome::Fault)),
        "{failed:?}"
    );
}

#[test]
fn an_injector_that_does_not_answer_is_a_fault_and_the_supply_goes_off_all_the_same() {
    // Before the first power command: no cold boot follows. Nor does one when
    // it says so too late, though the run hears it at once.
    type Set = fn(&mut Knobs);
    let silent: Set = |knobs| knobs.injector.silent = true;
    let late: Set = |knobs| {
        knobs.injector.says_after = ms(505);
        knobs.injector.overruns = ms(10);
    };
    for (dir, set) in [("said-late", late), ("silent", silent)] {
        let env = TestEnv::new(set);
        let ran = Files::new(dir, &pressing(), &instance()).run("out", &[], &env);
        let receipt = ran.receipt();
        assert_eq!(ran.status, cli::BENCH_FAULT, "{dir}");
        assert!(receipt.entries[0].cold_boots.is_empty(), "{dir}");
        assert_eq!(names(&receipt.start.events)[..2], ["Detach", "Power"]);
        let unsaid = EventKind::Detach {
            confirmed: false,
            starts: None,
            injector_ns: None,
        };
        assert_eq!(receipt.start.events[0].event, unsaid, "{dir}");
        let checks = receipt.entries[0].checks.iter();
        let failed: Vec<_> = checks
            .filter(|check| check.result != Outcome::Pass)
            .collect();
        assert_eq!((failed.len(), &failed[0].rule[..]), (1, "input.link"));
        let commands = env.world.power_commands();
        assert!(
            matches!(commands[..], [(_, PowerState::Off)]),
            "{dir}: it is confirmed off once"
        );
    }
    let files = Files::new("silent-off", &pressing(), &instance());
    // The command `power-off` says so too, and switches the supply off.
    let env = TestEnv::new(|knobs| knobs.injector.silent = true);
    let path = files.dir.join("instance.toml");
    let line = [
        OsString::from("kyto-bench"),
        "power-off".into(),
        "--instance".into(),
        path.into(),
    ];
    assert_eq!(cli::run(line.clone(), &env), cli::BENCH_FAULT);
    assert_eq!(env.world.power_commands().len(), 1);
    assert!(env.said.borrow()[0].contains("injector"));
    assert_eq!(cli::run(line, &TestEnv::new(|_| {})), cli::PASS);

    // Its link breaks while the board has not taken the key yet, or it starts
    // again during the cold boot.
    let (sent, attached) = (moment("sent-at", "Inject"), moment("attached-at", "Attach"));
    let breaks = |knobs: &mut Knobs| {
        knobs.injector.taken_after = ms(90);
        knobs.injector.link_lost_at = Some(Nanos(sent + 50 * MS));
    };
    let (cold_boot, _, status) = boot("broken", &pressing(), &instance(), breaks);
    assert_eq!(
        (status, end(&cold_boot)),
        (cli::BENCH_FAULT, Some(EndReason::DeviceError))
    );
    assert_eq!(reports(&cold_boot), [(Taken::Unknown, None)]);
    let restarts = |knobs: &mut Knobs| knobs.injector.restarts_at = Some(Nanos(attached + MS));
    let (cold_boot, _, status) = boot("restarted", &pressing(), &instance(), restarts);
    assert_eq!(status, cli::BENCH_FAULT);
    let failed = failures(&cold_boot);
    assert!(
        failed.contains(&("input.link", "detach", Outcome::Fault)),
        "{failed:?}"
    );
}

#[test]
fn a_run_watches_its_other_devices_while_the_injector_connects() {
    let slow = |knobs: &mut Knobs| knobs.injector.says_after = ms(400);
    let plan = edited(
        &pressing(),
        "period_ms = 1000, max_lost = 2",
        "period_ms = 50, max_lost = 0",
    );
    // The board writes much at once before it is ready.
    let mut quiet = script();
    let much: ScriptProvider = Box::new(move |power_on, files| {
        let mut script = quiet(power_on, files);
        script.chunks.extend(vec![chunk(299, "syn noise"); 40]);
        script
    });
    let env = TestEnv::new(slow);
    env.script.replace(Some(much));
    let ran = Files::new("slow-link", &plan, &instance()).run("out", &[], &env);
    let cold_boot = ran.receipt().entries[0].cold_boots[0].clone();
    assert_eq!((failures(&cold_boot), ran.status), (Vec::new(), cli::PASS));
    // The board is ready 300 ms after the power on, before the injector is.
    let core = &cold_boot.measurements[1];
    assert!(core.samples >= 5 && core.lost == 0, "{core:?}");
    let on = cold_boot.events.iter().find(|event| is_power_on(event));
    assert_eq!(core.from_ns, Some(on.unwrap().at_ns + 300 * MS));
    let display = cold_boot.display.as_ref().unwrap();
    assert!(display.frames > 20 && display.lost == 0);
    let running = &cold_boot.measurements[0];
    assert!(running.samples >= 4 && running.lost == 0, "{running:?}");
    assert!(running.voltage.is_some());

    // An interrupt that comes meanwhile stops the wait; one that comes before
    // it keeps the keyboard disconnected.
    static FLAG: AtomicI32 = AtomicI32::new(0);
    let connects = names(&cold_boot.events)
        .iter()
        .position(|name| name == "Attach");
    let connects = Nanos(cold_boot.events[connects.unwrap()].at_ns + 1);
    for (dir, from, lasts) in [
        ("interrupted-link", connects, 604),
        ("interrupted-before", Nanos(connects.0 - 100 * MS), 600),
    ] {
        FLAG.store(0, Ordering::SeqCst);
        let env = TestEnv::new(|knobs| {
            slow(knobs);
            let interrupts: fn(Nanos) -> Captured = |at| {
                FLAG.store(2, Ordering::SeqCst);
                Captured::Deadline { at }
            };
            knobs.capture.gives = Some((from, interrupts));
        });
        let catches = |bench: &mut Bench| bench.interrupt = Interrupt::of(&FLAG);
        env.change.replace(Some(Box::new(catches)));
        let ran = Files::new(dir, &pressing(), &instance()).run("out", &[], &env);
        assert_eq!(ran.status, cli::INTERRUPTED, "{dir}");
        let commands = env.world.power_commands();
        let [
            (_, PowerState::Off),
            (on, PowerState::On),
            (off, PowerState::Off),
            ..,
        ] = commands[..]
        else {
            panic!("{dir}: {commands:?}");
        };
        // The readings that confirm the supply on, the wait and 400 ms until
        // the keyboard is disconnected.
        assert_eq!(off.0 - on.0, lasts * MS, "{dir}");
    }
}

#[test]
fn a_device_that_fails_while_the_injector_is_waited_for_is_the_one_fault() {
    type Set = fn(&mut Knobs);
    let says: Set = |knobs| knobs.injector.says_after = ms(400);
    let takes: Set = |knobs| knobs.injector.taken_after = ms(50);
    let after = |dir: &str, slow: Set, name: &str, later: u64| {
        let (cold_boot, _, status) = boot(dir, &pressing(), &instance(), slow);
        assert_eq!(status, cli::PASS);
        let mut events = cold_boot.events.iter().zip(names(&cold_boot.events));
        let (event, _) = events.find(|(_, seen)| seen == name).unwrap();
        Nanos(event.at_ns + later * MS)
    };
    let attach = after("fails-attach", says, "Attach", 100);
    let inject = after("fails-inject", takes, "Inject", 20);
    // So it is with the injector itself: the board gets no payload.
    let (cold_boot, _, status) = boot("lost-link", &pressing(), &instance(), |knobs| {
        says(knobs);
        knobs.injector.link_lost_at = Some(attach);
    });
    assert_eq!(
        (status, end(&cold_boot)),
        (cli::BENCH_FAULT, Some(EndReason::DeviceError))
    );
    assert!(
        broken(&cold_boot)
            .iter()
            .all(|error| error.0 == Role::Input)
    );
    assert!(!names(&cold_boot.events).contains(&"UsbLoad".into()));
    for (dir, slow, role, at) in [
        ("unplugged-link", says, Role::Capture, attach),
        ("closed-link", says, Role::Console, attach),
        ("closed-key", takes, Role::Console, inject),
    ] {
        let (cold_boot, _, status) = boot(dir, &pressing(), &instance(), |knobs| {
            slow(knobs);
            match role {
                Role::Console => knobs.console.closes_at = Some(at),
                _ => knobs.capture.fails_from = Some(at),
            }
        });
        assert_eq!(
            (status, end(&cold_boot)),
            (cli::BENCH_FAULT, Some(EndReason::DeviceError)),
            "{dir}"
        );
        // The capture device cannot be closed either.
        let broken = broken(&cold_boot);
        let times = if role == Role::Capture { 2 } else { 1 };
        assert!(
            broken.len() == times && broken.iter().all(|error| error.0 == role),
            "{dir}: {broken:?}"
        );
        // The board gets the payload before the key, but not after the end.
        let loaded = names(&cold_boot.events).contains(&"UsbLoad".into());
        assert_eq!(loaded, dir == "closed-key", "{dir}");
        // The injector said that it connected, and that the board took the key.
        let failed = failures(&cold_boot);
        assert!(
            failed.iter().all(|check| check.0 != "input.link"),
            "{dir}: {failed:?}"
        );
        let taken = (Taken::Yes, Some(UsbState::Configured));
        assert!(
            reports(&cold_boot).iter().all(|said| *said == taken),
            "{dir}"
        );
    }
}

/// The simulated console, whose port takes a moment to tell that it closed.
struct Slowly(SimWorld, SimConsole);

impl Console for Slowly {
    fn open(&mut self, deadline: Nanos) -> Result<Nanos, DeviceError> {
        self.1.open(deadline)
    }

    fn receive(&mut self, deadline: Nanos) -> Result<Received, DeviceError> {
        let received = self.1.receive(deadline);
        if let Ok(Received::Closed { at }) = received {
            self.0.wait_until(at.saturating_add(Nanos(50_000)));
        }
        received
    }

    fn send(&mut self, bytes: &[u8]) -> Result<Nanos, DeviceError> {
        self.1.send(bytes)
    }

    fn close(&mut self) -> Result<(), DeviceError> {
        self.1.close()
    }
}

#[test]
fn the_events_of_two_devices_that_fail_at_once_stand_in_order() {
    // Both are unplugged while the injector connects.
    let says: fn(&mut Knobs) = |knobs| knobs.injector.says_after = ms(400);
    let (whole, ..) = boot("both-at", &pressing(), &instance(), says);
    let attach = names(&whole.events)
        .iter()
        .position(|name| name == "Attach");
    let gone = Nanos(whole.events[attach.unwrap()].at_ns + 100 * MS);
    let env = TestEnv::new(|knobs| {
        says(knobs);
        knobs.console.closes_at = Some(gone);
        knobs.capture.fails_from = Some(gone);
    });
    let world = env.world.clone();
    env.change.replace(Some(Box::new(move |bench| {
        let console = SimConsole::new(&world, script());
        bench.console = Box::new(Slowly(world, console));
    })));
    let ran = Files::new("both-gone", &pressing(), &instance()).run("out", &[], &env);
    let cold_boot = ran.receipt().entries[0].cold_boots[0].clone();
    assert_eq!(ran.status, cli::BENCH_FAULT);
    for role in [Role::Capture, Role::Console] {
        let mut broken = broken(&cold_boot).into_iter();
        assert!(broken.any(|error| error.0 == role), "{role:?}");
    }
    let ordered = |cold_boot: &ColdBootRecord| {
        let failed = failures(cold_boot);
        failed.iter().all(|check| check.0 != "power.order")
    };
    assert!(ordered(&cold_boot));
    // The board stops its signal, and the console closes just after the frame
    // that shows it.
    let dark = |knobs: &mut Knobs| {
        says(knobs);
        knobs.capture.no_signal = gone..ms(3_600_000);
    };
    let lost = |cold_boot: &ColdBootRecord| {
        let state = SignalSeen::Lost;
        let lost = EventKind::DisplaySignal { state };
        let mut events = cold_boot.events.iter();
        let lost = events.find(|event| event.event == lost && event.at_ns >= gone.0);
        lost.map(|event| event.at_ns)
    };
    let at = lost(&boot("dark", &pressing(), &instance(), dark).0).unwrap();
    let (cold_boot, ..) = boot("dark-closed", &pressing(), &instance(), |knobs| {
        dark(knobs);
        knobs.console.closes_at = Some(Nanos(at + 1));
    });
    assert_eq!(broken(&cold_boot), [(Role::Console, "the console closed")]);
    assert!(lost(&cold_boot) == Some(at) && ordered(&cold_boot));
}

/// The board of [`script`], which writes more than 1000 bytes at once at `at` ms
/// after the power on.
fn noisy(at: u64) -> ScriptProvider {
    let mut quiet = script();
    Box::new(move |power_on, files| {
        let mut script = quiet(power_on, files);
        let noise = vec![chunk(at, "syn noise of a board that stopped"); 40];
        script.chunks.extend(noise);
        script.chunks.sort_by_key(|(at, _)| *at);
        script
    })
}

/// `plan` with room for 1000 bytes of console output.
fn small(plan: &str) -> String {
    let limit = "cold_boots = 1\nmax_capture_bytes = 1000\n";
    edited(plan, "cold_boots = 1\n", limit)
}

#[test]
fn a_hold_that_is_not_taken_does_not_hide_why_the_cold_boot_ended() {
    // The board takes no key and writes a lot while the run waits for it to take
    // one.
    let untaken: fn(&mut Knobs) = |knobs| knobs.injector.never_taken = true;
    let env = TestEnv::new(untaken);
    env.script.replace(Some(noisy(350)));
    let ran = Files::new("hold-full", &small(&alone(HOLD)), &instance()).run("out", &[], &env);
    let cold_boot = ran.receipt().entries[0].cold_boots[0].clone();
    assert_eq!(
        (ran.status, end(&cold_boot)),
        (cli::FAIL, Some(EndReason::ByteLimit))
    );
    assert_eq!(cold_boot.serial.bytes_base64.0.len(), 1000);
    for expected in [
        ("console.byte_limit", "console", Outcome::Fail),
        ("step.taken", "0", Outcome::Fail),
    ] {
        let failed = failures(&cold_boot);
        assert!(failed.contains(&expected), "{failed:?}");
    }
    // The capture device is unplugged meanwhile.
    let plan = plan_of(&(HOLD.to_string() + &shows(NEW, 500)));
    let (whole, ..) = boot("hold-at", &plan, &instance(), untaken);
    assert_eq!(end(&whole), Some(EndReason::StepTimeout));
    let sent = names(&whole.events)
        .iter()
        .position(|name| name == "Inject");
    let gone = Nanos(whole.events[sent.unwrap()].at_ns + 50 * MS);
    let (cold_boot, _, status) = boot("hold-gone", &plan, &instance(), |knobs| {
        untaken(knobs);
        knobs.capture.fails_from = Some(gone);
    });
    assert_eq!(
        (status, end(&cold_boot)),
        (cli::BENCH_FAULT, Some(EndReason::DeviceError))
    );
}

#[test]
fn what_ended_a_cold_boot_first_is_why_it_ended() {
    // The capture device is unplugged when the injector is told to connect, and
    // the board writes more than there is room for just after.
    let slow: fn(&mut Knobs) = |knobs| {
        knobs.injector.sends_after = ms(1);
        knobs.injector.says_after = ms(400);
    };
    let (whole, ..) = boot("first-at", &pressing(), &instance(), slow);
    let at = |name: &str| {
        let place = names(&whole.events).iter().position(|seen| seen == name);
        whole.events[place.unwrap()].at_ns
    };
    let (on, attach) = (at("Power"), at("Attach"));
    let env = TestEnv::new(|knobs| {
        slow(knobs);
        knobs.capture.fails_from = Some(Nanos(attach));
    });
    env.script.replace(Some(noisy((attach - on) / MS + 2)));
    let ran = Files::new("first-link", &small(&pressing()), &instance()).run("out", &[], &env);
    let cold_boot = ran.receipt().entries[0].cold_boots[0].clone();
    assert_eq!(end(&cold_boot), Some(EndReason::DeviceError));
    // The steps that wait for the picture of a key do not fit once it is sent,
    // and the board writes as much while it takes the key.
    let plan = small(&plan_with_too_many_looks());
    let env = TestEnv::new(|knobs| knobs.injector.taken_after = ms(50));
    env.script.replace(Some(noisy(402)));
    let ran = Files::new("first-key", &plan, &instance()).run("out", &[], &env);
    let cold_boot = ran.receipt().entries[0].cold_boots[0].clone();
    assert_eq!(end(&cold_boot), Some(EndReason::LookLimit));
}

/// The simulated injector, on a host that does something else for this long
/// each time that the injector had nothing to say.
struct Preempted(SimWorld, SimInjector, Nanos);

impl Preempted {
    fn after<T>(&self, said: T, nothing: bool) -> T {
        if nothing {
            self.0.wait_until(self.0.now().saturating_add(self.2));
        }
        said
    }
}

impl KeyInjector for Preempted {
    fn sends(&self, key: Key) -> bool {
        self.1.sends(key)
    }

    fn link(&mut self, connect: bool) -> Result<Nanos, DeviceError> {
        self.1.link(connect)
    }

    fn linked(&mut self, deadline: Nanos) -> Result<Option<LinkSaid>, DeviceError> {
        let said = self.1.linked(deadline)?;
        Ok(self.after(said, said.is_none()))
    }

    fn send(&mut self, report: Report) -> Result<Nanos, DeviceError> {
        self.1.send(report)
    }

    fn taken(&mut self, deadline: Nanos) -> Result<Answer, DeviceError> {
        let answer = self.1.taken(deadline)?;
        let nothing = answer.word == Word::None;
        Ok(self.after(answer, nothing))
    }
}

#[test]
fn what_an_injector_said_in_time_counts_though_the_run_asks_for_it_later() {
    let run = |dir: &str, plan: &str, set: fn(&mut Knobs)| {
        let env = TestEnv::new(set);
        let world = env.world.clone();
        env.change.replace(Some(Box::new(move |bench| {
            let injector = SimInjector::new(&world);
            bench.input = Some(Box::new(Preempted(world, injector, ms(50))));
        })));
        let ran = Files::new(dir, plan, &instance()).run("out", &[], &env);
        let cold_boot = ran.receipt().entries[0].cold_boots[0].clone();
        (cold_boot, ran.status)
    };
    // The run asks every 54 ms. Each word comes just when its time is over, 500 ms
    // for the keyboard and 100 ms for the key.
    let (cold_boot, status) = run("asks-late", &pressing(), |knobs| {
        knobs.injector.says_after = ms(500);
        knobs.injector.taken_after = ms(100);
    });
    assert_eq!((failures(&cold_boot), status), (Vec::new(), cli::PASS));
    // What the console gave from the boot timeout on is not taken all the same.
    let step = PRESS.replace("taken_within_ms = 100", "taken_within_ms = 3000");
    let never: fn(&mut Knobs) = |knobs| knobs.injector.never_taken = true;
    let (cold_boot, status) = run("asks-at-last", &alone(&step), never);
    assert_eq!(
        (status, end(&cold_boot)),
        (cli::FAIL, Some(EndReason::BootTimeout))
    );
    assert!(lasted(&cold_boot) > 1_500 * MS);
    let said = String::from_utf8_lossy(&cold_boot.serial.bytes_base64.0);
    assert!(
        said.contains("ready") && !said.contains("key seq"),
        "{said}"
    );
}

#[test]
fn an_interrupt_ends_the_waits_for_the_board() {
    // While no board asks for the payload, and while the board has not taken
    // a key.
    static FLAG: AtomicI32 = AtomicI32::new(0);
    let nobody: fn(&mut Knobs) = |knobs| knobs.loader.no_board = true;
    let untaken: fn(&mut Knobs) = |knobs| knobs.injector.never_taken = true;
    let load = moment("interrupts-load", "Attach") + 100 * MS;
    let key = moment("interrupts-key", "Inject") + 50 * MS;
    for (dir, set, from) in [
        ("interrupted-load", nobody, load),
        ("interrupted-key", untaken, key),
    ] {
        FLAG.store(0, Ordering::SeqCst);
        let env = TestEnv::new(|knobs| {
            set(knobs);
            let interrupts: fn(Nanos) -> Captured = |at| {
                FLAG.store(2, Ordering::SeqCst);
                Captured::Deadline { at }
            };
            knobs.capture.gives = Some((Nanos(from), interrupts));
        });
        let catches = |bench: &mut Bench| bench.interrupt = Interrupt::of(&FLAG);
        env.change.replace(Some(Box::new(catches)));
        let ran = Files::new(dir, &pressing(), &instance()).run("out", &[], &env);
        assert_eq!(ran.status, cli::INTERRUPTED, "{dir}");
        let commands = env.world.power_commands();
        let [_, (_, PowerState::On), (off, PowerState::Off), ..] = commands[..] else {
            panic!("{dir}: {commands:?}");
        };
        let soon = Nanos(from)..=Nanos(from + 20 * MS);
        assert!(soon.contains(&off), "{dir}: {off:?}");
    }
}

#[test]
fn a_run_measures_while_the_board_takes_a_key() {
    let plan = edited(
        &pressing(),
        "taken_within_ms = 100",
        "taken_within_ms = 400",
    );
    let slow = |knobs: &mut Knobs| knobs.injector.taken_after = ms(390);
    let (cold_boot, _, status) = boot("slow-key", &plan, &instance(), slow);
    assert_eq!((failures(&cold_boot), status), (Vec::new(), cli::PASS));
    let running = &cold_boot.measurements[0];
    assert!(running.samples >= 4 && running.lost == 0, "{running:?}");
}

#[test]
fn the_signals_are_set_in_the_order_of_the_board() {
    let env = TestEnv::new(|_| {});
    let ran = Files::new("signals", &pressing(), &two_signals()).run("out", &[], &env);
    assert_eq!(ran.status, cli::PASS);
    let expected = [
        ("usb_boot", Level::Low),
        ("radio", Level::High),
        ("usb_boot", Level::High),
    ];
    assert_eq!(set_on(&env.world), expected);
}

/// The instance configuration in which the tool sets two signals.
fn two_signals() -> String {
    let by_hand = "[[board_state]]\nsignal = \"radio\"\nset_by = \"hand\"\nstated = \"high\"\n\n";
    let by_tool = "[[board_state]]\nsignal = \"radio\"\nset_by = \"tool\"\n\n";
    let boots = "[[board_state]]\nsignal = \"usb_boot\"\n";
    let instance = edited(&instance(), by_hand, "");
    edited(&instance, boots, &[by_tool, boots].concat())
}

/// The signals that were set on `world`.
fn set_on(world: &SimWorld) -> Vec<(&'static str, Level)> {
    let known = |name: &str| {
        ["usb_boot", "radio"]
            .into_iter()
            .find(|known| *known == name)
    };
    let set = world.signals_set();
    set.iter()
        .map(|(_, name, level)| (known(name).unwrap(), *level))
        .collect()
}

#[test]
fn a_capture_device_that_fails_before_the_power_on_keeps_the_supply_off() {
    // This board has its console, and the capture device, open first.
    let first =
        "[\"open_console\", \"wait_off_interval\", \"publish\", \"set_signals\", \"power_on\"]";
    let order =
        "[\"wait_off_interval\", \"publish\", \"set_signals\", \"open_console\", \"power_on\"]";
    let board: &'static str = edited(BOARD, order, first).leak();
    let console = "[console]\nready_timeout_ms = ";
    let instance = edited(
        &two_signals(),
        &format!("{console}2000"),
        &format!("{console}3000"),
    );
    let run = |dir: &str, set: &dyn Fn(&mut Knobs)| {
        let mut env = TestEnv::new(|knobs| set(knobs));
        env.boards[1] = board;
        let ran = Files::new(dir, &pressing(), &instance).run("out", &[], &env);
        let cold_boot = ran.receipt().entries[0].cold_boots[0].clone();
        (cold_boot, ran.status, set_on(&env.world))
    };
    let (whole, status, set) = run("opens-first", &|_| {});
    assert_eq!((status, set.len()), (cli::PASS, 3));
    let first = |cold_boot: &ColdBootRecord, name: &str| {
        let place = names(&cold_boot.events)
            .iter()
            .position(|seen| seen == name);
        cold_boot.events[place.unwrap()].at_ns
    };
    let at = |name: &str| first(&whole, name);
    // While the supply stays off, and while the first signal is set: then the
    // second one is set all the same.
    let takes = 100 * MS;
    for (dir, gone, count) in [
        ("fails-off", at("CaptureReady") + 500 * MS, 0),
        ("fails-signals", at("SetSignal") + takes / 2, 2),
    ] {
        let (cold_boot, status, set) = run(dir, &|knobs| {
            knobs.signals.takes = Nanos(takes);
            knobs.capture.fails_from = Some(Nanos(gone));
        });
        assert_eq!((status, end(&cold_boot)), (cli::BENCH_FAULT, None), "{dir}");
        assert!(!powered(&cold_boot), "{dir}");
        let expected = [("usb_boot", Level::Low), ("radio", Level::High)];
        assert_eq!(set, expected[..count], "{dir}");
        let broken = broken(&cold_boot);
        assert!(broken.iter().all(|error| error.0 == Role::Capture), "{dir}");
        let late = first(&cold_boot, "DeviceError") - gone;
        assert!(late <= takes / 2, "{dir}: {late}");
    }
    // On a board whose supply goes on right after the off interval, it fails in
    // the last millisecond of it.
    let last =
        "[\"publish\", \"open_console\", \"set_signals\", \"wait_off_interval\", \"power_on\"]";
    let board: &'static str = edited(BOARD, order, last).leak();
    let run_last = |dir: &str, gone: Option<Nanos>| {
        let mut env = TestEnv::new(|knobs| knobs.capture.fails_from = gone);
        env.boards[1] = board;
        let ran = Files::new(dir, &pressing(), &instance).run("out", &[], &env);
        ran.receipt().entries[0].cold_boots[0].clone()
    };
    let on = first(&run_last("fails-never", None), "Power");
    let cold_boot = run_last("fails-last", Some(Nanos(on - MS)));
    assert!(!powered(&cold_boot));
    // Nor is a payload published once it has failed, while the signals are set
    // or while the console gets ready, on boards that have this before it.
    for (dir, steps, seen, later) in [
        (
            "signals-publish",
            "[\"open_console\", \"wait_off_interval\", \"set_signals\", \"publish\", \"power_on\"]",
            "SetSignal",
            takes / 2,
        ),
        (
            "console-publish",
            "[\"wait_off_interval\", \"open_console\", \"publish\", \"set_signals\", \"power_on\"]",
            "CaptureReady",
            1_000 * MS,
        ),
    ] {
        let board: &'static str = edited(BOARD, order, steps).leak();
        let run = |dir: &str, gone: Option<Nanos>| {
            let mut env = TestEnv::new(|knobs| {
                knobs.signals.takes = Nanos(takes);
                knobs.console.ready_after = ms(2_500);
                knobs.capture.fails_from = gone;
            });
            env.boards[1] = board;
            let ran = Files::new(dir, &pressing(), &instance).run("out", &[], &env);
            let entry = ran.receipt().entries[0].clone();
            let published = names(&entry.events).contains(&"Switch".into());
            (published, entry.cold_boots[0].clone())
        };
        let (published, whole) = run(dir, None);
        assert!(published && powered(&whole), "{dir}");
        let gone = Nanos(first(&whole, seen) + later);
        let (published, cold_boot) = run(&format!("{dir}-fails"), Some(gone));
        assert!(!published && !powered(&cold_boot), "{dir}");
        let broken = broken(&cold_boot);
        assert!(!broken.is_empty(), "{dir}");
        assert!(broken.iter().all(|error| error.0 == Role::Capture), "{dir}");
    }
    // The console is ready only once the off interval has passed, and only then
    // does the device give a change of its signal from before.
    let late = |knobs: &mut Knobs| knobs.console.ready_after = ms(2_500);
    let ready = Nanos(first(&run("opens-late", &late).0, "ConsoleReady"));
    static ASKED: AtomicU64 = AtomicU64::new(0);
    let before: fn(Nanos) -> Captured = |at| match ASKED.fetch_add(1, Ordering::SeqCst) {
        0 => Captured::Deadline { at },
        _ => Captured::Signal {
            at: Nanos(at.0 - 1_000 * MS),
            state: SignalSeen::Lost,
        },
    };
    let (cold_boot, ..) = run("fails-late", &|knobs| {
        late(knobs);
        knobs.capture.gives = Some((ready, before));
    });
    assert!(!powered(&cold_boot));
    assert_eq!(broken(&cold_boot).len(), 1);
    let failed = failures(&cold_boot);
    assert!(
        failed.iter().all(|check| check.0 != "power.order"),
        "{failed:?}"
    );
}

#[test]
fn a_capture_device_that_gives_later_frames_is_not_silent() {
    static SEQUENCE: AtomicU64 = AtomicU64::new(1);
    let ahead: fn(Nanos) -> Captured = |at| {
        Captured::Frame(Frame {
            sequence: SEQUENCE.fetch_add(1, Ordering::SeqCst),
            at: at.saturating_add(ms(40)),
            bytes: frame(OLD),
        })
    };
    let short = edited(
        &instance(),
        "ready_timeout_ms = 5000",
        "ready_timeout_ms = 30",
    );
    let (cold_boot, _, status) = boot("ahead", &pressing(), &short, |knobs| {
        knobs.capture.cannot_tell = true;
        knobs.capture.gives = Some((Nanos(0), ahead));
    });
    assert_eq!(broken(&cold_boot), []);
    assert_eq!(
        (status, end(&cold_boot)),
        (cli::FAIL, Some(EndReason::StepTimeout))
    );
}

/// The simulated meter of the supply, whose first sample from a time on takes
/// this long.
struct Slow(SimWorld, SimSupplyMeter, Nanos, Nanos);

impl SupplyMeter for Slow {
    fn sample(&mut self) -> Result<Option<Sample>, String> {
        let sample = SupplyMeter::sample(&mut self.1);
        if self.0.now() >= self.3 {
            self.0.wait_until(self.0.now().saturating_add(self.2));
            self.3 = Nanos(u64::MAX);
        }
        sample
    }
}

/// The simulated capture device, which takes this long once from a time on.
struct Copies(SimWorld, Box<dyn DisplayCapture>, Nanos, Nanos);

impl DisplayCapture for Copies {
    fn open(&mut self, deadline: Nanos) -> Result<Nanos, DeviceError> {
        self.1.open(deadline)
    }

    fn capabilities(&mut self) -> Result<CaptureCapabilities, DeviceError> {
        self.1.capabilities()
    }

    fn next(&mut self, deadline: Nanos) -> Result<Captured, DeviceError> {
        if self.0.now() >= self.3 {
            self.0.wait_until(self.0.now().saturating_add(self.2));
            self.3 = Nanos(u64::MAX);
        }
        self.1.next(deadline)
    }

    fn close(&mut self) -> Result<(), DeviceError> {
        self.1.close()
    }
}

/// A console that stamps each chunk when it arrives, as a real port does, also
/// when the run asks for it later. It answers nothing.
struct Arrives(SimWorld, VecDeque<(Nanos, Vec<u8>)>);

impl Console for Arrives {
    fn open(&mut self, _: Nanos) -> Result<Nanos, DeviceError> {
        Ok(self.0.now())
    }

    fn receive(&mut self, deadline: Nanos) -> Result<Received, DeviceError> {
        let held = self.1.pop_front_if(|(at, _)| *at <= deadline);
        let until = held.as_ref().map_or(deadline, |(at, _)| *at);
        let now = self.0.wait_until(until);
        Ok(match held {
            Some((at, bytes)) => Received::Bytes { at, bytes },
            None => Received::Deadline { at: now },
        })
    }

    fn send(&mut self, _: &[u8]) -> Result<Nanos, DeviceError> {
        Ok(self.0.now())
    }

    fn close(&mut self) -> Result<(), DeviceError> {
        Ok(())
    }
}

#[test]
fn what_the_board_said_while_another_device_kept_the_run_busy_is_no_response() {
    let send =
        "{ after = \"ready\", send = \"?\\r\", expect = '^STATS seq=1', timeout_ms = 500 },\n";
    let plan = plan_of(&(send.to_string() + &shows(OLD, 500)));
    let on = moment("busy-at", "Power");
    // The board says it by itself 50 ms after it is ready. Just then a meter, or
    // the capture device, takes 200 ms, in which the boot timeout can pass: then
    // the run sends nothing any more, also when the board says nothing.
    for (busy, timeout, says) in [
        ("meter", 1_500, true),
        ("capture", 1_500, true),
        ("meter", 400, true),
        ("capture", 400, true),
        ("meter", 400, false),
        ("capture", 400, false),
    ] {
        let timeout_ms = format!("boot_timeout_ms = {timeout}");
        let plan = edited(&plan, "boot_timeout_ms = 60000", &timeout_ms);
        let env = TestEnv::new(|_| {});
        let world = env.world.clone();
        env.change.replace(Some(Box::new(move |bench| {
            let (from, takes) = (Nanos(on + 300 * MS), ms(200));
            let lines = [
                (1, "syn waits for usb"),
                (300, "ready"),
                (350, "STATS seq=1"),
            ];
            let lines = lines.map(|(at, line)| (Nanos(on + at * MS), chunk(at, line).1));
            let mut lines = VecDeque::from(lines);
            lines.truncate(if says { 3 } else { 2 });
            bench.console = Box::new(Arrives(world.clone(), lines));
            if busy == "meter" {
                let slow = Slow(world.clone(), SimSupplyMeter::new(&world), takes, from);
                bench.meters.insert("running".into(), Box::new(slow));
            } else {
                let capture = bench.capture.take().unwrap();
                bench.capture = Some(Box::new(Copies(world, capture, takes, from)));
            }
        })));
        let dir = format!("busy-{busy}-{timeout}-{says}");
        let ran = Files::new(&dir, &plan, &instance()).run("out", &[], &env);
        let cold_boot = ran.receipt().entries[0].cold_boots[0].clone();
        assert_eq!(ran.status, cli::FAIL, "{busy}");
        let sent = names(&cold_boot.events).contains(&"Send".into());
        assert_eq!(sent, timeout > 500, "{busy} {timeout}");
        let failed = failures(&cold_boot);
        assert!(
            failed.contains(&("step.response", "0", Outcome::Fail)),
            "{busy}: {failed:?}"
        );
    }
}

#[test]
fn a_wait_for_a_picture_starts_once_a_meter_let_the_run_go_on() {
    let step = shows(OLD, 500).replace(" },", ", since = \"none\" },");
    let step = edited(&step, "{ ", "{ after = \"ready\", ");
    let on = moment("waits-at", "Power");
    let env = TestEnv::new(|_| {});
    let world = env.world.clone();
    // A meter takes 200 ms just when the board says that it is ready.
    env.change.replace(Some(Box::new(move |bench| {
        let lines = [(1, "syn waits for usb"), (300, "ready"), (900, "halted")];
        let lines = lines.map(|(at, line)| (Nanos(on + at * MS), chunk(at, line).1));
        bench.console = Box::new(Arrives(world.clone(), lines.into()));
        let (takes, from) = (ms(200), Nanos(on + 300 * MS));
        let slow = Slow(world.clone(), SimSupplyMeter::new(&world), takes, from);
        bench.meters.insert("running".into(), Box::new(slow));
    })));
    let ran = Files::new("waits", &plan_of(&step), &instance()).run("out", &[], &env);
    let cold_boot = ran.receipt().entries[0].cold_boots[0].clone();
    let waits = |event: &&Event| matches!(event.event, EventKind::AwaitRegion { .. });
    let waits = cold_boot.events.iter().find(waits).unwrap().at_ns;
    assert!(waits >= on + 500 * MS, "{}", waits - on);
    let failed = failures(&cold_boot);
    assert!(
        failed.iter().all(|check| check.0 != "step.region"),
        "{failed:?}"
    );
}

/// The simulated meter of the supply when each sample takes it 50 ms, from this
/// time on, and is there half a millisecond before the next one begins.
struct Converts(SimSupplyMeter, SimWorld, u64, u64);

impl SupplyMeter for Converts {
    fn sample(&mut self) -> Result<Option<Sample>, String> {
        let done = (self.1.now().0 + MS / 2).saturating_sub(self.2) / (50 * MS);
        if done <= self.3 {
            return Ok(None);
        }
        self.3 = done;
        let at_ns = self.2 + done * 50 * MS - MS / 2;
        let sample = SupplyMeter::sample(&mut self.0)?;
        Ok(sample.map(|sample| Sample { at_ns, ..sample }))
    }
}

#[test]
fn a_stretch_that_ends_has_the_sample_of_its_last_period() {
    let plan = edited(
        &pressing(),
        "period_ms = 1000, max_lost = 2",
        "period_ms = 50, max_lost = 0",
    );
    let plan = edited(
        &plan,
        "end = { marker = \"ready\" }",
        "end = { marker = \"halted\" }",
    );
    let on = moment("converts-at", "Power");
    let mut quiet = script();
    let halts: ScriptProvider = Box::new(move |power_on, files| {
        let mut script = quiet(power_on, files);
        script.chunks.insert(2, chunk(500, "halted"));
        script
    });
    let env = TestEnv::new(|_| {});
    env.script.replace(Some(halts));
    let world = env.world.clone();
    env.change.replace(Some(Box::new(move |bench| {
        let converts = Converts(SimSupplyMeter::new(&world), world, on + 300 * MS, 0);
        bench.meters.insert("core".into(), Box::new(converts));
    })));
    let ran = Files::new("converts", &plan, &instance()).run("out", &[], &env);
    let cold_boot = ran.receipt().entries[0].cold_boots[0].clone();
    assert_eq!((failures(&cold_boot), ran.status), (Vec::new(), cli::PASS));
    let core = &cold_boot.measurements[1];
    assert_eq!(core.to_ns, Some(on + 500 * MS));
    assert_eq!((core.samples, core.lost), (4, 0), "{core:?}");
    assert!(core.current.is_some());
}

#[test]
fn a_picture_that_comes_after_the_boot_timeout_is_too_late() {
    let (cold_boot, ..) = boot("in-time", &pressing(), &instance(), |_| {});
    let on = cold_boot.events.iter().find(|event| is_power_on(event));
    let on = on.unwrap().at_ns;
    let taken = cold_boot.events.iter().find_map(|event| match event.event {
        EventKind::Inject { taken_at_ns, .. } => taken_at_ns,
        _ => None,
    });
    // The field is there with the first frame after this, less than a
    // millisecond after the boot timeout.
    let shown = (taken.unwrap() + DRAWS).div_ceil(16_666_666) * 16_666_666;
    let timeout = (shown - on) / MS;
    assert!(on + timeout * MS < shown);
    // A sample that is due before the timeout takes until after the frame.
    let plan = edited(
        &pressing(),
        "boot_timeout_ms = 1500",
        &format!("boot_timeout_ms = {timeout}"),
    );
    let period = format!("\"running\", period_ms = {}", timeout - 10);
    let plan = edited(&plan, "\"running\", period_ms = 100", &period);
    // When the sample takes more than ten frame periods, the capture device,
    // which gave every frame, did not stall.
    for (dir, takes) in [("too-late", 30), ("much-too-late", 240)] {
        let env = TestEnv::new(|_| {});
        let world = env.world.clone();
        env.change.replace(Some(Box::new(move |bench| {
            let meter = SimSupplyMeter::new(&world);
            let slow = Slow(world, meter, ms(takes), Nanos(shown - 50 * MS));
            bench.meters.insert("running".into(), Box::new(slow));
        })));
        let ran = Files::new(dir, &plan, &instance()).run("out", &[], &env);
        let cold_boot = ran.receipt().entries[0].cold_boots[0].clone();
        assert_eq!(
            (ran.status, end(&cold_boot)),
            (cli::FAIL, Some(EndReason::BootTimeout)),
            "{dir}"
        );
        let failed = [("step.region", "1", Outcome::Fail)];
        assert_eq!(failures(&cold_boot), failed, "{dir}");
        // The run looked at the display again only after that frame.
        assert!(on + lasted(&cold_boot) > shown, "{dir}");
    }
}

/// The simulated meter that confirms the supply, whose driver panics from this
/// time on.
struct Panics(SimWorld, MeterConfirm<SimSupplyMeter>, Nanos);

impl PowerConfirm for Panics {
    fn quantity(&self) -> Quantity {
        self.1.quantity()
    }

    fn read(&mut self) -> Result<Measurement, DeviceError> {
        assert!(self.0.now() < self.2, "an error of the tool");
        self.1.read()
    }
}

#[test]
fn a_run_says_that_the_power_off_is_not_confirmed_when_the_driver_of_the_meter_panics() {
    let on = Nanos(moment("meter-panics-at", "Power") + 50 * MS);
    let env = TestEnv::new(|_| {});
    let world = env.world.clone();
    env.change.replace(Some(Box::new(move |bench| {
        let meter = SimSupplyMeter::of(&world, bench.confirm.quantity());
        bench.confirm = Box::new(Panics(world, MeterConfirm(meter), on));
    })));
    let files = Files::new("meter-panics", &pressing(), &instance());
    let ran = panic::catch_unwind(AssertUnwindSafe(|| files.run("out", &[], &env)));
    assert!(ran.is_err(), "the panic goes on once the supply is off");
    let commands: Vec<_> = env
        .world
        .power_commands()
        .iter()
        .map(|sent| sent.1)
        .collect();
    assert_eq!(commands, [PowerState::Off, PowerState::On, PowerState::Off]);
    let said = "the run stopped; readings did not confirm the power off";
    assert_eq!(env.said.borrow()[..], [said]);

    // It panics only when the supply is switched off once more after an
    // interrupt: the run ends as one that was interrupted does.
    static FLAG: AtomicI32 = AtomicI32::new(0);
    let interrupted = |dir: &str, panics_from: Nanos| {
        FLAG.store(0, Ordering::SeqCst);
        let env = TestEnv::new(|knobs| {
            let interrupts: fn(Nanos) -> Captured = |at| {
                FLAG.store(2, Ordering::SeqCst);
                Captured::Deadline { at }
            };
            knobs.capture.gives = Some((on, interrupts));
        });
        let world = env.world.clone();
        env.change.replace(Some(Box::new(move |bench| {
            bench.interrupt = Interrupt::of(&FLAG);
            let meter = SimSupplyMeter::of(&world, bench.confirm.quantity());
            bench.confirm = Box::new(Panics(world, MeterConfirm(meter), panics_from));
        })));
        let ran = Files::new(dir, &pressing(), &instance()).run("out", &[], &env);
        assert_eq!(ran.status, cli::INTERRUPTED, "{dir}");
        let commands = env.world.power_commands();
        assert_eq!(commands.len(), 4, "{dir}");
        (commands[3].0, env.said.take())
    };
    let (again, _) = interrupted("interrupted-reads", ms(3_600_000));
    let (_, said) = interrupted("interrupted-panics", Nanos(again.0 + 1));
    let expected = "the run was interrupted; readings did not confirm the power off";
    assert_eq!(said, [expected]);
}

#[test]
fn no_wait_for_the_injector_goes_past_the_boot_timeout() {
    // The board would take the key two seconds after it was sent.
    let late = |knobs: &mut Knobs| knobs.injector.taken_after = ms(2_000);
    for (name, step) in [("press", PRESS), ("hold", HOLD)] {
        let step = edited(step, "taken_within_ms = 100", "taken_within_ms = 3000");
        let step = step.replace("hold_ms = 500", "hold_ms = 3000");
        let plan = edited(
            &alone(&step),
            "end = { marker = \"halted\" }",
            "end = { marker = \"ready\" }",
        );
        let (cold_boot, _, status) = boot(&format!("late-{name}"), &plan, &instance(), late);
        assert_eq!(
            (status, end(&cold_boot), lasted(&cold_boot)),
            (cli::FAIL, Some(EndReason::BootTimeout), 1_500 * MS),
            "{name}"
        );
        let untaken = [(Taken::No, Some(UsbState::Configured))];
        assert_eq!(reports(&cold_boot), untaken, "{name}");
        assert_eq!(failures(&cold_boot), [("step.taken", "0", Outcome::Fail)]);
    }
    // The injector would say after two seconds that it connected.
    let patient = edited(
        &instance(),
        "link_timeout_ms = 500",
        "link_timeout_ms = 5000",
    );
    let slow = |knobs: &mut Knobs| knobs.injector.says_after = ms(2_000);
    let (cold_boot, _, status) = boot("late-link", &pressing(), &patient, slow);
    assert_eq!(
        (status, end(&cold_boot), lasted(&cold_boot)),
        (cli::BENCH_FAULT, Some(EndReason::DeviceError), 1_500 * MS)
    );
}

#[test]
fn a_driver_of_the_injector_that_panics_does_not_keep_the_supply_on() {
    let attached = Nanos(moment("panics-at", "Attach"));
    let env = TestEnv::new(|knobs| knobs.injector.panics_from = Some(attached));
    let files = Files::new("panics", &pressing(), &instance());
    let ran = files.run("out", &[], &env);
    assert_eq!(ran.status, cli::BENCH_FAULT);
    let commands = env.world.power_commands();
    assert!(
        matches!(commands[..], [_, (_, PowerState::On), (_, PowerState::Off)]),
        "{commands:?}"
    );
    let receipt = ran.receipt();
    assert_eq!(
        broken(&receipt.entries[0].cold_boots[0]),
        [(Role::Input, "its driver stopped with an error of the tool")]
    );
    // So it is with the command `power-off`.
    let env = TestEnv::new(|knobs| knobs.injector.panics_from = Some(Nanos(0)));
    let line = [
        OsString::from("kyto-bench"),
        "power-off".into(),
        "--instance".into(),
        files.dir.join("instance.toml").into(),
    ];
    assert_eq!(cli::run(line, &env), cli::BENCH_FAULT);
    assert_eq!(env.world.power_commands().len(), 1);
}

#[test]
fn a_capture_device_that_goes_back_in_time_or_never_ends_is_a_fault() {
    let from = Nanos(moment("gives-from", "Attach"));
    let state = SignalSeen::Lost;
    // 20 ms before is after the first frame and before the last one.
    let again: fn(Nanos) -> Captured = |at| Captured::Signal {
        at: Nanos(at.0 - 20 * MS),
        state: SignalSeen::Lost,
    };
    let forever: fn(Nanos) -> Captured = |at| Captured::Signal {
        at,
        state: SignalSeen::Lost,
    };
    // It says that nothing came by a time, then gives what came at that time.
    static SAID: AtomicU64 = AtomicU64::new(0);
    let late: fn(Nanos) -> Captured = |at| match SAID.swap(at.0, Ordering::SeqCst) {
        0 => Captured::Deadline { at },
        said => Captured::Signal {
            at: Nanos(said),
            state: SignalSeen::Lost,
        },
    };
    // What it gives is of a time before it was ready.
    let old: fn(Nanos) -> Captured = |_| Captured::Signal {
        at: Nanos(0),
        state: SignalSeen::Lost,
    };
    // It gives a frame twice, and one that is a byte short.
    let twice: fn(Nanos) -> Captured = |at| {
        Captured::Frame(Frame {
            sequence: 1_000_000,
            at,
            bytes: frame(OLD),
        })
    };
    let short: fn(Nanos) -> Captured = |at| {
        Captured::Frame(Frame {
            sequence: 1_000_000,
            at,
            bytes: frame(OLD)[1..].to_vec(),
        })
    };
    // Each frame, or each change of the signal, that it gives at one time is a
    // little older than the one before it.
    static FRAMES: AtomicU64 = AtomicU64::new(0);
    let frames: fn(Nanos) -> Captured = |at| {
        let given = FRAMES.fetch_add(1, Ordering::SeqCst);
        Captured::Frame(Frame {
            sequence: 1_000_000 + given,
            at: Nanos(at.0 - given),
            bytes: frame(OLD),
        })
    };
    static CHANGES: AtomicU64 = AtomicU64::new(0);
    let changes: fn(Nanos) -> Captured = |at| Captured::Signal {
        at: Nanos(at.0 - CHANGES.fetch_add(1, Ordering::SeqCst)),
        state: SignalSeen::Lost,
    };
    for (dir, gives, detail) in [
        ("frames-back", frames, "out of order"),
        ("changes-back", changes, "out of order"),
        ("twice", twice, "a frame out of its order"),
        ("short", short, "a frame of another size"),
        ("again", again, "out of order"),
        ("old", old, "out of order"),
        ("after-deadline", late, "out of order"),
        ("forever", forever, "at once than a device holds"),
    ] {
        let set = |knobs: &mut Knobs| knobs.capture.gives = Some((from, gives));
        let (cold_boot, _, status) = boot(dir, &pressing(), &instance(), set);
        assert_eq!(
            (status, end(&cold_boot)),
            (cli::BENCH_FAULT, Some(EndReason::DeviceError)),
            "{dir}"
        );
        let [(Role::Capture, said)] = broken(&cold_boot)[..] else {
            panic!("{dir}: the capture device failed once");
        };
        assert!(said.contains(detail), "{dir}: {said}");
        // The state that it gave is there once at the most.
        let lost = EventKind::DisplaySignal { state };
        let times = cold_boot.events.iter().filter(|event| event.event == lost);
        assert!(times.count() <= 2, "{dir}");
    }
    // So is one whose changes from before it was ready are out of order.
    static EARLY: AtomicU64 = AtomicU64::new(3);
    let back: fn(Nanos) -> Captured = |_| Captured::Signal {
        at: Nanos(EARLY.fetch_sub(1, Ordering::SeqCst)),
        state: SignalSeen::Lost,
    };
    let set = |knobs: &mut Knobs| knobs.capture.gives = Some((Nanos(0), back));
    let (cold_boot, ..) = boot("back-early", &pressing(), &instance(), set);
    assert!(!powered(&cold_boot) && broken(&cold_boot)[0].1.contains("out of order"));
    // One that fails before the board is watched keeps the injector out.
    let early = Nanos(moment("on-at", "Power") + 50 * MS);
    let set = |knobs: &mut Knobs| knobs.capture.fails_from = Some(early);
    let (cold_boot, _, status) = boot("unplugged-early", &pressing(), &instance(), set);
    assert_eq!(
        (status, end(&cold_boot)),
        (cli::BENCH_FAULT, Some(EndReason::DeviceError))
    );
    assert!(!names(&cold_boot.events).contains(&"Attach".into()));
}

#[test]
fn a_key_that_the_injector_cannot_tell_of_is_a_fault_of_the_bench() {
    type Set = fn(&mut Knobs);
    // After a bus reset the receipt says how far the board has got since, and
    // that there was one: the state alone does not show it once the board
    // recognized the keyboard again.
    let reset = "a bus reset came before the injector saw the report taken";
    let other = "the simulated injector cannot tell what the board took";
    // It says what cannot be so, which tells no more than that it cannot tell.
    let outside =
        "the injector says that the board took the report at a time outside the wait for it";
    let disconnected =
        "the injector says that the board took the report while the keyboard was disconnected";
    let cases: [(&str, Set, UsbState, &str); 7] = [
        (
            "bus-reset",
            |knobs| knobs.injector.bus_reset = Some(UsbState::Reset),
            UsbState::Reset,
            reset,
        ),
        (
            "bus-reset-over",
            |knobs| knobs.injector.bus_reset = Some(UsbState::Configured),
            UsbState::Configured,
            reset,
        ),
        (
            "bus-reset-unsaid",
            |knobs| {
                knobs.injector.says = Some(|_| Answer {
                    word: Word::Unknown(Doubt::BusReset),
                    ..Answer::default()
                })
            },
            UsbState::Reset,
            reset,
        ),
        (
            "unsure",
            |knobs| knobs.injector.unsure = true,
            UsbState::Configured,
            other,
        ),
        (
            "taken-before-sent",
            |knobs| knobs.injector.says = Some(|at| says(Nanos(at.0 - 1), UsbState::Configured)),
            UsbState::Configured,
            outside,
        ),
        (
            "taken-later-than-now",
            |knobs| knobs.injector.says = Some(|at| says(Nanos(at.0 + 1), UsbState::Configured)),
            UsbState::Configured,
            outside,
        ),
        (
            "taken-while-disconnected",
            |knobs| knobs.injector.says = Some(|at| says(at, UsbState::Detached)),
            UsbState::Detached,
            disconnected,
        ),
    ];
    for (dir, set, usb, detail) in cases {
        let (cold_boot, _, status) = boot(dir, &pressing(), &instance(), set);
        assert_eq!(
            (status, end(&cold_boot)),
            (cli::BENCH_FAULT, Some(EndReason::DeviceError)),
            "{dir}"
        );
        assert_eq!(reports(&cold_boot), [(Taken::Unknown, Some(usb))], "{dir}");
        let mut events = cold_boot.events.iter();
        let said = events.find_map(|event| match &event.event {
            EventKind::DeviceError { role, detail } => Some((*role, &detail[..])),
            _ => None,
        });
        assert_eq!(said, Some((Role::Input, detail)), "{dir}");
        let failed = failures(&cold_boot);
        for (rule, subject) in [("step.taken", "0"), ("device.error", "input")] {
            let expected = (rule, subject, Outcome::Fault);
            assert!(failed.contains(&expected), "{expected:?} is in {failed:?}");
        }
    }
    // The cold boot ends at once, so a key that was to be held has no release.
    let set: Set = |knobs| knobs.injector.says = Some(|at| says(at, UsbState::Detached));
    let (cold_boot, ..) = boot("held-while-disconnected", &alone(HOLD), &instance(), set);
    let pressed = [(Taken::Unknown, Some(UsbState::Detached))];
    assert_eq!(reports(&cold_boot), pressed);
}

#[test]
fn a_server_that_does_not_answer_keeps_the_supply_off() {
    let network = NETWORK.replace("PAYLOAD", Sha256::of(PAYLOAD).as_str());
    let whole = plan();
    let first = whole.find("[[entries]]").unwrap();
    let plan = whole[..first].to_string() + &network;
    let silent = |knobs: &mut Knobs| knobs.tftp.answers = Some(false);
    let (cold_boot, _, status) = boot("no-server", &plan, &instance(), silent);
    assert_eq!(status, cli::BENCH_FAULT);
    assert!(!powered(&cold_boot));
    let failed = failures(&cold_boot);
    assert!(
        failed.contains(&("device.error", "delivery", Outcome::Fault)),
        "{failed:?}"
    );
}

#[test]
fn a_meter_that_stops_costs_its_numbers_and_no_verdict() {
    // One sample is there 150 ms after the stretch has started.
    let on = moment("meter-on", "Power");
    let stops = |knobs: &mut Knobs| knobs.meter.stops_at = Some(Nanos(on + 150 * MS));
    let (cold_boot, _, status) = boot("meter", &pressing(), &instance(), stops);
    assert_eq!((failures(&cold_boot), status), (Vec::new(), cli::PASS));
    let running = &cold_boot.measurements[0];
    assert!(running.samples > 0 && running.lost > 0 && running.voltage.is_none());
    assert_eq!(
        running.failure.as_deref(),
        Some("the simulated meter stopped")
    );
    // One that has no sample yet did not fail.
    let starts = |knobs: &mut Knobs| knobs.meter.starts_at = Nanos(on + 150 * MS);
    let (cold_boot, _, status) = boot("meter-late", &pressing(), &instance(), starts);
    assert_eq!((failures(&cold_boot), status), (Vec::new(), cli::PASS));
    let running = &cold_boot.measurements[0];
    assert_eq!((running.lost, running.failure.as_deref()), (1, None));
    assert!(running.samples > 0);
    // One that the bench did not find has failed also when its stretch never
    // started.
    let plan = edited(&pressing(), "from = \"ready\", to", "from = \"record\", to");
    let env = TestEnv::new(|_| {});
    let lacks = |bench: &mut Bench| assert!(bench.meters.remove("core").is_some());
    env.change.replace(Some(Box::new(lacks)));
    let ran = Files::new("no-meter", &plan, &instance()).run("out", &[], &env);
    assert_eq!(ran.status, cli::PASS);
    let receipt = ran.receipt();
    let absent = &receipt.entries[0].cold_boots[0].measurements[1];
    assert_eq!((absent.from_ns, absent.samples), (None, 0));
    assert_eq!(
        absent.failure.as_deref(),
        Some("the bench did not find this meter")
    );
}

/// The regions of a plan with one more, whose pixels take more than a
/// twenty-second of the 16 MiB for the looks of a cold boot.
const MOST: &str = "regions = [\n  { name = \"most\", x = 0, y = 0, width = 640, height = 409 },\n";

/// A step that waits for the picture of the key `one` in that region.
fn waits_for_most() -> String {
    let region = "{ expect_region = \"most\", method = \"exact\", sha256 = \"DIGEST\", timeout_ms = 100, since = \"one\" },\n";
    region.replace("DIGEST", Sha256::of(b"").as_str())
}

/// The plan with 22 such steps for one key.
fn plan_with_too_many_looks() -> String {
    let press = PRESS.replace("taken_within_ms", "label = \"one\", taken_within_ms");
    let plan = plan_of(&(press + &waits_for_most().repeat(22)));
    edited(&plan, "regions = [\n", MOST)
}

#[test]
fn looks_that_do_not_fit_end_the_cold_boot() {
    let plan = plan_with_too_many_looks();
    let (cold_boot, _, status) = boot("look-limit", &plan, &instance(), |_| {});
    assert_eq!(
        (status, end(&cold_boot)),
        (cli::FAIL, Some(EndReason::LookLimit))
    );
    let failed = failures(&cold_boot);
    assert!(
        failed.contains(&("display.look_limit", "capture", Outcome::Fail)),
        "{failed:?}"
    );
    // One after the other fit, however many: a step that is done with a match
    // holds no pixels.
    let seen = Sha256::of(&frame(OLD)[..3 * 640 * 409]);
    let looks = edited(&waits_for_most(), Sha256::of(b"").as_str(), seen.as_str());
    let looks = edited(&looks, "since = \"one\"", "since = \"none\"");
    let first = edited(&looks, "{ expect", "{ after = \"ready\", expect");
    let plan = plan_of(&(first + &looks.repeat(24)));
    let plan = edited(&plan, "regions = [\n", MOST);
    let plan = edited(
        &plan,
        "end = { marker = \"halted\" }",
        "end = { marker = \"ready\" }",
    );
    let (cold_boot, _, status) = boot("looks-fit", &plan, &instance(), |_| {});
    assert_eq!((failures(&cold_boot), status), (Vec::new(), cli::PASS));
    assert_eq!(cold_boot.observations.steps.len(), 25);
}

#[test]
fn a_record_that_does_not_come_ends_a_cold_boot_that_goes_on_after_a_step() {
    // The board does not know the text that asks for it.
    let plan = edited(&plan(), "send = \"record\\r\"", "send = \"records\\r\"");
    let (cold_boot, _, status) = boot("no-record", &plan, &instance(), |_| {});
    assert_eq!(
        (status, end(&cold_boot)),
        (cli::FAIL, Some(EndReason::StepTimeout))
    );
    let missing = ("system_log.incomplete", "system_log", Outcome::Fail);
    assert!(failures(&cold_boot).contains(&missing));
    // Its time is over also when the step before it failed long before its own
    // was.
    let released = "  { after = \"ready\", inject = \"release_all\", taken_within_ms = 100 },\n";
    let plan = edited(&plan, released, "");
    let shown_before = format!(
        "method = \"exact\", sha256 = \"{}\"",
        Sha256::of(&field(OLD))
    );
    let plan = edited(
        &plan,
        "method = \"tolerance\", picture = \"field-one\", max_channel_difference = 8, max_outliers_ppm = 5000",
        &shown_before,
    );
    let plan = edited(&plan, "timeout_ms = 2000", "timeout_ms = 100");
    let (cold_boot, ..) = boot("no-record-early", &plan, &instance(), |_| {});
    assert_eq!(end(&cold_boot), Some(EndReason::StepTimeout));
    let failed = failures(&cold_boot);
    assert!(
        failed.contains(&missing) && failed.contains(&("step.region", "6", Outcome::Fail)),
        "{failed:?}"
    );
}

#[test]
fn inputs_that_the_bench_cannot_use_are_errors_before_anything_is_powered() {
    let refused = |name: &str, plan: &str, spoil: &dyn Fn(&Path), options: &[&str]| {
        let files = Files::new(name, plan, &instance());
        spoil(&files.dir);
        let env = TestEnv::new(|_| {});
        let ran = files.run("out", options, &env);
        assert_eq!(ran.status, cli::INPUT_ERROR, "{name}");
        assert!(!ran.out.exists() && env.world.power_commands().is_empty());
        env.said.borrow().join("\n")
    };
    let nothing = |_: &Path| {};
    // The injector has no such key.
    let plan = pressing().replace("usage = 0x1E", "page = 0x09, usage = 1");
    let said = refused("no-key", &plan, &nothing, &[]);
    assert!(
        said.contains("the injector cannot send the usage 0x01 of the page 0x09"),
        "{said}"
    );
    // The picture is not there, is another one, or has another size.
    let picture = |bytes: Option<Vec<u8>>| {
        move |dir: &Path| {
            let path = dir.join("payload/field-one.rgb");
            match &bytes {
                Some(bytes) => fs::write(path, bytes).unwrap(),
                None => fs::remove_file(path).unwrap(),
            }
        }
    };
    let said = refused("no-picture", &self::plan(), &picture(None), &[]);
    assert!(said.contains("cannot read"), "{said}");
    let said = refused(
        "other-picture",
        &self::plan(),
        &picture(Some(field(NEW))),
        &[],
    );
    assert!(said.contains("the picture field-one"), "{said}");
    let short = picture(Some(field(PICTURE)[1..].to_vec()));
    let digest = Sha256::of(&field(PICTURE)[1..]);
    let plan = self::plan().replace(Sha256::of(&field(PICTURE)).as_str(), digest.as_str());
    let said = refused("short-picture", &plan, &short, &[]);
    assert!(said.contains("the picture field-one"), "{said}");

    // The options of a series: the wrong ones, no file, the part after the
    // last, a receipt of a run that is no part, a file that is no receipt and
    // a receipt of another plan.
    for options in [
        &["--count", "3"][..],
        &["--unrecorded", "1"],
        &["--series", "one", "--after", "x"],
        &["--after", "/no/such/receipt"],
    ] {
        refused("series", &pressing(), &nothing, options);
    }
    for options in [
        &["--series", "No Name"][..],
        &["--series", "one", "--count", "0"],
    ] {
        let said = refused("series", &pressing(), &nothing, options);
        assert!(said.contains("--series is a name such as"), "{said}");
    }
    let files = Files::new("parts", &pressing(), &instance());
    let last = ["--series", "one", "--count", "1"];
    assert_eq!(
        files.run("last", &last, &TestEnv::new(|_| {})).status,
        cli::PASS
    );
    assert_eq!(
        files.run("alone", &[], &TestEnv::new(|_| {})).status,
        cli::PASS
    );
    let after = |out: &str| {
        files
            .dir
            .join(out)
            .join("receipt.json")
            .to_str()
            .unwrap()
            .to_string()
    };
    let said = refused("after", &pressing(), &nothing, &["--after", &after("last")]);
    assert!(said.contains("the last part of its series"), "{said}");
    let said = refused(
        "after",
        &pressing(),
        &nothing,
        &["--after", &after("alone")],
    );
    assert!(said.contains("no part of a series"), "{said}");
    let no_receipt = files.dir.join("plan.toml");
    let options = ["--after", no_receipt.to_str().unwrap()];
    let said = refused("after", &pressing(), &nothing, &options);
    assert!(said.contains("plan.toml"), "{said}");
    let other = pressing().replace("timeout_ms = 500", "timeout_ms = 501");
    let said = refused("after", &other, &nothing, &["--after", &after("last")]);
    assert!(said.contains("runs of one run plan"), "{said}");
}
