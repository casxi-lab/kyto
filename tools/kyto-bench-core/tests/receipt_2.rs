//! Receipts of version 2 with every new key filled: a cold boot of the
//! synthetic module as a script of what happened, from which the receipt is
//! made and judged; each new rule of `docs/bench/formats.md` with a script
//! that breaks it; what reading refuses; and the public version.

use std::collections::BTreeMap;

use kyto_bench_core::board::{Board, Level};
use kyto_bench_core::capability;
use kyto_bench_core::digest::Sha256;
use kyto_bench_core::display::{Display, Watcher};
use kyto_bench_core::evidence;
use kyto_bench_core::instance::{Instance, InstanceValue, Quantity, Role};
use kyto_bench_core::names::{GenerationName, PayloadName};
use kyto_bench_core::observe::{Matcher, Observations};
use kyto_bench_core::plan::RunPlan;
use kyto_bench_core::progress;
use kyto_bench_core::public::{self, PublicReceipt, public_version};
use kyto_bench_core::receipt::{
    Base64, Bench, BoardText, Check, ColdBootRecord, Command, EndReason, EntryRecord, Event,
    EventKind, HardwareRevision, Inputs, InstanceRecord, KeyAction, Outcome, PayloadFile,
    PayloadRecord, Receipt, ReceiptError, RevisionKind, Serial, SignalSeen, Start, Taken, Text,
    Tool, UsbLoad, UsbState, Verdict,
};
use kyto_bench_core::records::{
    Capabilities, DeviceRecord, DeviceRole, Measurement, PictureRecord, Series, Statistics,
    samples_file,
};
use kyto_bench_core::rejudge::rejudge;

const BOARD: &str = include_str!("../../kyto-bench/tests/data/version-2/board.toml");
const INSTANCE: &str = include_str!("../../kyto-bench/tests/data/version-2/instance.toml");
const PLAN: &str = include_str!("../../kyto-bench/tests/data/version-2/run-plan.toml");

const MS: u64 = 1_000_000;

/// How much less than that of the bench the clock of the injector shows, in
/// milliseconds.
const INJECTOR_BEHIND: u64 = 1540;

/// The size of a frame, and the brightness of the background, of the field
/// before a key, of the field that the key shows, and of the picture that the
/// field is compared with.
const FRAME: (usize, usize) = (640, 480);
const GREY: u8 = 30;
const OLD: u8 = 60;
const NEW: u8 = 200;
const PICTURE: u8 = 203;

