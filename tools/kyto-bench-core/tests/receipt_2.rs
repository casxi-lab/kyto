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
use kyto_bench_core::instance::{Instance, Quantity, Role};
use kyto_bench_core::names::{GenerationName, PayloadName};
use kyto_bench_core::observe::Observations;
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
    Capabilities, DeviceRecord, Measurement, PictureRecord, Series, Statistics, samples_file,
};
use kyto_bench_core::rejudge::rejudge;

const BOARD: &str = include_str!("../../kyto-bench/tests/data/version-2/board.toml");
const INSTANCE: &str = include_str!("../../kyto-bench/tests/data/version-2/instance.toml");
const PLAN: &str = include_str!("../../kyto-bench/tests/data/version-2/run-plan.toml");

const MS: u64 = 1_000_000;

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
        injector_ns: Some(taken * MS),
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

/// The measurement of item `item` over `periods` periods from `from` ms.
fn measured(
    meter: &str,
    item: usize,
    from: u64,
    to: u64,
    samples: u64,
    voltage: bool,
) -> Measurement {
    let given = Statistics {
        mean_micro: 100_000,
        min_micro: 99_000,
        max_micro: 101_000,
    };
    let some = samples > 0;
    Measurement {
        meter: meter.into(),
        from_ns: Some(from * MS),
        to_ns: Some(to * MS),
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
    let board = Board::parse(BOARD).unwrap();
    let instance = Instance::parse(INSTANCE).unwrap();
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
                    } => watcher.key_sent(*step),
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
            measured("running", 0, 2330, 3310, 9, true),
            measured("core", 1, 2700, 3310, 0, false),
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
                sha256: Sha256::of(INSTANCE.as_bytes()),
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
    // Its clock went on 771 ms, as the bench clock did; one that lags by a
    // second or more was started again.
    for (lag, count) in [(0, 0), (700, 0)] {
        let script = edited(is(detached), |_| Some(detach(1, (1_771 - lag) * MS)));
        assert_eq!(failures(&receipt(&script)).len(), count, "{lag}");
    }
    // A keyboard that connects only after a key was sent is out of order.
    let mut late = passing();
    let at = late.iter().position(|(_, act)| is(attached)(act)).unwrap();
    let (_, act) = late.remove(at);
    let press = late.iter().position(|(_, act)| of_step(2)(act)).unwrap();
    late.insert(press + 1, (2740, act));
    breaks(&late, "power.order", "events", fault);

    // The first power off comes after a disconnection too.
    let mut start = receipt(&passing());
    start.start.events.remove(0);
    let again = rejudge(&start).unwrap();
    let check = &again.entries[0].checks[1];
    assert_eq!((&check.rule[..], check.result), ("input.link", fault));
    assert_eq!(again.verdict, Some(Verdict::BenchFault));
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
                injector_ns,
                ..
            }) => Some(Act::Event(EventKind::Inject {
                step,
                action,
                page,
                usage,
                taken,
                taken_at_ns: None,
                usb,
                injector_ns,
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
    breaks(
        &with(Taken::Unknown, configured),
        rule.0,
        rule.1,
        Outcome::Fault,
    );
    breaks(&edited(of_step(4), |_| None), rule.0, rule.1, Outcome::Fail);
    // A hold has two reports.
    breaks(
        &edited(of_step(5), |_| None),
        "step.taken",
        "5",
        Outcome::Fail,
    );
}

/// The script whose frames after the key are `frames`, each at its time, in
/// place of its own.
fn shown(frames: &[(u64, Act)]) -> Script {
    let mut script = passing();
    script.retain(|(at, act)| !matches!(act, Act::Frame(_)) || *at < 2740);
    script.extend(frames.iter().cloned());
    script.sort_by_key(|(at, _)| *at);
    script
}

#[test]
fn a_region_shows_what_its_key_did_and_in_time() {
    let fail = Outcome::Fail;
    let (old, new) = (Act::Frame(OLD), Act::Frame(NEW));
    // The new picture never came, or came after the timeout.
    breaks(&shown(&[(2751, old.clone())]), "step.region", "3", fail);
    // The signal was lost just before the frame that matched.
    let lost = [
        (2751, old.clone()),
        (2755, display(SignalSeen::Lost)),
        (2760, display(SignalSeen::Locked)),
        (2768, new.clone()),
    ];
    breaks(&shown(&lost), "step.region", "3", fail);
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
    let within = [(2751, old), (2863, new)];
    assert_eq!(failures(&receipt(&shown(&within))), []);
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
    // A key that the board did not take is no fault of the bench.
    let mut untaken = missed(2782, 2816);
    for (_, act) in &mut untaken {
        if let Act::Event(EventKind::Inject {
            step: 2,
            taken,
            taken_at_ns,
            ..
        }) = act
        {
            (*taken, *taken_at_ns) = (Taken::No, None);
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

/// `script` with everything from `from` ms on `by` ms later.
fn delayed(script: Script, from: u64, by: u64) -> Script {
    let time = |at: u64| if at < from { at } else { at + by };
    let acts = script.into_iter();
    acts.map(|(at, act)| (time(at), act)).collect()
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
    // A key pressed after the only request.
    let mut early = passing();
    let at = early.iter().position(|(_, act)| is(asked)(act)).unwrap();
    let (_, request) = early.remove(at);
    let hold = early.iter().position(|(_, act)| of_step(5)(act)).unwrap();
    early.insert(hold, (2770, request));
    breaks(&early, rule.0, rule.1, rule.2);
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
        // A lost sample is more than the plan allows, so there is no mean.
        (at("measurements/0/voltage"), |r| {
            let seen = &mut boot(r).measurements[0];
            (seen.samples, seen.lost) = (8, 1);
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
    let mut receipt = receipt(&passing());
    failed(&mut receipt);
    assert!(Receipt::parse(receipt.render().as_bytes()).is_ok());
}

/// Reading takes the looks as they are recorded; a step does not pass by one
/// that no run takes.
#[test]
fn a_look_that_a_step_never_took_does_not_pass_it() {
    let failed = |edit: fn(&mut Receipt)| {
        let mut receipt = receipt(&passing());
        edit(&mut receipt);
        let read = Receipt::parse(receipt.render().as_bytes()).unwrap();
        failures(&rejudge(&read).unwrap())
    };
    let region = ("step.region".to_string(), "3".to_string(), Outcome::Fail);
    // The baseline shows the picture already, and a frame after it as well.
    let found = failed(|r| {
        let looks = &mut shows(r).looks;
        looks[1].sha256 = looks[3].sha256.clone();
    });
    assert!(found.contains(&region), "{found:?}");
    // The match is a millisecond after the timeout of a second.
    let found = failed(|r| {
        let look = &mut shows(r).looks[3];
        look.first.at_ns = 3746 * MS;
        look.last.at_ns = 3746 * MS;
    });
    assert!(found.contains(&region), "{found:?}");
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