/// Something that happens in a cold boot.
#[derive(Clone, Debug)]
enum Act {
    Event(EventKind),
    /// A line of the console.
    Line(&'static str),
    /// A frame whose field has this brightness.
    Frame(u8),
    /// A frame that the capture device replaced before it was read.
    Missed,
}

/// What happens in a cold boot, each at a time in milliseconds.
type Script = Vec<(u64, Act)>;

/// The pixels of the field or of a picture of it, all of one brightness.
fn field(brightness: u8) -> Vec<u8> {
    vec![brightness; 3 * 400 * 48]
}

/// A frame with the cells of the plan's pattern in the region `code` and
/// `brightness` in the region `field`.
fn frame(brightness: u8) -> Vec<u8> {
    let mut bytes = vec![GREY; 3 * FRAME.0 * FRAME.1];
    let mut fill = |x: usize, y: usize, width: usize, height: usize, value: u8| {
        for row in y..y + height {
            let start = 3 * (row * FRAME.0 + x);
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

fn power(command: Command) -> Act {
    let relay = None;
    Act::Event(EventKind::Power { command, relay })
}

fn current(micro: i64) -> Act {
    let quantity = Quantity::SupplyCurrent;
    Act::Event(EventKind::Reading { quantity, micro })
}

fn signal(level: Level) -> Act {
    let signal = "usb_boot".into();
    Act::Event(EventKind::SetSignal { signal, level })
}

fn display(state: SignalSeen) -> Act {
    Act::Event(EventKind::DisplaySignal { state })
}

fn attach(injector_ns: u64) -> Act {
    Act::Event(EventKind::Attach {
        confirmed: true,
        starts: Some(1),
        injector_ns: Some(injector_ns),
    })
}

fn detach(starts: u64, injector_ns: u64) -> Act {
    Act::Event(EventKind::Detach {
        confirmed: true,
        starts: Some(starts),
        injector_ns: Some(injector_ns),
    })
}

/// The report of `step` that the board took at `taken` ms.
fn report(step: usize, action: KeyAction, key: Option<(u16, u16)>, taken: u64) -> Act {
    Act::Event(EventKind::Inject {
        step,
        action,
        page: key.map(|key| key.0),
        usage: key.map(|key| key.1),
        taken: Taken::Yes,
        taken_at_ns: Some(taken * MS),
        usb: Some(UsbState::Configured),
        injector_ns: Some((taken - INJECTOR_BEHIND) * MS),
    })
}

fn await_region(step: usize) -> Act {
    Act::Event(EventKind::AwaitRegion { step })
}

/// The cold boot of the plan that passes every rule.
fn passing() -> Script {
    let (one, menu) = (Some((0x07, 0x1E)), Some((0x0C, 0x223)));
    let send = EventKind::Send {
        step: 0,
        bytes_base64: Base64(b"?\r".to_vec()),
    };
    let request = EventKind::LogRequest {
        after_step: 7,
        bytes_base64: Base64(b"record\r".to_vec()),
    };
    let complete = EventKind::UsbLoad {
        result: UsbLoad::Complete,
    };
    let end = EventKind::End {
        reason: EndReason::EndCondition,
    };
    vec![
        (2300, signal(Level::Low)),
        (2310, Act::Event(EventKind::CaptureReady {})),
        (2310, display(SignalSeen::Lost)),
        (2320, Act::Event(EventKind::ConsoleReady {})),
        (2330, power(Command::On)),
        (2430, current(100_000)),
        (2530, current(100_000)),
        (2540, attach(1_000 * MS)),
        (2545, Act::Line("syn waits for usb")),
        (2550, Act::Event(complete)),
        (2560, signal(Level::High)),
        (2600, display(SignalSeen::Locked)),
        (2700, Act::Line("ready")),
        (2700, Act::Event(send)),
        (2710, Act::Line("STATS seq=1")),
        (2710, await_region(1)),
        (2717, Act::Frame(OLD)),
        (2734, Act::Frame(OLD)),
        (2740, report(2, KeyAction::Press, one, 2745)),
        (2745, await_region(3)),
        (2746, Act::Line("key seq=7")),
        (2751, Act::Frame(OLD)),
        (2768, Act::Frame(NEW)),
        (2768, report(4, KeyAction::Release, one, 2770)),
        (2771, report(5, KeyAction::Press, menu, 2773)),
        (2784, Act::Frame(NEW)),
        (3271, report(5, KeyAction::Release, menu, 3275)),
        (3275, await_region(6)),
        (3280, Act::Line("ready")),
        (3281, report(7, KeyAction::ReleaseAll, None, 3283)),
        (3284, Act::Event(request)),
        (3290, Act::Line("record begins")),
        (3300, Act::Line("record ends")),
        (3310, Act::Line("halted")),
        (3310, Act::Event(end)),
        (3311, detach(1, 1_771 * MS)),
        (3312, power(Command::Off)),
        (3412, current(0)),
        (3512, current(0)),
        (3513, Act::Event(EventKind::ConsoleClosed {})),
    ]
}

/// The plan of the set of documents with the digests of its pictures.
fn plan_text() -> String {
    let empty = Sha256::of(b"");
    let exact = Sha256::of(&field(NEW));
    let picture = Sha256::of(&field(PICTURE));
    let edits = [
        (
            format!("file = \"field-one.rgb\"\nsha256 = \"{empty}\""),
            format!("file = \"field-one.rgb\"\nsha256 = \"{picture}\""),
        ),
        (
            format!("method = \"exact\", sha256 = \"{empty}\""),
            format!("method = \"exact\", sha256 = \"{exact}\""),
        ),
    ];
    edits.iter().fold(PLAN.to_string(), |text, (from, to)| {
        assert_eq!(text.matches(&from[..]).count(), 1, "{from}");
        text.replacen(&from[..], to, 1)
    })
}

fn text(text: &str) -> Text {
    let sha256 = Sha256::of(text.as_bytes());
    let text = text.into();
    Text { sha256, text }
}

fn events(acts: &[(u64, Act)]) -> Vec<Event> {
    let events = acts.iter().filter_map(|(at, act)| match act {
        Act::Event(event) => Some(Event {
            at_ns: at * MS,
            received: 0,
            event: event.clone(),
        }),
        _ => None,
    });
    events.collect()
}

/// The measurement of item `item` over the time `from` to `to` in ms, with a
/// sample in each period of `period` ms.
fn measured(
    meter: &str,
    item: usize,
    (from, to): (Option<u64>, Option<u64>),
    period: u64,
    voltage: bool,
) -> Measurement {
    let samples = from.zip(to).map_or(0, |(from, to)| (to - from) / period);
    let given = Statistics {
        mean_micro: 100_000,
        min_micro: 99_000,
        max_micro: 101_000,
    };
    let some = samples > 0;
    Measurement {
        meter: meter.into(),
        from_ns: from.map(|from| from * MS),
        to_ns: from.and(to).map(|to| to * MS),
        samples,
        lost: 0,
        saturated: 0,
        failure: None,
        voltage: (some && voltage).then_some(given),
        current: some.then_some(given),
        energy_micro: (some && voltage).then_some(450_000),
        file: some.then(|| samples_file(0, 0, item)),
        file_sha256: some.then(|| Sha256::of(b"samples")),
    }
}

/// The receipt of a run whose one cold boot is `script`, judged.
fn receipt(script: &Script) -> Receipt {
    planned(script, &plan_text())
}

/// The same for the run plan `plan_text`.
fn planned(script: &Script, plan_text: &str) -> Receipt {
    configured(script, plan_text, INSTANCE)
}

/// The same on the bench of the instance configuration `instance_text`.
fn configured(script: &Script, plan_text: &str, instance_text: &str) -> Receipt {
    let board = Board::parse(BOARD).unwrap();
    let instance = Instance::parse(instance_text).unwrap();
    let plan = RunPlan::parse(plan_text).unwrap();
    let (entry, parameters) = (&plan.entries[0], instance.parameters());
    let capture = parameters.capture.as_ref().unwrap();
    let pictures = BTreeMap::from([("field-one".to_string(), field(PICTURE))]);

    let mut watcher = Watcher::new(entry, capture, &pictures);
    let (mut serial, mut index, mut sequence) = (Vec::new(), Vec::new(), 40);
    let mut recorded = Vec::new();
    for (at, act) in script {
        let at_ns = at * MS;
        match act {
            Act::Line(line) => {
                index.push([serial.len() as u64, at_ns]);
                serial.extend_from_slice(format!("{line}\r\n").as_bytes());
            }
            Act::Frame(brightness) => {
                sequence += 1;
                watcher.frame(sequence, at_ns, frame(*brightness));
            }
            Act::Missed => sequence += 1,
            Act::Event(event) => {
                match event {
                    EventKind::DisplaySignal {
                        state: SignalSeen::Lost,
                    } => watcher.signal_lost(),
                    EventKind::Inject {
                        step,
                        action: KeyAction::Press,
                        ..
                    } => watcher.key_sent(*step, at_ns),
                    EventKind::AwaitRegion { step } => watcher.start(*step, at_ns),
                    _ => {}
                }
                recorded.push(Event {
                    at_ns,
                    received: serial.len() as u64,
                    event: event.clone(),
                });
            }
        }
    }
    let display = watcher.finish(&plan.pictures, parameters, &recorded);
    let time = |is: fn(&Act) -> bool| {
        let at = script.iter().find(|(_, act)| is(act));
        at.map(|(at, _)| *at)
    };
    let on = |act: &Act| {
        let on = Command::On;
        matches!(act, Act::Event(EventKind::Power { command, .. }) if *command == on)
    };
    let end = |act: &Act| matches!(act, Act::Event(EventKind::End { .. }));
    let ready = |act: &Act| matches!(act, Act::Line("ready"));
    let halted = |act: &Act| matches!(act, Act::Line("halted"));
    let cold_boot = ColdBootRecord {
        index: 0,
        boot_method: "usb".into(),
        events: recorded,
        serial: Serial {
            length: serial.len() as u64,
            bytes_base64: Base64(serial),
            index,
        },
        display: Some(display),
        measurements: vec![
            measured("running", 0, (time(on), time(end)), 100, true),
            measured("core", 1, (time(ready), time(halted)), 1000, false),
        ],
        observations: Observations {
            system_logs: Some(Vec::new()),
            ..Observations::default()
        },
        checks: Vec::new(),
        verdict: Verdict::Pass,
    };
    let (tool, empty) = (
        Tool {
            commit: Some("0123456789abcdef0123456789abcdef01234567".into()),
            clean: Some(true),
        },
        Some(Sha256::of(b"")),
    );
    let generation = GenerationName::new(1).unwrap();
    let switch = EventKind::Switch { generation };
    let raw = Receipt {
        format: kyto_bench_core::receipt::FORMAT.into(),
        format_version: 2,
        nonce: "f0e1d2c3b4a5968778695a4b3c2d1e0f".into(),
        evidence: evidence::eligibility(&tool, true),
        tool,
        bench: Bench {
            hardware_revision: HardwareRevision {
                kind: RevisionKind::DevicesSha256,
                value: instance.hardware_revision().clone(),
            },
            simulated: true,
            capabilities: Capabilities {
                version: capability::VERSION,
                names: capability::of_bench(&board, &instance),
            },
            inventory_sha256: instance.devices().inventory_sha256.clone(),
            devices: DeviceRecord::list(instance.devices(), |key| instance.bound_by(key)),
        },
        series: Some(Series {
            id: "endurance".into(),
            index: 1,
            count: Some(3),
            previous_sha256: Some(Sha256::of(b"the receipt before")),
            unrecorded: 1,
        }),
        inputs: Inputs {
            run_plan: text(plan_text),
            board_description: BoardText {
                id: board.id.clone(),
                sha256: Sha256::of(BOARD.as_bytes()),
                text: BOARD.into(),
            },
            instance: InstanceRecord {
                format_version: 2,
                sha256: Sha256::of(instance_text.as_bytes()),
                parameters: parameters.clone(),
            },
            pictures: vec![PictureRecord::new(&plan.pictures[0], field(PICTURE))],
        },
        reference: None,
        refusal: None,
        start: Start {
            events: events(&[
                (0, detach(1, 5)),
                (1, power(Command::Off)),
                (101, current(0)),
                (201, current(0)),
            ]),
        },
        entries: vec![EntryRecord {
            index: 0,
            name: "keys".into(),
            reference: None,
            payload: PayloadRecord {
                pin: None,
                generation: Some(generation),
                files: vec![PayloadFile {
                    name: PayloadName::parse("board-b.dtb").unwrap(),
                    bytes: Some(0),
                    source_sha256: empty.clone(),
                    staged_sha256: empty.clone(),
                    served_sha256: empty,
                }],
            },
            events: events(&[(202, Act::Event(switch))]),
            checks: Vec::new(),
            cold_boots: vec![cold_boot],
            verdict: Verdict::Pass,
        }],
        verdict: Some(Verdict::Pass),
    };
    rejudge(&raw).unwrap()
}

/// The checks of the cold boot of `receipt` that did not pass.
fn failures(receipt: &Receipt) -> Vec<(String, String, Outcome)> {
    let checks = receipt.entries[0].cold_boots[0].checks.iter();
    let failed = checks.filter(|check| check.result != Outcome::Pass);
    let of = |check: &Check| (check.rule.clone(), check.subject.clone(), check.result);
    failed.map(of).collect()
}

/// The script with the act of the time `at` that `is` finds changed by
/// `edit`, or left out when it gives none.
#[track_caller]
fn edited(is: impl Fn(&Act) -> bool, edit: impl Fn(Act) -> Option<Act>) -> Script {
    let mut script = passing();
    let index = script.iter().position(|(_, act)| is(act));
    let index = index.expect("the script has such an act");
    let (at, act) = script.remove(index);
    if let Some(act) = edit(act) {
        script.insert(index, (at, act));
    }
    script
}

/// Asserts that `script` breaks `rule` on `subject` with `outcome`.
#[track_caller]
fn breaks(script: &Script, rule: &str, subject: &str, outcome: Outcome) {
    let receipt = receipt(script);
    let found = failures(&receipt);
    let expected = (rule.to_string(), subject.to_string(), outcome);
    assert!(found.contains(&expected), "{expected:?} is in {found:?}");
    let verdict = match found.iter().any(|(.., result)| *result == Outcome::Fault) {
        true => Verdict::BenchFault,
        false => Verdict::Fail,
    };
    assert_eq!(receipt.verdict, Some(verdict));
    let read = Receipt::parse(receipt.render().as_bytes()).unwrap();
    assert_eq!(rejudge(&read).as_ref(), Ok(&receipt));
}

/// What does not pass once `receipt`, which was changed after it was judged,
/// is read and judged again.
#[track_caller]
fn failures_again(receipt: &Receipt) -> Vec<(String, String, Outcome)> {
    let read = Receipt::parse(receipt.render().as_bytes()).unwrap();
    failures(&rejudge(&read).unwrap())
}

fn is(kind: fn(&EventKind) -> bool) -> impl Fn(&Act) -> bool {
    move |act| matches!(act, Act::Event(event) if kind(event))
}

/// Whether an event is the first report of `step`.
fn of_step(step: usize) -> impl Fn(&Act) -> bool {
    move |act| matches!(act, Act::Event(EventKind::Inject { step: own, .. }) if *own == step)
}

#[test]
fn a_receipt_with_every_new_key_is_read_and_judged_again() {
    let receipt = receipt(&passing());
    assert_eq!(failures(&receipt), []);
    assert_eq!(receipt.verdict, Some(Verdict::Pass));
    let text = receipt.render();
    let read = Receipt::parse(text.as_bytes()).unwrap();
    assert_eq!(read, receipt);
    assert_eq!(rejudge(&read), Ok(read));

    let cold_boot = &receipt.entries[0].cold_boots[0];
    let rules = |checks: &[Check]| -> Vec<String> {
        let of = |check: &Check| format!("{} {}", check.rule, check.subject);
        checks.iter().map(of).collect()
    };
    let expected = [
        "console.not_ready console",
        "capture.not_ready capture",
        "power.on_unconfirmed on",
        "power.off_interval on",
        "signal.not_set usb_boot",
        "power.off_unconfirmed off",
        "power.order events",
        "console.before_power_on console",
        "input.link attach",
        "input.link detach",
        "display.no_signal capture",
        "boot.usb_load usb_loader",
        "boot.network board.usb",
        "boot.fallback board.usb",
        "boot.end halted",
        "console.byte_limit console",
        "display.look_limit capture",
        "step.response 0",
        "step.region 1",
        "step.taken 2",
        "step.region 3",
        "step.latency 3",
        "step.taken 4",
        "step.taken 5",
        "step.region 6",
        "step.taken 7",
        "system_log.incomplete system_log",
        "tftp.server servers",
        "tftp.prefix reads",
        "tftp.unplanned_file reads",
        "identity.disagree identity",
    ];
    assert_eq!(rules(&cold_boot.checks), expected);
    let first = ["power.off_unconfirmed start", "input.link detach"];
    assert_eq!(rules(&receipt.entries[0].checks)[..2], first);

    let steps = &cold_boot.observations.steps;
    assert_eq!(steps.len(), 8);
    assert_eq!(steps[2].trace.as_ref().unwrap().value, "7");
    // The last step waits for the line of its marker after the step before it.
    let markers = cold_boot.observations.markers.iter();
    let ready = markers.filter(|marker| marker.name == "ready");
    let ready: Vec<_> = ready.map(|marker| Some(marker.line)).collect();
    assert_eq!([steps[0].trigger_line, steps[7].trigger_line], ready[..]);
    assert_eq!(
        (steps[4].inject_events.len(), steps[5].inject_events.len()),
        (1, 2)
    );
    let region = steps[3].region.as_ref().unwrap();
    assert_eq!(region.key_step, Some(2));
    assert_eq!(region.found.as_ref(), Some(&region.expected));
    let (before, matched) = (region.before.unwrap(), region.matched.unwrap());
    assert_eq!((before.sequence, before.at_ns), (43, 2751 * MS));
    assert_eq!((matched.sequence, matched.at_ns), (44, 2768 * MS));
    // 2751 - 38 - 2745 ms, and 2768 - 20 - (2745 - 2) ms.
    let latency = region.latency.unwrap();
    assert_eq!((latency.min_ns, latency.max_ns), (-32_000_000, 5_000_000));
    let pattern = steps[1].region.as_ref().unwrap();
    assert_eq!(
        (pattern.key_step, pattern.found.as_deref()),
        (None, Some("01011010"))
    );
    let tolerance = steps[6].region.as_ref().unwrap();
    assert_eq!((tolerance.key_step, tolerance.outliers), (Some(2), Some(0)));

    // The baseline of each step with a key, and what it looked at after it;
    // only the look that matched with a tolerance holds its pixels.
    let display = cold_boot.display.as_ref().unwrap();
    assert_eq!((display.frames, display.lost), (5, 0));
    let looks: Vec<_> = display
        .looks
        .iter()
        .map(|look| {
            (
                look.step,
                look.baseline,
                look.frames,
                look.pixels_base64.is_some(),
            )
        })
        .collect();
    let expected = [
        (1, false, 1, false),
        (3, true, 1, false),
        (3, false, 1, false),
        (3, false, 1, false),
        (6, true, 1, false),
        (6, false, 1, false),
        (6, false, 1, true),
    ];
    assert_eq!(looks, expected);
    let logs = cold_boot.observations.system_logs.as_ref().unwrap();
    assert_eq!(logs.len(), 1);
    assert!(logs[0].from_line < logs[0].to_line && logs[0].from_line.is_some());
}

#[test]
fn the_bench_must_be_ready_and_stay_connected() {
    let fault = Outcome::Fault;
    let gone = |kind| edited(is(kind), |_| None);
    let script = gone(|event| matches!(event, EventKind::CaptureReady {}));
    breaks(&script, "capture.not_ready", "capture", fault);

    // The signal is set before the power on, to the level of the boot
    // method, and released after the payload was handed over.
    let set = |event: &EventKind| matches!(event, EventKind::SetSignal { .. });
    let rule = ("signal.not_set", "usb_boot");
    breaks(&gone(set), rule.0, rule.1, fault);
    let script = edited(is(set), |_| Some(signal(Level::High)));
    breaks(&script, rule.0, rule.1, fault);
    let released = |event: &EventKind| {
        matches!(
            event,
            EventKind::SetSignal {
                level: Level::High,
                ..
            }
        )
    };
    breaks(&gone(released), rule.0, rule.1, fault);
    // After the power on it is set for its release alone, once the payload was
    // handed over.
    let mut again = passing();
    let at = again.iter().position(|(_, act)| is(released)(act)).unwrap();
    again.insert(at + 1, (2565, signal(Level::Low)));
    breaks(&again, "power.order", "events", fault);
    let mut before = passing();
    before.swap(at - 1, at);
    (before[at - 1].0, before[at].0) = (2550, 2560);
    breaks(&before, "power.order", "events", fault);
    breaks(&before, rule.0, rule.1, fault);
    // One that is set less than the off interval after the off.
    let mut early = passing();
    early[0].0 = 2200;
    breaks(&early, "power.off_interval", "on", fault);

    // The injector confirms both, and did not start again in between.
    let attached = |event: &EventKind| matches!(event, EventKind::Attach { .. });
    let detached = |event: &EventKind| matches!(event, EventKind::Detach { .. });
    breaks(&gone(attached), "input.link", "attach", fault);
    breaks(&gone(detached), "input.link", "detach", fault);
    let silent = Act::Event(EventKind::Detach {
        confirmed: false,
        starts: None,
        injector_ns: None,
    });
    for act in [silent, detach(2, 1_771 * MS), detach(1, 10 * MS)] {
        let script = edited(is(detached), |_| Some(act.clone()));
        breaks(&script, "input.link", "detach", fault);
    }
    // Its clock may go on up to a second less than that of the bench, here in
    // 1771 ms, and never goes back, here in 771 ms.
    for (late, lag, restarted) in [
        (1000, 1000, false),
        (1000, 1001, true),
        (0, 771, false),
        (0, 772, true),
    ] {
        let script = edited(is(detached), |_| Some(detach(1, (1_771 - lag) * MS)));
        let found = failures(&receipt(&delayed(script, 3311, late)));
        let link = ("input.link".to_string(), "detach".to_string(), fault);
        let expected: Vec<_> = restarted.then_some(link).into_iter().collect();
        assert_eq!(found, expected, "{late} {lag}");
    }
    // A keyboard that connects only after a key was sent is out of order.
    let mut late = passing();
    let at = late.iter().position(|(_, act)| is(attached)(act)).unwrap();
    let (_, act) = late.remove(at);
    let press = late.iter().position(|(_, act)| of_step(2)(act)).unwrap();
    late.insert(press + 1, (2740, act));
    breaks(&late, "power.order", "events", fault);
    // So is one that is disconnected only after the power off.
    let mut late = passing();
    let at = late.iter().position(|(_, act)| is(detached)(act)).unwrap();
    late.swap(at, at + 1);
    (late[at].0, late[at + 1].0) = (3311, 3312);
    breaks(&late, "power.order", "events", fault);

    // The first power off comes after a disconnection too, not before one.
    let edits: [fn(&mut Vec<Event>); 2] = [|e| drop(e.remove(0)), |e| e.swap(0, 1)];
    for edit in edits {
        let mut start = receipt(&passing());
        edit(&mut start.start.events);
        let again = rejudge(&start).unwrap();
        let check = &again.entries[0].checks[1];
        assert_eq!((&check.rule[..], check.result), ("input.link", fault));
        assert_eq!(again.verdict, Some(Verdict::BenchFault));
    }
}

#[test]
fn a_payload_handed_over_usb_shows_in_its_events_and_its_marker() {
    let loaded = |event: &EventKind| matches!(event, EventKind::UsbLoad { .. });
    let rule = ("boot.usb_load", "usb_loader");
    breaks(&edited(is(loaded), |_| None), rule.0, rule.1, Outcome::Fail);
    let nobody = EventKind::UsbLoad {
        result: UsbLoad::NoBoard,
    };
    let script = edited(is(loaded), |_| Some(Act::Event(nobody.clone())));
    breaks(&script, rule.0, rule.1, Outcome::Fault);
    // Then the run sets no signal back.
    breaks(&script, "power.order", "events", Outcome::Fault);
    let waits = |act: &Act| matches!(act, Act::Line("syn waits for usb"));
    breaks(
        &edited(waits, |_| None),
        "boot.network",
        "board.usb",
        Outcome::Fail,
    );
    // A boot mode line after that marker is a fallback, one before it is not.
    for (at, fails) in [(2546, true), (2541, false)] {
        let mut script = passing();
        let line = (at, Act::Line("syn boot via disk code=1"));
        let index = script.iter().position(|(time, _)| *time > at).unwrap();
        script.insert(index, line);
        if fails {
            breaks(&script, "boot.fallback", "board.usb", Outcome::Fail);
        } else {
            assert_eq!(failures(&receipt(&script)), []);
        }
    }
}

#[test]
fn a_report_that_was_not_taken_is_told_from_an_injector_that_failed() {
    let with = |taken, usb| {
        edited(of_step(4), |act| match act {
            Act::Event(EventKind::Inject {
                step,
                action,
                page,
                usage,
                ..
            }) => Some(Act::Event(EventKind::Inject {
                step,
                action,
                page,
                usage,
                taken,
                taken_at_ns: None,
                usb,
                injector_ns: None,
            })),
            act => Some(act),
        })
    };
    let configured = Some(UsbState::Configured);
    let detached = Some(UsbState::Detached);
    let rule = ("step.taken", "4");
    breaks(&with(Taken::No, configured), rule.0, rule.1, Outcome::Fail);
    breaks(&with(Taken::No, None), rule.0, rule.1, Outcome::Fail);
    breaks(&with(Taken::No, detached), rule.0, rule.1, Outcome::Fault);
    let mut both = passing();
    let sent = both.iter_mut().find(|(_, act)| of_step(4)(act)).unwrap();
    if let Act::Event(EventKind::Inject { usb, .. }) = &mut sent.1 {
        *usb = detached;
    }
    breaks(&both, rule.0, rule.1, Outcome::Fault);
    // The injector failed before it said whether the board took it.
    let mut unknown = with(Taken::Unknown, configured);
    let at = unknown.iter().position(|(_, act)| of_step(4)(act)).unwrap();
    let (role, detail) = (Role::Input, "it does not answer".into());
    let error = Act::Event(EventKind::DeviceError { role, detail });
    unknown.insert(at + 1, (2770, error));
    breaks(&unknown, rule.0, rule.1, Outcome::Fault);
    // The word that the board took it counts for 100 ms from its sending on.
    for (taken, fails) in [(2767, true), (2768, false), (2868, false), (2869, true)] {
        let one = Some((0x07, 0x1E));
        let act = report(4, KeyAction::Release, one, taken);
        let found = failures(&receipt(&edited(of_step(4), |_| Some(act.clone()))));
        let expected = (rule.0.into(), rule.1.into(), Outcome::Fail);
        assert_eq!(found.contains(&expected), fails, "{taken}: {found:?}");
    }
    breaks(&edited(of_step(4), |_| None), rule.0, rule.1, Outcome::Fail);
    // A hold has two reports, 500 ms apart or more.
    let names = |receipt: &Receipt| {
        let found = failures(receipt).into_iter();
        let found = found.map(|(rule, step, _)| format!("{rule} {step}"));
        found.collect::<Vec<_>>()
    };
    // Without one it is not done, so the step after it started too early.
    let one = edited(of_step(5), |_| None);
    breaks(&one, "step.taken", "5", Outcome::Fail);
    let both = ["step.taken 5", "step.region 6"];
    assert_eq!(names(&receipt(&one)), both);
    let mut short = passing();
    let release = short.iter_mut().rfind(|(_, act)| of_step(5)(act)).unwrap();
    assert_eq!(release.0, 2771 + 500);
    release.0 -= 1;
    breaks(&short, "step.taken", "5", Outcome::Fail);
    // It failed, so in an entry that ends there no step comes after it.
    let ends = plan_text().replace(
        "after_failed_step = \"continue\"",
        "after_failed_step = \"end\"",
    );
    assert_eq!(failures(&planned(&passing(), &ends)), []);
    assert_eq!(names(&planned(&short, &ends)), both);
    // So has one of whose two reports the board took only the release.
    let mut half = passing();
    let press = half.iter_mut().find(|(_, act)| of_step(5)(act)).unwrap();
    if let Act::Event(EventKind::Inject {
        taken,
        taken_at_ns,
        injector_ns,
        ..
    }) = &mut press.1
    {
        (*taken, *taken_at_ns, *injector_ns) = (Taken::No, None, None);
    }
    assert_eq!(names(&planned(&half, &ends)), both);
}

/// The line that says under which number the system under test traced a key
/// is that of the last such key sent before it.
#[test]
fn a_trace_is_that_of_the_last_key_before_it() {
    let trace = ", trace = '^key seq=(?P<value>[0-9]+)$'";
    let hold = "hold_ms = 500, taken_within_ms = 100";
    let plan = plan_text();
    assert_eq!(
        (plan.matches(trace).count(), plan.matches(hold).count()),
        (1, 1)
    );
    let plan = plan.replace(hold, &format!("{hold}{trace}"));
    let traces = |script: &Script| {
        let receipt = planned(script, &plan);
        let steps = receipt.entries[0].cold_boots[0].observations.steps.clone();
        [2, 5].map(|step| steps[step].trace.as_ref().map(|trace| trace.value.clone()))
    };
    let seven = Some("7".to_string());
    assert_eq!(traces(&passing()), [seven.clone(), None]);
    let mut late = passing();
    let is_trace = |act: &Act| matches!(act, Act::Line("key seq=7"));
    late.retain(|(_, act)| !is_trace(act));
    let hold = late.iter().position(|(_, act)| of_step(5)(act)).unwrap();
    late.insert(hold + 1, (2772, Act::Line("key seq=7")));
    assert_eq!(traces(&late), [None, seven]);
}

/// The display goes by the same word as `step.taken`: a key that the board
/// took too late is one that it did not take.
#[test]
fn a_key_that_was_taken_too_late_gives_no_latency() {
    let old = [(2870, Act::Frame(OLD)), (2904, Act::Frame(NEW))];
    let mut missing = old.to_vec();
    missing.insert(1, (2887, Act::Missed));
    for frames in [&old[..], &missing[..]] {
        let mut script = shown(frames);
        for (at, act) in &mut script {
            if of_step(2)(act) {
                *act = report(2, KeyAction::Press, Some((0x07, 0x1E)), 2845);
            } else if matches!(act, Act::Event(EventKind::AwaitRegion { step: 3 })) {
                *at = 2845;
            }
        }
        script.sort_by_key(|(at, _)| *at);
        let receipt = receipt(&script);
        let found = failures(&receipt).into_iter();
        let found: Vec<_> = found.map(|(rule, subject, _)| (rule, subject)).collect();
        let expected = [("step.taken", "2"), ("step.latency", "3")];
        assert_eq!(
            found,
            expected.map(|(rule, step)| (rule.to_string(), step.to_string()))
        );
        assert_eq!(receipt.verdict, Some(Verdict::Fail));
        let steps = &receipt.entries[0].cold_boots[0].observations.steps;
        assert_eq!(steps[3].region.as_ref().unwrap().latency, None);
    }
    // So is one that the board cannot have taken: the step is over 100 ms after
    // the key was sent, and the next one started before that.
    let mut script = passing();
    let press = script.iter_mut().find(|(_, act)| of_step(2)(act)).unwrap();
    if let Act::Event(EventKind::Inject { usb, .. }) = &mut press.1 {
        *usb = Some(UsbState::Detached);
    }
    let of = |rule: &str, step: &str, result| (rule.to_string(), step.to_string(), result);
    let expected = [
        of("step.taken", "2", Outcome::Fault),
        of("step.region", "3", Outcome::Fail),
        of("step.latency", "3", Outcome::Fail),
    ];
    assert_eq!(failures(&receipt(&script)), expected);
}

/// The capture device can give a frame only after a key was sent or a step
/// started though it arrived before: the receipt is the same as when it is
/// given at once.
#[test]
fn a_frame_that_is_read_late_counts_by_when_it_arrived() {
    let awaits = |act: &Act| matches!(act, Act::Event(EventKind::AwaitRegion { step: 1 }));
    let place = |script: &Script, is: &dyn Fn(&Act) -> bool| {
        let at = script.iter().position(|(_, act)| is(act));
        at.unwrap()
    };
    // The last frame before the key, after one that showed the old picture, one
    // that showed the new one already, and none.
    for (first, last) in [
        (Some(OLD), OLD),
        (Some(OLD), NEW),
        (Some(NEW), OLD),
        (None, OLD),
    ] {
        let mut script = passing();
        script.retain(|(at, act)| !matches!(act, Act::Frame(_)) || *at > 2740);
        let key = place(&script, &of_step(2));
        script.insert(key, (2734, Act::Frame(last)));
        script.splice(key..key, first.map(|first| (2717, Act::Frame(first))));
        let mut late = script.clone();
        let key = place(&late, &of_step(2));
        late.swap(key - 1, key);
        assert_eq!(late[key].0, 2734);
        assert_eq!(receipt(&late), receipt(&script), "{first:?} {last}");
    }
    // One that arrived before step 1 started, which has no key.
    let mut script = passing();
    let start = place(&script, &awaits);
    script.insert(start, (2709, Act::Frame(OLD)));
    let mut late = script.clone();
    late.swap(start, start + 1);
    assert_eq!(receipt(&late), receipt(&script));
    // One that arrived just when it started counts.
    let looks = |script: &Script| {
        let display = receipt(script).entries[0].cold_boots[0].display.clone();
        display.unwrap().looks
    };
    script[start].0 = 2710;
    script.swap(start, start + 1);
    let look = &looks(&script)[0];
    assert_eq!((look.step, look.first.at_ns), (1, 2710 * MS));
    // A step whose key was never sent has no baseline, whenever a frame is read.
    let mut unsent = edited(of_step(2), |_| None);
    let awaits = |act: &Act| matches!(act, Act::Event(EventKind::AwaitRegion { step: 3 }));
    let start = place(&unsent, &awaits);
    unsent.insert(start + 1, (2744, Act::Frame(OLD)));
    assert!(looks(&unsent).iter().all(|look| look.step == 1));
}

/// The script whose frames after the key are `frames`, each at its time, in
/// place of its own. The steps after the one that waits for the new picture
/// start once it came.
fn shown(frames: &[(u64, Act)]) -> Script {
    let mut script = passing();
    script.retain(|(at, act)| !matches!(act, Act::Frame(_)) || *at < 2740);
    let mut new = frames
        .iter()
        .filter(|(_, act)| matches!(act, Act::Frame(NEW)));
    let late = new.next().map_or(0, |(at, _)| at.saturating_sub(2768));
    let mut script = delayed(script, 2768, late);
    script.extend(frames.iter().cloned());
    script.sort_by_key(|(at, _)| *at);
    script
}

#[test]
fn a_region_shows_what_its_key_did_and_in_time() {
    let fail = Outcome::Fail;
    let (old, new) = (Act::Frame(OLD), Act::Frame(NEW));
    // The new picture never came, so there is no latency either.
    let never = shown(&[(2751, old.clone())]);
    breaks(&never, "step.region", "3", fail);
    breaks(&never, "step.latency", "3", fail);
    // The step did not start.
    let started = |act: &Act| matches!(act, Act::Event(EventKind::AwaitRegion { step: 3 }));
    let script = edited(started, |_| None);
    breaks(&script, "step.region", "3", fail);
    breaks(&script, "step.latency", "3", fail);
    // The signal was lost just before the frame that matched.
    let lost = [
        (2751, old.clone()),
        (2755, display(SignalSeen::Lost)),
        (2760, display(SignalSeen::Locked)),
        (2768, new.clone()),
    ];
    breaks(&shown(&lost), "step.region", "3", fail);
    // At the time of the frame before, the last state counts; a loss at the time
    // of the match came after it.
    let (gone, back) = (display(SignalSeen::Lost), display(SignalSeen::Locked));
    let after = [
        (2751, old.clone()),
        (2751, gone.clone()),
        (2752, back.clone()),
        (2768, new.clone()),
    ];
    breaks(&shown(&after), "step.region", "3", fail);
    let before = [
        (2751, gone.clone()),
        (2751, back.clone()),
        (2751, old.clone()),
        (2768, new.clone()),
        (2768, gone.clone()),
    ];
    assert_eq!(failures(&receipt(&shown(&before))), []);
    // So does one at the time of both.
    let at_once = [old.clone(), new.clone(), gone.clone()].map(|act| (2768, act));
    assert_eq!(failures(&receipt(&shown(&at_once))), []);
    // One before both frames is none between them, though the device said only
    // after the first of them, or never, that the signal was back.
    let mut sooner = vec![
        (2747, gone),
        (2751, old.clone()),
        (2752, back.clone()),
        (2768, new.clone()),
    ];
    assert_eq!(failures(&receipt(&shown(&sooner))), []);
    sooner.remove(2);
    assert_eq!(failures(&receipt(&shown(&sooner))), []);
    // A stretch of the old picture ends where the signal was lost.
    let looks = |script: &Script| {
        let display = receipt(script).entries[0].cold_boots[0].display.clone();
        let looks = display.unwrap().looks.into_iter();
        looks.filter(|look| look.step == 3).count()
    };
    let mut twice = lost.to_vec();
    twice.insert(3, (2764, old.clone()));
    assert_eq!(looks(&shown(&twice)), 4);
    twice.retain(|(_, act)| matches!(act, Act::Frame(_)));
    assert_eq!(looks(&shown(&twice)), 3);
    // It was there before the key was sent.
    let mut early = passing();
    for (at, act) in &mut early {
        if *at == 2734 {
            *act = new.clone();
        }
    }
    breaks(&early, "step.region", "3", fail);
    let display = receipt(&early).entries[0].cold_boots[0]
        .display
        .clone()
        .unwrap();
    let looks = display.looks.iter().filter(|look| look.step == 3);
    assert!(
        looks.map(|look| look.baseline).eq([true]),
        "nothing after the baseline"
    );
    // No frame came before the key.
    let mut blind = passing();
    blind.retain(|(at, act)| !matches!(act, Act::Frame(_)) || *at > 2740);
    breaks(&blind, "step.region", "3", fail);
    // The signal was locked for 140 ms before the key, less than ten frame
    // periods. After more than that, the device stalled.
    let stalled = |script: &Script| {
        let found = failures(&receipt(script));
        found.iter().any(|(rule, ..)| rule == "display.no_signal")
    };
    assert!(!stalled(&blind));
    for (at, act) in &mut blind {
        if matches!(act, Act::Event(EventKind::DisplaySignal { .. })) && *at == 2600 {
            *at = 2565;
        }
    }
    breaks(&blind, "display.no_signal", "capture", Outcome::Fault);
    // So it did when its last frame, ten periods before the key or earlier,
    // showed the picture that the step expects already.
    let at = blind.iter().position(|(at, _)| *at > 2573).unwrap();
    for (last, late) in [(2573, false), (2574, true)] {
        let mut old = blind.clone();
        old.insert(at, (last, new.clone()));
        breaks(&old, "step.region", "3", fail);
        assert_eq!(stalled(&old), !late, "{last}");
    }
    // The picture left the board before the key was taken: 2752 - 20 is
    // less than 2745 - 2.
    let before = [(2751, old.clone()), (2752, new.clone())];
    breaks(&shown(&before), "step.region", "3", fail);
    // Slower than the limit of 100 ms: 2864 - 20 - 2743 ms.
    let slow = [(2751, old.clone()), (2864, new.clone())];
    breaks(&shown(&slow), "step.latency", "3", fail);
    let within = [(2751, old.clone()), (2863, new.clone())];
    assert_eq!(failures(&receipt(&shown(&within))), []);
    // The last look of a step without a match has what its last frame read.
    let changed = [(2751, old.clone()), (2768, Act::Frame(OLD + 1))];
    let changed = receipt(&shown(&changed));
    let display = changed.entries[0].cold_boots[0].display.as_ref().unwrap();
    let look = display.looks.last().unwrap();
    let pixels = field(OLD + 1);
    assert_eq!((look.step, look.frames), (6, 2));
    assert_eq!(look.sha256, Sha256::of(&pixels));
    assert_eq!(look.pixels_base64, Some(Base64(pixels)));
    // The look that matched with a tolerance holds no pixels when they are
    // those of the picture of the plan.
    let same = [(2751, old), (2764, Act::Frame(PICTURE)), (2768, new)];
    let same = receipt(&shown(&same));
    assert_eq!(failures(&same), []);
    let display = same.entries[0].cold_boots[0].display.as_ref().unwrap();
    let look = display.looks.last().unwrap();
    assert_eq!((look.step, &look.pixels_base64), (6, &None));
}

/// Without the four latency keys, the time of the match is all that tells
/// whether its picture can be that of the key.
#[test]
fn a_bench_that_does_not_know_its_latency_judges_the_time_of_the_match() {
    let lines = INSTANCE.lines().filter(|line| !line.starts_with("latency"));
    let instance: String = lines.map(|line| format!("{line}\n")).collect();
    let limit = ", max_latency_ns = 100000000";
    let plan = plan_text();
    assert_eq!(plan.matches(limit).count(), 1);
    let plan = plan.replace(limit, "");
    let region = |frames: &[(u64, Act)]| {
        let receipt = configured(&shown(frames), &plan, &instance);
        let read = Receipt::parse(receipt.render().as_bytes()).unwrap();
        assert_eq!(rejudge(&read).as_ref(), Ok(&receipt));
        let steps = &receipt.entries[0].cold_boots[0].observations.steps;
        assert_eq!(steps[3].region.as_ref().unwrap().latency, None);
        let checks = failures(&receipt).into_iter();
        let mut checks =
            checks.filter(|(rule, subject, _)| (&rule[..], &subject[..]) == ("step.region", "3"));
        checks.next().map(|(.., result)| result)
    };
    // The key was taken at 2745, give or take two milliseconds.
    let (old, new) = (Act::Frame(OLD), Act::Frame(NEW));
    assert_eq!(region(&[(2743, new.clone())]), None);
    assert_eq!(region(&[(2742, new.clone())]), Some(Outcome::Fail));
    // A frame is missing before the match, or before the one before it.
    let missing = [
        (2751, old.clone()),
        (2752, Act::Missed),
        (2768, new.clone()),
    ];
    assert_eq!(region(&missing), Some(Outcome::Fault));
    let before = [(2750, Act::Missed), (2751, old), (2768, new)];
    assert_eq!(region(&before), None);
}

/// A step that did something before the step before it was done, before its
/// `wait_ms` had passed or before the line that it waits for does not pass.
#[test]
fn a_step_that_started_before_it_could_does_not_pass() {
    // The script with the act that `is` finds at the time `at`.
    let moved = |is: &dyn Fn(&Act) -> bool, at: u64| {
        let mut script = passing();
        let index = script.iter().position(|(_, act)| is(act)).unwrap();
        script[index].0 = at;
        script.sort_by_key(|(at, _)| *at);
        let found = failures(&receipt(&script)).into_iter();
        let found = found.map(|(rule, subject, result)| (format!("{rule} {subject}"), result));
        found.collect::<Vec<_>>()
    };
    let early = |rule: &str| vec![(rule.to_string(), Outcome::Fail)];
    let awaits = |step: usize| move |act: &Act| matches!(act, Act::Event(EventKind::AwaitRegion { step: own }) if *own == step);
    // The response came at 2710, and the match of step 1 at 2717, after which
    // the key waits for 17 ms.
    assert_eq!(moved(&awaits(1), 2705), early("step.region 1"));
    assert_eq!(moved(&of_step(2), 2733), early("step.taken 2"));
    assert_eq!(moved(&of_step(2), 2734), []);
    // The key is released while the picture that it gave had not come.
    assert_eq!(moved(&of_step(4), 2767), early("step.taken 4"));
    // The release of the hold was taken at 3275, and the line came at 3280.
    assert_eq!(moved(&awaits(6), 3274), early("step.region 6"));
    assert_eq!(moved(&of_step(7), 3279), early("step.taken 7"));

    // The board does not take the key: that is known 100 ms after it was
    // sent, and the next step starts then.
    let untaken = |by: u64| {
        let mut script = delayed(passing(), 2745, by);
        let press = script.iter_mut().find(|(_, act)| of_step(2)(act)).unwrap();
        if let Act::Event(EventKind::Inject {
            taken,
            taken_at_ns,
            injector_ns,
            ..
        }) = &mut press.1
        {
            (*taken, *taken_at_ns, *injector_ns) = (Taken::No, None, None);
        }
        let found = failures(&receipt(&script)).into_iter();
        found
            .map(|(rule, subject, _)| format!("{rule} {subject}"))
            .collect::<Vec<_>>()
    };
    assert_eq!(untaken(95), ["step.taken 2", "step.latency 3"]);
    let expected = ["step.taken 2", "step.region 3", "step.latency 3"];
    assert_eq!(untaken(94), expected);

    // Too early is a failure of the step, also where frames are missing.
    let frames = [
        (2751, Act::Frame(OLD)),
        (2752, Act::Missed),
        (2768, Act::Frame(NEW)),
    ];
    let region = |at: u64| {
        let mut script = shown(&frames);
        let step = script.iter_mut().find(|(_, act)| awaits(3)(act)).unwrap();
        step.0 = at;
        script.sort_by_key(|(at, _)| *at);
        let mut found = failures(&receipt(&script)).into_iter();
        let found = found.find(|(rule, subject, _)| rule == "step.region" && subject == "3");
        found.unwrap().2
    };
    assert_eq!(
        (region(2744), region(2745)),
        (Outcome::Fail, Outcome::Fault)
    );

    // A line was read once its end was: step 7 waits for the second `ready`,
    // which came in two chunks, and step 1 for the response of step 0.
    let mut split = receipt(&passing());
    let record = boot(&mut split);
    let chunks = &mut record.serial.index;
    let ready = chunks.iter().position(|[_, at]| *at == 3280 * MS).unwrap();
    let [start, at] = chunks[ready];
    chunks.insert(ready + 1, [start + 3, at]);
    assert_eq!(failures_again(&split), []);
    let fails = |rule: &str, step: &str| [(rule.to_string(), step.to_string(), Outcome::Fail)];
    let edit = |receipt: &Receipt, position: usize, received: u64| {
        let mut receipt = receipt.clone();
        boot(&mut receipt).events[position].received = received;
        failures_again(&receipt)
    };
    assert_eq!(edit(&split, RELEASE, start + 3), fails("step.taken", "7"));
    let sent = split.entries[0].cold_boots[0].events[SEND].received;
    assert_eq!(edit(&split, SEND + 1, sent), fails("step.region", "1"));
}

/// What the steps look at has its limit: 16 MiB of pixels, for which each
/// step that looks counts the whole of its region.
#[test]
fn a_look_that_may_not_fit_ends_the_cold_boot() {
    let region = "{ name = \"field\", x = 40, y = 400, width = 400, height = 48 }";
    let whole = "{ name = \"field\", x = 0, y = 0, width = 512, height = 480 }";
    let (start, end) = (
        PLAN.find("steps = [").unwrap(),
        PLAN.find("system_log").unwrap(),
    );
    assert_eq!(PLAN.matches(region).count(), 1);
    let instance = Instance::parse(INSTANCE).unwrap();
    let capture = instance.parameters().capture.as_ref().unwrap();
    let digest = Sha256::of(b"");
    // 512 by 480 pixels of three bytes fit 22 times.
    for (count, full) in [(22, false), (23, true)] {
        let step = format!(
            "  {{ expect_region = \"field\", method = \"exact\", sha256 = \"{digest}\", timeout_ms = 1000 }},\n"
        );
        let press =
            "  { after = \"ready\", inject = \"press\", usage = 0x1E, taken_within_ms = 100 },\n";
        let steps = format!("steps = [\n{press}{}]\n", step.repeat(count));
        let plan = [&PLAN[..start], &steps, &PLAN[end..]].concat();
        let plan = RunPlan::parse(&plan.replace(region, whole)).unwrap();
        let pictures = BTreeMap::new();
        let mut watcher = Watcher::new(&plan.entries[0], capture, &pictures);
        watcher.frame(1, 2734 * MS, frame(OLD));
        watcher.key_sent(0, 2740 * MS);
        assert_eq!(watcher.is_full(), full, "{count}");
    }
}

#[test]
fn frames_that_the_capture_device_lost_are_no_failure_of_the_board() {
    let missed = |before, matched| {
        let (old, new) = ((before, Act::Frame(OLD)), (matched, Act::Frame(NEW)));
        shown(&[old, (before + 1, Act::Missed), new])
    };
    // The old picture left the board at 2783 - 38 at the earliest, when the
    // board had taken the key at 2745; a millisecond sooner, it need not have.
    assert_eq!(failures(&receipt(&missed(2783, 2817))), []);
    breaks(&missed(2782, 2816), "step.region", "3", Outcome::Fault);
    let count = |script: &Script| {
        let display = receipt(script).entries[0].cold_boots[0].display.clone();
        display.map(|display| display.lost)
    };
    assert_eq!(count(&missed(2782, 2816)), Some(1));
    // What is known in spite of the gap is a failure all the same.
    breaks(&missed(2747, 2749), "step.region", "3", Outcome::Fail);
    // The missing frames alone can be why the picture may have come after
    // the limit of 100 ms, unless even the shortest time is above it.
    assert_eq!(failures(&receipt(&missed(2790, 2863))), []);
    breaks(&missed(2790, 2864), "step.latency", "3", Outcome::Fault);
    breaks(&missed(2883, 2900), "step.latency", "3", Outcome::Fault);
    breaks(&missed(2884, 2900), "step.latency", "3", Outcome::Fail);
    // They are the board's when it lost the signal there.
    let lost = [
        (2790, Act::Frame(OLD)),
        (2800, display(SignalSeen::Lost)),
        (2801, Act::Missed),
        (2850, display(SignalSeen::Locked)),
        (2864, Act::Frame(NEW)),
    ];
    breaks(&shown(&lost), "step.latency", "3", Outcome::Fail);
    assert_eq!(count(&shown(&lost)), Some(0));
    // They are not when it lost the signal before both frames.
    let sooner = [
        (2789, display(SignalSeen::Lost)),
        (2790, Act::Frame(OLD)),
        (2801, Act::Missed),
        (2864, Act::Frame(NEW)),
    ];
    breaks(&shown(&sooner), "step.latency", "3", Outcome::Fault);
    // A key that the board did not take is no fault of the bench.
    let mut untaken = missed(2782, 2816);
    for (_, act) in &mut untaken {
        if let Act::Event(EventKind::Inject {
            step: 2,
            taken,
            taken_at_ns,
            injector_ns,
            ..
        }) = act
        {
            (*taken, *taken_at_ns, *injector_ns) = (Taken::No, None, None);
        }
    }
    breaks(&untaken, "step.taken", "2", Outcome::Fail);
    let results = failures(&receipt(&untaken));
    assert!(
        results.iter().all(|(.., result)| *result == Outcome::Fail),
        "{results:?}"
    );
}

/// The script without a frame and without a locked signal.
fn unlocked() -> Script {
    let mut script = passing();
    let locked = |act: &Act| {
        let locked = SignalSeen::Locked;
        matches!(act, Act::Event(EventKind::DisplaySignal { state }) if *state == locked)
    };
    script.retain(|(_, act)| !locked(act) && !matches!(act, Act::Frame(_)));
    script
}

#[test]
fn a_signal_that_an_earlier_cold_boot_had_is_missing_by_the_board() {
    // The result of `display.no_signal` in the second of two cold boots.
    let second = |scripts: [&Script; 2]| {
        let [mut run, next] = scripts.map(receipt);
        let plan = plan_text().replacen("cold_boots = 1", "cold_boots = 2", 1);
        run.inputs.run_plan = text(&plan);
        let mut next = next.entries[0].cold_boots[0].clone();
        next.index = 1;
        for (item, measurement) in next.measurements.iter_mut().enumerate() {
            let file = measurement.file.as_mut();
            file.into_iter()
                .for_each(|file| *file = samples_file(0, 1, item));
        }
        run.entries[0].cold_boots.push(next);
        let run = rejudge(&run).unwrap();
        let read = Receipt::parse(run.render().as_bytes()).unwrap();
        assert_eq!(rejudge(&read).as_ref(), Ok(&run));
        let mut checks = run.entries[0].cold_boots[1].checks.iter();
        let check = checks.find(|check| check.rule == "display.no_signal");
        check.unwrap().result
    };
    let (locked, dark) = (passing(), unlocked());
    assert_eq!(second([&locked, &dark]), Outcome::Fail);
    assert_eq!(second([&locked, &locked]), Outcome::Pass);
    let mut mute = unlocked();
    mute.retain(|(_, act)| !matches!(act, Act::Event(EventKind::DisplaySignal { .. })));
    assert_eq!(second([&locked, &mute]), Outcome::Fault);
    // A device that stalls is the bench's, whatever came before, and so is one
    // that cannot tell and gives no picture at all while a step looks, not even
    // one of its own, whatever it gives later.
    assert_eq!(second([&locked, &shown(&[])]), Outcome::Fault);
    let end = |act: &Act| is(|event| matches!(event, EventKind::End { .. }))(act);
    for late in [None, Some(SignalSeen::Lost), Some(SignalSeen::Locked)] {
        let mut silent = unlocked();
        for (_, act) in &mut silent {
            if let Act::Event(EventKind::DisplaySignal { state }) = act {
                *state = SignalSeen::Unknown;
            }
        }
        let after = 1 + silent.iter().position(|(_, act)| end(act)).unwrap();
        let late = late.map(|state| (silent[after - 1].0, display(state)));
        silent.splice(after..after, late);
        assert_eq!(second([&locked, &silent]), Outcome::Fault);
    }
}

/// `script` with everything from `from` ms on `by` ms later, and with it when
/// the board took a report that was sent then and the clock of the injector.
fn delayed(mut script: Script, from: u64, by: u64) -> Script {
    for (at, act) in script.iter_mut().filter(|(at, _)| *at >= from) {
        *at += by;
        if let Act::Event(EventKind::Inject {
            taken_at_ns,
            injector_ns,
            ..
        }) = act
        {
            for time in [taken_at_ns, injector_ns].into_iter().flatten() {
                *time += by * MS;
            }
        }
        if let Act::Event(EventKind::Detach { injector_ns, .. }) = act {
            *injector_ns = injector_ns.map(|time| time + by * MS);
        }
    }
    script
}

#[test]
fn a_wait_that_ends_between_two_frames_is_no_fault_of_the_bench() {
    let stalled = |script: &Script, from: &str, to: &str| {
        let plan = plan_text();
        assert_eq!(plan.matches(from).count(), 1, "{from}");
        let found = failures(&planned(script, &plan.replace(from, to)));
        let fails = |rule: &str| found.iter().any(|(name, ..)| name == rule);
        assert!(fails("step.region"), "{found:?}");
        fails("display.no_signal")
    };
    // The step looks for one millisecond, 205 ms after the key was sent, and
    // no frame arrives in it. The last frame, still the old one, arrived seven
    // milliseconds before it, or, with a gap, more than ten periods before it.
    let limit = "timeout_ms = 1000, max_latency_ns";
    let short = "timeout_ms = 1, max_latency_ns";
    for gap in [false, true] {
        let mut script = passing();
        script.retain(|(at, act)| !matches!(act, Act::Frame(_)) || *at < 2740);
        let mut script = delayed(script, 2745, 200);
        let times = (0..45).map(|n| 2751 + 17 * n);
        let times = times.filter(|at| !gap || !(2769..2946).contains(at));
        script.extend(times.map(|at| (at, Act::Frame(OLD))));
        script.sort_by_key(|(at, _)| *at);
        assert_eq!(stalled(&script, limit, short), gap);
    }
    // A device that gives nothing from the key on shows it once two frame
    // periods have passed since the key was sent, five milliseconds before the
    // step started, though the baseline came less than ten periods ago. After a
    // single frame only ten periods without one would tell, and with a signal
    // that was lost no frame had to come. The frames come again for the last
    // step, which has the same key.
    let lost = display(SignalSeen::Lost);
    let lost = vec![(2760, lost), (3276, display(SignalSeen::Locked))];
    for (timeout, acts, stalls) in [
        (28, vec![], false),
        (29, vec![], true),
        (150, vec![], true),
        (150, vec![(2751, Act::Frame(OLD))], false),
        (150, lost, false),
    ] {
        let mut script = passing();
        script.retain(|(at, act)| !matches!(act, Act::Frame(_)) || *at < 2740);
        script.extend(acts);
        script.extend([3285, 3302].map(|at| (at, Act::Frame(OLD))));
        script.sort_by_key(|(at, _)| *at);
        let to = format!("timeout_ms = {timeout}, max_latency_ns");
        assert_eq!(stalled(&script, limit, &to), stalls, "{timeout} ms");
    }
    // The end of the cold boot, 60 ms after the key, tells nothing: the wait
    // goes on, and the frames before the key are less than ten periods old.
    let mut cut = passing();
    cut.retain(|(at, _)| *at <= 2745 || *at >= 3310);
    for (at, _) in cut.iter_mut().filter(|(at, _)| *at >= 3310) {
        *at -= 510;
    }
    assert!(!stalled(&cut, limit, limit));
    // A run that is busy with another device can end the cold boot long after
    // the boot timeout, from which on it takes no frame. The last frame came 11
    // ms before the timeout, or 215 ms.
    let mut busy = passing();
    busy.retain(|(at, _)| *at <= 2745 || *at >= 3310);
    let timeout = "boot_timeout_ms = 670";
    for (frames, stalls) in [(15, false), (3, true)] {
        let mut busy = busy.clone();
        busy.extend((0..frames).map(|n| (2751 + 17 * n, Act::Frame(OLD))));
        busy.sort_by_key(|(at, _)| *at);
        let found = stalled(&busy, "boot_timeout_ms = 60000", timeout);
        assert_eq!(found, stalls, "{frames} frames");
    }
    // A step without a key sees no frame before its start: nothing tells
    // before two frame periods, 33.3 ms, have passed.
    let mut blind = passing();
    blind.retain(|(at, act)| !matches!(act, Act::Frame(_)) || *at > 2740);
    let blind = delayed(blind, 2740, 10);
    for (timeout, stalls) in [(33, false), (34, true)] {
        let to = format!("timeout_ms = {timeout}, since = \"none\"");
        let found = stalled(&blind, "timeout_ms = 1000, since = \"none\"", &to);
        assert_eq!(found, stalls, "{timeout} ms");
    }
    // Nor does the boot timeout tell when it ends the wait after 40 ms, just as
    // the end of the cold boot does not.
    let timeout = "boot_timeout_ms = 420";
    assert!(!stalled(&blind, "boot_timeout_ms = 60000", timeout));
}

#[test]
fn a_display_without_a_signal_is_a_fault_of_the_bench() {
    // Never locked, and stalled while it was locked.
    let dark = shown(&[]);
    let rule = ("display.no_signal", "capture", Outcome::Fault);
    breaks(&unlocked(), rule.0, rule.1, rule.2);
    breaks(&dark, rule.0, rule.1, rule.2);
    // Frames went on to come, and showed the old picture.
    let old: Vec<_> = (0..70).map(|n| (2751 + 17 * n, Act::Frame(OLD))).collect();
    let found = failures(&receipt(&shown(&old[..33])));
    assert!(!found.iter().any(|(name, ..)| name == rule.0), "{found:?}");
    // The device gives its first picture a millisecond after a step stopped
    // looking, and the steps after it pass. When it could not tell until then
    // whether it had a signal, nothing tells what the board showed; when it
    // said that there was none, the board was late.
    let plan = plan_text();
    let limit = "timeout_ms = 1000, since = \"none\"";
    assert_eq!(plan.matches(limit).count(), 1);
    let plan = plan.replace(limit, "timeout_ms = 5, since = \"none\"");
    for (state, silent) in [(SignalSeen::Unknown, true), (SignalSeen::Lost, false)] {
        let signal = |act: &Act| matches!(act, Act::Event(EventKind::DisplaySignal { .. }));
        let mut late = passing();
        late.retain(|(_, act)| !signal(act));
        late.extend([(2310, display(state)), (2716, display(SignalSeen::Locked))]);
        late.sort_by_key(|(at, _)| *at);
        let mut expected = vec![("step.region".into(), "1".into(), Outcome::Fail)];
        if silent {
            expected.insert(0, (rule.0.into(), rule.1.into(), rule.2));
        }
        assert_eq!(failures(&planned(&late, &plan)), expected);
    }
    let limit = EventKind::End {
        reason: EndReason::LookLimit,
    };
    let end = |event: &EventKind| matches!(event, EventKind::End { .. });
    let script = edited(is(end), |_| Some(Act::Event(limit.clone())));
    breaks(&script, "display.look_limit", "capture", Outcome::Fail);
}

#[test]
fn the_record_of_the_system_under_test_is_whole_and_covers_every_key() {
    let rule = ("system_log.incomplete", "system_log", Outcome::Fail);
    let last = |act: &Act| matches!(act, Act::Line("record ends"));
    breaks(&edited(last, |_| None), rule.0, rule.1, rule.2);
    let asked = |event: &EventKind| matches!(event, EventKind::LogRequest { .. });
    breaks(&edited(is(asked), |_| None), rule.0, rule.1, rule.2);
    // The last line has 2 s from the request on.
    let last = |at: u64| delayed(passing(), 3300, at - 3300);
    assert_eq!(failures(&receipt(&last(5284))), []);
    breaks(&last(5285), rule.0, rule.1, rule.2);
    // A key pressed after the only request, in a cold boot that ended before
    // the next one.
    let mut early = passing();
    let at = early.iter().position(|(_, act)| is(asked)(act)).unwrap();
    let (_, mut request) = early.remove(at);
    if let Act::Event(EventKind::LogRequest { after_step, .. }) = &mut request {
        *after_step = 4;
    }
    let hold = early.iter().position(|(_, act)| of_step(5)(act)).unwrap();
    early.insert(hold, (2770, request));
    let awaits = |act: &Act| matches!(act, Act::Event(EventKind::AwaitRegion { step: 6 }));
    early.retain(|(_, act)| !awaits(act) && !of_step(7)(act));
    let every = plan_text().replace("every_presses = 50", "every_presses = 1");
    let found = failures_again(&planned(&early, &every));
    assert!(
        found.contains(&(rule.0.into(), rule.1.into(), rule.2)),
        "{found:?}"
    );
    // A run waits for the last line until its time is over, 2 s after it asked.
    let (board, plan) = (Board::parse(BOARD).unwrap(), RunPlan::parse(PLAN).unwrap());
    let instance = Instance::parse(INSTANCE).unwrap();
    let request = EventKind::LogRequest {
        after_step: 7,
        bytes_base64: Base64(b"record\r".to_vec()),
    };
    let request = events(&[(3284, Act::Event(request))]);
    let read = |last: u64, bytes: &[u8]| {
        let tftp = &instance.parameters().tftp;
        let mut matcher = Matcher::new(&board, &plan.entries[0], tftp, &[]);
        matcher.push(3290 * MS, b"record begins\r\n");
        matcher.push(last * MS, bytes);
        matcher
    };
    let answered = |last: u64, now: u64| {
        let matcher = read(last, b"record ends\r\n");
        let progress = matcher.progress(&request, &|_, _| None);
        let outcome = progress.answered(now * MS);
        outcome.map(|outcome| (outcome.at_ns / MS, outcome.failed))
    };
    assert_eq!(answered(5284, 5283), None);
    assert_eq!(answered(5284, 5284), Some((5284, false)));
    assert_eq!(answered(5285, 5285), Some((5284, true)));
    // A last line without its end is none, also once the cold boot is over.
    let ends = |bytes: &[u8]| {
        let seen = read(3300, bytes).finish(&request, &|_, _| None);
        seen.system_logs.unwrap()[0].to_line
    };
    assert_eq!(ends(b"record ends"), None);
    assert_eq!(ends(b"record ends\r\n"), Some(15));
    // A run asks after so many presses, once no key is held, and at the end.
    let ask = |every: u32| {
        let to = format!("every_presses = {every}");
        let plan = RunPlan::parse(&PLAN.replace("every_presses = 50", &to)).unwrap();
        progress::requests(&plan.entries[0])
            .into_iter()
            .collect::<Vec<_>>()
    };
    assert_eq!((ask(50), ask(1), ask(2)), (vec![7], vec![4, 5], vec![5]));
}

/// The JSON pointer of what makes reading refuse the receipt that `edit`
/// changed.
#[track_caller]
fn refused(edit: impl Fn(&mut Receipt)) -> String {
    let mut receipt = receipt(&passing());
    edit(&mut receipt);
    match Receipt::parse(receipt.render().as_bytes()) {
        Err(ReceiptError::Invalid { at, .. }) => at,
        other => panic!("{:?}", other.map(|_| "it was read")),
    }
}

fn boot(receipt: &mut Receipt) -> &mut ColdBootRecord {
    &mut receipt.entries[0].cold_boots[0]
}

fn shows(receipt: &mut Receipt) -> &mut Display {
    boot(receipt).display.as_mut().unwrap()
}

/// The places of the send, of the press of the hold, before its release, of
/// the last release and, after it, of the request for the record among the
/// events of [`passing`].
const SEND: usize = 11;
const HOLD: usize = 16;
const RELEASE: usize = 19;
const REQUEST: usize = 20;

#[test]
fn reading_checks_what_ties_the_new_keys_together() {
    type Edit = fn(&mut Receipt);
    let at = |key: &str| format!("/entries/0/cold_boots/0/{key}");
    let cases: Vec<(String, Edit)> = vec![
        ("/series/index".into(), |r| {
            r.series.as_mut().unwrap().index = 3
        }),
        ("/series/previous_sha256".into(), |r| {
            r.series.as_mut().unwrap().previous_sha256 = None
        }),
        // The first part comes after none.
        ("/series/previous_sha256".into(), |r| {
            r.series.as_mut().unwrap().index = 0
        }),
        ("/bench/devices".into(), |r| r.bench.devices.swap(0, 1)),
        ("/bench/devices".into(), |r| {
            r.bench
                .devices
                .retain(|device| device.name.is_some() || device.bound_by.is_none())
        }),
        ("/bench/simulated".into(), |r| r.bench.simulated = false),
        ("/bench/capabilities/version".into(), |r| {
            r.bench.capabilities.version = 2
        }),
        ("/bench/capabilities/names".into(), |r| {
            r.bench.capabilities.names.pop();
        }),
        ("/inputs/instance/format_version".into(), |r| {
            r.inputs.instance.format_version = 3
        }),
        ("/inputs/instance/parameters".into(), |r| {
            r.inputs.instance.format_version = 1
        }),
        ("/inputs/pictures".into(), |r| r.inputs.pictures.clear()),
        ("/inputs/pictures".into(), |r| {
            r.inputs.pictures[0].pixels_base64.0[0] ^= 1
        }),
        (at("boot_method"), |r| {
            boot(r).boot_method = "network".into()
        }),
        (at("display"), |r| boot(r).display = None),
        (at("measurements"), |r| {
            boot(r).measurements.pop();
        }),
        (at("measurements/0/samples"), |r| {
            boot(r).measurements[0].samples = 8
        }),
        (at("measurements/0/voltage"), |r| {
            boot(r).measurements[0].voltage = None
        }),
        // The stretch of the supply starts at the power on and ends at the end
        // of the cold boot, or at the first line of each marker.
        (at("measurements/0/from_ns"), |r| {
            let seen = &mut boot(r).measurements[0];
            (seen.from_ns, seen.to_ns) = (None, None);
        }),
        (at("measurements/0/to_ns"), |r| {
            boot(r).measurements[0].to_ns = None
        }),
        (at("measurements/1/from_ns"), |r| {
            boot(r).measurements[1].from_ns = Some(2701 * MS)
        }),
        // A marker of a line that the console output does not have is none.
        (at("measurements/1/from_ns"), |r| {
            boot(r).observations.markers[1].line = u64::MAX
        }),
        // A lost sample is more than the plan allows, so there is no mean.
        (at("measurements/0/voltage"), |r| {
            let seen = &mut boot(r).measurements[0];
            (seen.samples, seen.lost) = (8, 1);
        }),
        (at("measurements/0/file_sha256"), |r| {
            boot(r).measurements[0].file_sha256 = None
        }),
        (at("measurements/0/file"), |r| {
            boot(r).measurements[0].file = Some("supply-0-0-1.txt".into())
        }),
        (at("observations/system_logs"), |r| {
            boot(r).observations.system_logs = None
        }),
        (at("events/12"), |r| {
            boot(r).events[12].event = EventKind::AwaitRegion { step: 0 }
        }),
        (at("display/looks/1"), |r| shows(r).looks[1].step = 2),
        (at("display/looks/1"), |r| shows(r).looks[1].step = 0),
        (at("display/looks/1"), |r| shows(r).looks[1].frames = 2),
        (at("display/looks/0"), |r| {
            shows(r).looks[0].brightness = None
        }),
        (at("display/looks/6"), |r| shows(r).looks[6].outliers = None),
        (at("display/looks/6"), |r| {
            shows(r).looks[6].pixels_base64.as_mut().unwrap().0[0] ^= 1
        }),
        // Its pixels have no outlier, and a region has only so many pixels.
        (at("display/looks/6"), |r| {
            shows(r).looks[6].outliers = Some(1)
        }),
        (at("display/looks/4"), |r| {
            shows(r).looks[4].outliers = Some(400 * 48 + 1)
        }),
        (at("display/looks/0"), |r| shows(r).looks[0].baseline = true),
        (at("display/looks/0"), |r| {
            shows(r).looks[0].last.sequence += 1
        }),
        (at("display"), |r| shows(r).frames = 3),
        // Step 3 looked at three frames.
        (at("display/looks/3"), |r| shows(r).frames = 2),
        // Only the last look of a step holds pixels, and a frame comes only
        // with a signal.
        (at("display/looks/2"), |r| {
            shows(r).looks[2].pixels_base64 = Some(Base64(field(OLD)))
        }),
        (at("display/frames"), |r| {
            let state = SignalSeen::Lost;
            boot(r).events[10].event = EventKind::DisplaySignal { state }
        }),
        // The tool sets a signal through a device, no instrument has the name
        // of another or of the role that a meter can name, and a kind is a name.
        ("/bench/devices".into(), |r| {
            let again = r.bench.devices.last().unwrap().clone();
            r.bench.devices.push(again)
        }),
        ("/bench/devices".into(), |r| {
            let boot_control = DeviceRole::Role(Role::BootControl);
            r.bench.devices.retain(|device| device.role != boot_control)
        }),
        ("/bench/devices".into(), |r| {
            let meter = r.bench.devices.last_mut().unwrap();
            meter.name = Some("power_confirmation".into())
        }),
        ("/bench/devices".into(), |r| {
            r.bench.devices[0].kind = "Relay board".into()
        }),
        // An index names an event or a step of its kind.
        (at("observations"), |r| {
            boot(r).observations.steps[0].send_event = Some(0)
        }),
        (at("observations"), |r| {
            boot(r).observations.steps[0].send_event = Some(999)
        }),
        (at("observations"), |r| {
            boot(r).observations.steps[2].inject_events = vec![0]
        }),
        (at("observations"), |r| {
            boot(r).observations.steps[2].inject_events = vec![HOLD]
        }),
        (at("observations"), |r| {
            boot(r).observations.steps[7].inject_events = vec![REQUEST]
        }),
        (at("observations"), |r| {
            boot(r).observations.steps[0].step = 8
        }),
        (at("observations"), |r| {
            let region = boot(r).observations.steps[3].region.as_mut();
            region.unwrap().key_step = Some(0)
        }),
        (at("observations"), |r| {
            let logs = boot(r).observations.system_logs.as_mut();
            logs.unwrap()[0].request_event = 999
        }),
        // Only a cold boot has events of a step: each once, in the order of
        // the steps, the release of a hold after its press.
        ("/start/events".into(), |r| {
            let sent = boot(r).events[SEND].clone();
            r.start.events.push(sent)
        }),
        ("/entries".into(), |r| {
            let sent = boot(r).events[SEND].clone();
            r.entries[0].events.push(sent)
        }),
        (at("events/21"), |r| {
            let sent = boot(r).events[SEND].clone();
            boot(r).events.insert(REQUEST + 1, sent)
        }),
        (at("events/17"), |r| {
            let press = boot(r).events[HOLD].event.clone();
            boot(r).events[HOLD + 1].event = press
        }),
        (at("events/14"), |r| boot(r).events[14].received = 0),
        // The texts are those of the plan, and a run asks for the record after
        // the steps that it says.
        (at("events/11"), |r| {
            if let EventKind::Send { bytes_base64, .. } = &mut boot(r).events[SEND].event {
                bytes_base64.0.pop();
            }
        }),
        (at("events/20"), |r| {
            if let EventKind::LogRequest { bytes_base64, .. } = &mut boot(r).events[REQUEST].event {
                bytes_base64.0.pop();
            }
        }),
        (at("events/20"), |r| {
            let plan = plan_text().replace("every_presses = 50", "every_presses = 1");
            r.inputs.run_plan = text(&plan)
        }),
        (at("events"), |r| {
            let plan = plan_text().replace("every_presses = 50", "every_presses = 1");
            r.inputs.run_plan = text(&plan);
            boot(r).observations.system_logs = Some(Vec::new());
            boot(r).events.remove(REQUEST);
        }),
        // A second one of each event that comes once, a signal that a hand sets, and a
        // report that the board took after the end.
        (at("events/1"), |r| {
            boot(r).events[0].event = EventKind::CaptureReady {}
        }),
        (at("events/7"), |r| {
            boot(r).events[6].event = boot(r).events[7].event.clone()
        }),
        (at("events/24"), |r| {
            boot(r).events[24].event = boot(r).events[22].event.clone()
        }),
        (at("events/9"), |r| {
            let result = UsbLoad::NoBoard;
            boot(r).events[9].event = EventKind::UsbLoad { result }
        }),
        ("/entries".into(), |r| {
            let (signal, level) = ("radio".into(), Level::High);
            boot(r).events[0].event = EventKind::SetSignal { signal, level }
        }),
        (at("events/19"), |r| {
            if let EventKind::Inject { taken_at_ns, .. } = &mut boot(r).events[RELEASE].event {
                *taken_at_ns = Some(3310 * MS + 1)
            }
        }),
        // An injector that confirmed gave its starts and its clock, and a
        // report is unknown only when it failed.
        ("/entries".into(), |r| {
            r.start.events[0].event = EventKind::Detach {
                confirmed: true,
                starts: None,
                injector_ns: Some(5),
            }
        }),
        ("/entries".into(), |r| {
            r.start.events[0].event = EventKind::Detach {
                confirmed: true,
                starts: Some(1),
                injector_ns: None,
            }
        }),
        ("/entries".into(), |r| {
            r.start.events[0].event = EventKind::Detach {
                confirmed: false,
                starts: Some(1),
                injector_ns: Some(5),
            }
        }),
        (at("events/15"), |r| {
            if let EventKind::Inject {
                taken, taken_at_ns, ..
            } = &mut boot(r).events[15].event
            {
                (*taken, *taken_at_ns) = (Taken::Unknown, None);
            }
        }),
    ];
    for (number, (at, edit)) in cases.iter().enumerate() {
        assert_eq!(refused(edit), *at, "case {number}");
    }
    // A device that failed is one of the bench.
    let failed = |r: &mut Receipt| {
        let (role, detail) = (Role::Capture, "it went away".into());
        r.bench.devices.retain(|device| device.kind != "none");
        boot(r).events[3].event = EventKind::DeviceError { role, detail };
    };
    let mut changed = receipt(&passing());
    failed(&mut changed);
    assert!(Receipt::parse(changed.render().as_bytes()).is_ok());
    // A region of more than 262144 pixels holds none.
    let plan = plan_text();
    let code = "{ name = \"code\", x = 0, y = 0, width = 64, height = 32 }";
    assert_eq!(plan.matches(code).count(), 1);
    let whole = "{ name = \"code\", x = 0, y = 0, width = 640, height = 480 }";
    let mut large = planned(&passing(), &plan.replace(code, whole));
    assert!(Receipt::parse(large.render().as_bytes()).is_ok());
    let look = &mut shows(&mut large).looks[0];
    assert_eq!(look.pixels_base64, None);
    look.pixels_base64 = Some(Base64(frame(NEW)));
    let read = Receipt::parse(large.render().as_bytes());
    assert!(
        matches!(read, Err(ReceiptError::Invalid { at: found, .. }) if found == at("display/looks/0"))
    );
}

/// Reading takes the looks as they are recorded; a step does not pass by one
/// that no run takes.
#[test]
fn a_look_that_a_step_never_took_does_not_pass_it() {
    // Step 3 waits until 3245, before the cold boot ends at 3310.
    let limit = "timeout_ms = 1000, max_latency_ns";
    let plan = plan_text();
    assert_eq!(plan.matches(limit).count(), 1);
    let plan = plan.replace(limit, "timeout_ms = 500, max_latency_ns");
    let failed = |edit: &dyn Fn(&mut Receipt)| {
        let mut receipt = planned(&passing(), &plan);
        edit(&mut receipt);
        let read = Receipt::parse(receipt.render().as_bytes()).unwrap();
        failures(&rejudge(&read).unwrap())
    };
    let fails = |rule: &str, step: usize| (rule.to_string(), step.to_string(), Outcome::Fail);
    // The baseline shows the picture already, and a frame after it as well,
    // which is no match and gives no latency.
    let found = failed(&|r| {
        let looks = &mut shows(r).looks;
        looks[1].sha256 = looks[3].sha256.clone();
    });
    assert!(found.contains(&fails("step.region", 3)), "{found:?}");
    assert!(found.contains(&fails("step.latency", 3)), "{found:?}");
    // The match of step 3 is a millisecond after its time is over, that of
    // step 6 after the end, the frame of step 1 before the step started, and
    // the baseline of step 3 after its key was sent.
    for (look, at, step) in [(3, 3246, 3), (6, 3311, 6), (0, 2709, 1), (1, 2741, 3)] {
        let found = failed(&|r| {
            let look = &mut shows(r).looks[look];
            let lasted = look.last.at_ns - look.first.at_ns;
            (look.first.at_ns, look.last.at_ns) = (at * MS, at * MS + lasted);
        });
        assert!(
            found.contains(&fails("step.region", step)),
            "{at}: {found:?}"
        );
    }
    // So does a stretch that goes on after the time is over.
    let lasts = |until: u64| {
        failed(&|r| {
            let look = &mut shows(r).looks[3];
            look.last.sequence += 1;
            (look.last.at_ns, look.frames) = (until * MS, 2);
        })
    };
    assert_eq!(lasts(3245), []);
    assert!(lasts(3246).contains(&fails("step.region", 3)));
    // The match of step 3, at 2768, is a millisecond after the boot timeout.
    let matched = |timeout: u64| {
        let to = format!("boot_timeout_ms = {timeout}");
        let plan = plan_text().replace("boot_timeout_ms = 60000", &to);
        !failures(&planned(&passing(), &plan)).contains(&fails("step.region", 3))
    };
    assert!(matched(438) && !matched(437));
}

#[test]
fn a_public_version_withholds_what_a_display_showed() {
    let receipt = receipt(&passing());
    let instance = Instance::parse(INSTANCE).unwrap();
    let public = public_version(&receipt, &instance.deidentify_values()).unwrap();
    let text = public.render();
    assert_eq!(PublicReceipt::parse(text.as_bytes()).as_ref(), Ok(&public));
    let display = "/entries/0/cold_boots/0/display";
    let withheld = public.withheld.last().unwrap();
    let found = (&withheld.field[..], withheld.length, &withheld.rule[..]);
    assert_eq!(found, (display, 7, public::PIXELS_RULE));
    let value = |at: &str| public.receipt.pointer(at).unwrap();
    for look in 0..7 {
        for key in ["sha256", "brightness", "outliers", "pixels_base64"] {
            assert!(
                value(&format!("{display}/looks/{look}/{key}")).is_null(),
                "{look} {key}"
            );
        }
    }
    let region = "/entries/0/cold_boots/0/observations/steps/6/region";
    assert!(value(&format!("{region}/found")).is_null());
    assert!(value(&format!("{region}/outliers")).is_null());
    assert!(
        !value(&format!("{region}/match")).is_null()
            && !value(&format!("{region}/expected")).is_null()
    );
    // The pictures of the plan stay, and no device's bind is in either.
    let pixels = &receipt.inputs.pictures[0].pixels_base64;
    let kept = serde_json::to_value(pixels).unwrap();
    assert_eq!(value("/inputs/pictures/0/pixels_base64"), &kept);
    assert!(!receipt.render().contains("SYN-") && !text.contains("SYN-"));

    // What a step expects is never rewritten, so a value to hide in it is a
    // leak; the pixels of a picture are not searched.
    let hiding = |value: &str| {
        let (rule, value) = ("instance.local.console.path".into(), value.into());
        public_version(&receipt, &[InstanceValue { rule, value }])
    };
    let leaks = hiding("0101").unwrap_err();
    let expected = "/entries/0/cold_boots/0/observations/steps/1/region/expected";
    assert!(leaks.iter().any(|leak| leak.field == expected), "{leaks:?}");
    let picture = serde_json::to_string(pixels).unwrap();
    assert_eq!(&picture[1..5], "y8vL");
    assert!(hiding("y8vL").is_ok());

    // One that shows a digest, or does not say what it withholds, is refused.
    let mut shown = public.clone();
    let at = format!("{display}/looks/0/sha256");
    *shown.receipt.pointer_mut(&at).unwrap() = "0".repeat(64).into();
    assert!(matches!(shown.check(), Err(ReceiptError::Invalid { at, .. }) if at == "/withheld"));
    let mut silent = public.clone();
    silent.withheld.pop();
    assert!(matches!(silent.check(), Err(ReceiptError::Invalid { at, .. }) if at == "/withheld"));
    let mut first = public;
    first.format_version = 1;
    assert!(matches!(first.check(), Err(ReceiptError::Invalid { at, .. }) if at == "/receipt"));
}
