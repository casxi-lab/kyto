//! The requirements of the key injector in `docs/firmware/requirements.md`, by
//! examples.

mod common;

use common::{A, Bench, MS, SESSION, start};
use injector_logic::{
    BusEvent, Injector, Input, LAPSE_US, OFF_US, Outcome, Output, RELEASE_US, Start, WATCHDOG_US,
};
use kyto_link::{
    BEAT_US, Cause, Command, CommandKind, Faults, Frames, KeyReport, Reason, Release, Reply, Reset,
    Usb, Why,
};

const OPEN: Command = Command::Open { session: SESSION };
const ATTACH: Command = Command::Attach { session: SESSION };
const BEAT: Command = Command::Beat { session: SESSION };

fn keys(report: KeyReport) -> Command {
    Command::Keys {
        session: SESSION,
        within_ms: 100,
        report,
    }
}

fn refused(command: CommandKind, reason: Reason) -> Reply {
    Reply::Refused { command, reason }
}

fn detached(cause: Cause, release: Release, since_us: u64) -> Reply {
    Reply::Detached {
        cause,
        release,
        since_us,
    }
}

/// Submits the report without keys; its ticket.
fn release_of(output: Option<Output>) -> u32 {
    match output {
        Some(Output::Submit { ticket, report }) if report == KeyReport::NONE => ticket,
        other => panic!("{other:?} instead of the report without keys"),
    }
}

// Connecting only by command.

#[test]
fn nothing_connects_the_keyboard_after_power_on_without_a_command() {
    let mut bench = Bench::new();
    for _ in 0..10_000 {
        bench.now += MS;
        for input in [
            Input::Tick,
            Input::BadFrame,
            Input::PullUp(false),
            Input::Bus(BusEvent::Reset),
            Input::Bus(BusEvent::Configured),
            Input::Bus(BusEvent::Frames(Frames::Running)),
            Input::Report(0, Outcome::Taken { taken_us: 0 }),
        ] {
            assert_eq!(bench.give(input), None);
        }
    }
    assert_eq!(bench.replies(), []);
    let state = bench.state();
    assert!(!state.pull_up);
    assert_eq!((state.session, state.usb), (0, Usb::Detached));
}

#[test]
fn questions_and_a_session_do_not_connect_the_keyboard() {
    let mut bench = Bench::new();
    bench.now = OFF_US;
    for command in [Command::Identify, Command::Status, OPEN, BEAT, keys(A)] {
        assert_eq!(bench.command(1, command), None);
        assert!(!bench.replies().is_empty());
    }
    assert_eq!(bench.command(1, ATTACH), Some(Output::Connect));
}

#[test]
fn attach_is_answered_once_the_pull_up_reads_back() {
    let mut bench = Bench::new();
    bench.now = OFF_US;
    assert_eq!(bench.command(1, OPEN), None);
    assert_eq!(bench.command(2, ATTACH), Some(Output::Connect));
    let done = |command, received_us| Reply::Done {
        command,
        received_us,
    };
    assert_eq!(bench.replies(), [(1, done(CommandKind::Open, OFF_US))]);
    bench.now += MS;
    assert_eq!(bench.give(Input::PullUp(true)), None);
    let answers = bench.answers();
    let [(2, answer)] = answers[..] else {
        panic!("{answers:?}");
    };
    assert_eq!(answer.reply, done(CommandKind::Attach, OFF_US));
    assert!(answer.state.pull_up);
    assert_eq!(answer.state.usb, Usb::Attached);
    assert_eq!(answer.state.session, SESSION);
}

#[test]
fn a_pull_up_that_does_not_go_on_is_a_fault() {
    let mut bench = Bench::new();
    bench.now = OFF_US;
    assert_eq!(bench.command(1, OPEN), None);
    assert_eq!(bench.command(2, ATTACH), Some(Output::Connect));
    bench.answers();
    assert_eq!(bench.give(Input::PullUp(false)), Some(Output::Disconnect));
    assert_eq!(bench.give(Input::PullUp(false)), None);
    let answers = bench.answers();
    let replies: Vec<_> = answers.iter().map(|(n, a)| (*n, a.reply)).collect();
    assert_eq!(
        replies,
        [
            (2, refused(CommandKind::Attach, Reason::Fault)),
            (0, detached(Cause::Fault, Release::NoneHeld, OFF_US)),
        ]
    );
    assert!(answers[1].1.state.faults.contains(Faults::PULL_UP));
    // Until the next start it does not connect again.
    bench.now += OFF_US;
    assert_eq!(bench.command(3, OPEN), None);
    assert_eq!(bench.command(4, ATTACH), None);
    let replies = bench.replies();
    assert_eq!(replies[1], (4, refused(CommandKind::Attach, Reason::Fault)));
}

#[test]
fn attach_waits_until_the_pull_up_was_off_long_enough() {
    let mut bench = Bench::new();
    let attach = |bench: &mut Bench| {
        assert_eq!(bench.command(1, OPEN), None);
        let output = bench.command(2, ATTACH);
        (output, bench.replies()[1..].to_vec())
    };
    let too_soon = (
        None,
        vec![(2, refused(CommandKind::Attach, Reason::TooSoon))],
    );
    // After a start the pull-up may have been on just before.
    bench.now = OFF_US - 1;
    assert_eq!(attach(&mut bench), too_soon);
    bench.now = OFF_US;
    assert_eq!(attach(&mut bench), (Some(Output::Connect), vec![]));
    assert_eq!(bench.give(Input::PullUp(true)), None);
    assert_eq!(bench.command(3, Command::Detach), Some(Output::Disconnect));
    bench.now += 10 * MS;
    assert_eq!(bench.give(Input::PullUp(false)), None);
    let off = bench.now;
    bench.replies();
    // A detach while it is off does not make the time longer.
    bench.now += 10 * MS;
    assert_eq!(bench.command(4, Command::Detach), Some(Output::Disconnect));
    assert_eq!(bench.give(Input::PullUp(false)), None);
    bench.replies();
    bench.now = off + OFF_US - 1;
    assert_eq!(attach(&mut bench), too_soon);
    bench.now = off + OFF_US;
    assert_eq!(attach(&mut bench), (Some(Output::Connect), vec![]));
    // It may have been on for a moment before anybody looked.
    assert_eq!(bench.command(3, Command::Detach), Some(Output::Disconnect));
    assert_eq!(bench.give(Input::PullUp(false)), None);
    let too_late = refused(CommandKind::Attach, Reason::Releasing);
    assert_eq!(bench.replies()[0], (2, too_late));
    bench.now += OFF_US - 1;
    assert_eq!(attach(&mut bench), too_soon);
}

// Attached twice.

#[test]
fn a_second_attach_is_refused_and_changes_nothing() {
    let mut bench = Bench::configured();
    let ticket = bench.keys(3, 100, A);
    bench.taken(ticket);
    bench.replies();
    let before = bench.state();
    assert_eq!(bench.command(4, ATTACH), None);
    assert_eq!(bench.command(5, OPEN), None);
    let replies = bench.replies();
    assert_eq!(
        replies,
        [
            (4, refused(CommandKind::Attach, Reason::Attached)),
            (5, refused(CommandKind::Open, Reason::Attached)),
        ]
    );
    assert_eq!(bench.state(), before);
    // The keyboard still works, and its keys are still known.
    let ticket = bench.keys(6, 100, A);
    bench.taken(ticket);
    assert_eq!(bench.command(7, ATTACH), None);
    release_of(bench.command(8, Command::Detach));
}

#[test]
fn a_session_can_be_opened_again_until_the_keyboard_is_connected() {
    let other = SESSION ^ 1;
    let mut bench = Bench::new();
    bench.now = OFF_US;
    assert_eq!(bench.command(1, OPEN), None);
    assert_eq!(bench.command(2, Command::Open { session: other }), None);
    assert_eq!(bench.state().session, other);
    assert_eq!(bench.command(3, ATTACH), None);
    let replies = bench.replies();
    assert!(matches!(replies[1], (2, Reply::Done { .. })), "{replies:?}");
    assert_eq!(
        replies[2],
        (3, refused(CommandKind::Attach, Reason::OtherSession))
    );
    let attach = Command::Attach { session: other };
    assert_eq!(bench.command(4, attach), Some(Output::Connect));
}

// A lapse.

#[test]
fn a_lapse_releases_the_keys_before_the_pull_up_goes_off() {
    let mut bench = Bench::configured();
    let pressed = bench.keys(3, 100, A);
    bench.taken(pressed);
    bench.replies();
    let alive = bench.now;
    let release = release_of(bench.wait(2 * LAPSE_US));
    assert_eq!(bench.now, alive + LAPSE_US);
    assert_eq!(bench.state().session, 0);
    // The word on the report from before does not count for this one.
    assert_eq!(bench.taken(pressed), None);
    assert_eq!(bench.wait(100 * MS), None);
    assert_eq!(bench.replies(), []);
    assert_eq!(bench.taken(release), Some(Output::Disconnect));
    assert_eq!(bench.replies(), []);
    assert_eq!(bench.give(Input::PullUp(false)), None);
    let answers = bench.answers();
    let [(0, answer)] = answers[..] else {
        panic!("{answers:?}");
    };
    assert_eq!(
        answer.reply,
        detached(Cause::Lapse, Release::Confirmed, alive + LAPSE_US)
    );
    assert!(!answer.state.pull_up);
    assert_eq!(answer.state.usb, Usb::Detached);
    assert_eq!(answer.state.frames, Frames::Stopped);
}

#[test]
fn only_an_accepted_command_of_the_session_is_a_sign_of_life() {
    let other = Command::Beat {
        session: SESSION ^ 1,
    };
    let bad = keys(KeyReport {
        modifiers: 0,
        keys: [1, 0, 0, 0, 0, 0],
    });
    for command in [Command::Status, Command::Identify, OPEN, ATTACH, other, bad] {
        let mut bench = Bench::configured();
        let alive = bench.now;
        bench.now += LAPSE_US - 1;
        assert_eq!(bench.command(3, command), None);
        assert_eq!(bench.give(Input::BadFrame), None);
        bench.now = alive + LAPSE_US;
        let output = bench.give(Input::Tick);
        assert_eq!(output, Some(Output::Disconnect), "{command:?}");
    }
    for command in [BEAT, keys(A)] {
        let mut bench = Bench::configured();
        let alive = bench.now;
        bench.now += LAPSE_US - 1;
        bench.command(3, command);
        bench.now = alive + LAPSE_US;
        bench.give(Input::Tick);
        assert_eq!(bench.state().session, SESSION, "{command:?}");
    }
    // One that comes while a report waits is refused.
    let mut bench = Bench::configured();
    let alive = bench.now;
    bench.keys(3, 5_000, A);
    bench.now += LAPSE_US - 1;
    assert_eq!(bench.command(4, keys(A)), None);
    bench.now = alive + LAPSE_US;
    assert_eq!(bench.give(Input::Tick), None);
    assert_eq!(bench.state().session, 0);
    // So are they before the keyboard is connected, and so is `attach`.
    let mut bench = Bench::new();
    bench.now = OFF_US;
    for command in [OPEN, BEAT, OPEN] {
        assert_eq!(bench.command(1, command), None);
        bench.now += LAPSE_US - 1;
    }
    assert_eq!(bench.command(3, ATTACH), Some(Output::Connect));
    assert_eq!(bench.give(Input::PullUp(true)), None);
    bench.now += LAPSE_US - 1;
    assert_eq!(bench.give(Input::Tick), None);
    bench.now += 1;
    assert_eq!(bench.give(Input::Tick), Some(Output::Disconnect));
}

#[test]
fn a_command_that_comes_with_the_lapse_is_too_late() {
    let mut bench = Bench::configured();
    bench.now += LAPSE_US;
    assert_eq!(bench.command(3, BEAT), Some(Output::Disconnect));
    assert_eq!(
        bench.replies(),
        [(3, refused(CommandKind::Beat, Reason::Releasing))]
    );
}

#[test]
fn two_beats_can_go_missing_and_three_cannot() {
    for (missing, output) in [(2, None), (3, Some(Output::Disconnect))] {
        let mut bench = Bench::configured();
        bench.now += (missing + 1) * BEAT_US;
        assert_eq!(bench.command(3, BEAT), output, "{missing}");
    }
}

#[test]
fn a_session_without_a_keyboard_lapses_without_a_word() {
    let mut bench = Bench::new();
    assert_eq!(bench.command(1, OPEN), None);
    assert_eq!(bench.wait(LAPSE_US), None);
    assert_eq!(bench.command(2, ATTACH), None);
    assert_eq!(
        bench.replies()[1..],
        [(2, refused(CommandKind::Attach, Reason::NoSession))]
    );
}

// A report that is not taken.

#[test]
fn a_report_that_is_not_taken_in_time_is_said_to_be_so() {
    let mut bench = Bench::configured();
    // A report before it, whose word comes again.
    let before = bench.keys(3, 100, A);
    bench.taken(before);
    bench.replies();
    let ticket = bench.keys(4, 100, KeyReport::NONE);
    let sent = bench.now;
    assert_eq!(bench.taken(before), None);
    assert_eq!(bench.replies().len(), 1);
    assert!(bench.state().waiting);
    assert_eq!(bench.wait(200 * MS), Some(Output::TakeBack { ticket }));
    assert_eq!(bench.now, sent + 100 * MS);
    assert_eq!(bench.wait(10 * MS), None);
    assert_eq!(bench.replies(), []);
    assert_eq!(bench.give(Input::Report(ticket, Outcome::Returned)), None);
    let not_asked = Reply::NotTaken {
        why: Why::NotAsked,
        usb: Usb::Configured,
    };
    assert_eq!(bench.replies(), [(4, not_asked)]);
    assert!(!bench.state().waiting);
    // The next report goes out in the same data packet, so its word is good.
    let ticket = bench.keys(5, 100, KeyReport::NONE);
    bench.replies();
    bench.taken(ticket);
    let taken_us = bench.now;
    assert_eq!(bench.replies(), [(5, Reply::Taken { taken_us })]);
}

#[test]
fn the_board_gets_the_time_that_the_host_gives() {
    for within_ms in [0, 1, u16::MAX] {
        let mut bench = Bench::configured();
        let ticket = bench.keys(3, within_ms, A);
        let limit = bench.now + u64::from(within_ms) * MS;
        while bench.now < limit {
            assert_eq!(bench.command(4, BEAT), None, "{within_ms}");
            bench.replies();
            bench.now += MS;
        }
        let output = bench.give(Input::Tick);
        assert_eq!(output, Some(Output::TakeBack { ticket }), "{within_ms}");
    }
}

#[test]
fn a_report_that_was_taken_at_the_last_look_is_taken() {
    let mut bench = Bench::configured();
    let ticket = bench.keys(3, 100, A);
    bench.replies();
    assert_eq!(bench.wait(100 * MS), Some(Output::TakeBack { ticket }));
    // The time is that at which the board took it, not that of the word.
    let taken_us = bench.now - 1;
    let taken = Outcome::Taken { taken_us };
    assert_eq!(bench.give(Input::Report(ticket, taken)), None);
    assert_eq!(bench.replies(), [(3, Reply::Taken { taken_us })]);
}

#[test]
fn a_word_that_comes_with_the_limit_leaves_nothing_to_take_back() {
    for input in [
        Input::Report(1, Outcome::Taken { taken_us: 0 }),
        Input::Bus(BusEvent::Reset),
    ] {
        let mut bench = Bench::configured();
        assert_eq!(bench.keys(3, 100, A), 1);
        bench.replies();
        bench.now += 100 * MS;
        assert_eq!(bench.give(input), None);
        assert_eq!(bench.replies().len(), 1);
    }
}

#[test]
fn a_release_that_is_not_taken_turns_the_pull_up_off_all_the_same() {
    let mut bench = Bench::configured();
    let pressed = bench.keys(3, 100, A);
    bench.taken(pressed);
    bench.replies();
    let asked = bench.now;
    release_of(bench.command(4, Command::Detach));
    // The word on the press does not count for the release.
    assert_eq!(bench.taken(pressed), None);
    assert_eq!(bench.wait(2 * RELEASE_US), Some(Output::Disconnect));
    assert_eq!(bench.now, asked + RELEASE_US);
    assert_eq!(bench.give(Input::PullUp(false)), None);
    let reply = detached(Cause::Asked, Release::NotConfirmed, asked);
    assert_eq!(bench.replies(), [(4, reply)]);
}

#[test]
fn a_disturbance_leaves_open_whether_the_report_was_taken() {
    for (input, why, usb) in [
        (Input::Bus(BusEvent::Reset), Why::BusReset, Usb::Reset),
        (
            Input::Bus(BusEvent::Configured),
            Why::Reconfigured,
            Usb::Configured,
        ),
        (
            Input::Bus(BusEvent::Deconfigured),
            Why::Reconfigured,
            Usb::Reset,
        ),
    ] {
        let mut bench = Bench::configured();
        assert_eq!(bench.keys(3, 100, A), 1);
        bench.replies();
        assert_eq!(bench.give(input), None);
        assert_eq!(bench.replies(), [(3, Reply::NotTaken { why, usb })]);
        // What the emptied buffer looks like does not count any more.
        assert_eq!(bench.taken(1), None);
        assert_eq!(bench.replies(), []);
        assert_eq!(bench.state().usb, usb);
    }
}

#[test]
fn a_bus_that_does_not_run_is_not_a_board_that_does_not_ask() {
    let frames = |frames| Input::Bus(BusEvent::Frames(frames));
    for (before, after) in [
        (None, vec![Frames::Stopped]),
        (None, vec![Frames::Suspended]),
        // Also when it runs again before the limit.
        (None, vec![Frames::Suspended, Frames::Running]),
        (Some(Frames::Stopped), vec![Frames::Running]),
    ] {
        let mut bench = Bench::configured();
        if let Some(before) = before {
            assert_eq!(bench.give(frames(before)), None);
        }
        let ticket = bench.keys(3, 100, A);
        bench.replies();
        for &after in &after {
            assert_eq!(bench.give(frames(after)), None);
        }
        assert_eq!(bench.wait(100 * MS), Some(Output::TakeBack { ticket }));
        assert_eq!(bench.give(Input::Report(ticket, Outcome::Returned)), None);
        let stopped = Reply::NotTaken {
            why: Why::BusStopped,
            usb: Usb::Configured,
        };
        assert_eq!(bench.replies(), [(3, stopped)]);
        assert_eq!(Some(&bench.state().frames), after.last());
    }
}

#[test]
fn a_report_without_its_acknowledgment_leaves_the_next_one_open_too() {
    let mut bench = Bench::configured();
    let open = |why| Reply::NotTaken {
        why,
        usb: Usb::Configured,
    };
    let lost = bench.keys(3, 100, A);
    bench.replies();
    assert_eq!(
        bench.give(Input::Report(lost, Outcome::Unacknowledged)),
        None
    );
    assert_eq!(bench.replies(), [(3, open(Why::Unacknowledged))]);
    // One that never went out changes nothing.
    let returned = bench.keys(4, 100, KeyReport::NONE);
    bench.replies();
    assert_eq!(bench.give(Input::Report(returned, Outcome::Returned)), None);
    assert_eq!(bench.replies(), [(4, open(Why::NotAsked))]);
    // The board may have dropped the first one that it acknowledges.
    let dropped = bench.keys(5, 100, KeyReport::NONE);
    bench.replies();
    assert_eq!(bench.taken(dropped), None);
    assert_eq!(bench.replies(), [(5, open(Why::Unacknowledged))]);
    // So the keys may still be held, and the next word is good again.
    let release = release_of(bench.command(6, Command::Detach));
    assert_eq!(bench.taken(release), Some(Output::Disconnect));
    assert_eq!(bench.give(Input::PullUp(false)), None);
    let reply = detached(Cause::Asked, Release::Confirmed, bench.now);
    assert_eq!(bench.replies(), [(6, reply)]);
}

#[test]
fn a_release_that_may_be_a_repetition_is_not_confirmed() {
    // The board counts from the start again only after these.
    for (between, release) in [
        (&[][..], Release::NotConfirmed),
        (&[BusEvent::Configured], Release::Confirmed),
        (
            &[BusEvent::Deconfigured, BusEvent::Configured],
            Release::Confirmed,
        ),
    ] {
        let mut bench = Bench::configured();
        assert_eq!(bench.keys(3, 100, A), 1);
        assert_eq!(bench.give(Input::Report(1, Outcome::Unacknowledged)), None);
        for &event in between {
            assert_eq!(bench.give(Input::Bus(event)), None);
        }
        bench.replies();
        let ticket = release_of(bench.command(5, Command::Detach));
        assert_eq!(bench.taken(ticket), Some(Output::Disconnect));
        assert_eq!(bench.give(Input::PullUp(false)), None);
        let reply = detached(Cause::Asked, release, bench.now);
        assert_eq!(bench.replies(), [(5, reply)], "{between:?}");
    }
}

// The limits.

#[test]
fn what_a_limit_asks_for_is_kept_whatever_comes_with_it() {
    for input in [
        Input::Tick,
        Input::BadFrame,
        Input::PullUp(true),
        Input::Bus(BusEvent::Frames(Frames::Running)),
        Input::Fault(Faults::NONE),
        Input::Command(4, Command::Status),
        Input::Command(4, BEAT),
        Input::Command(4, Command::Detach),
    ] {
        // The report without keys after a lapse.
        let mut bench = Bench::configured();
        let pressed = bench.keys(3, 100, A);
        bench.taken(pressed);
        bench.now += LAPSE_US;
        release_of(bench.give(input));
        // The way back of a report whose time is over.
        let mut bench = Bench::configured();
        let ticket = bench.keys(3, 100, A);
        bench.now += 100 * MS;
        let output = bench.give(input);
        assert_eq!(output, Some(Output::TakeBack { ticket }), "{input:?}");
    }
}

// After a reset.

#[test]
fn a_command_from_before_a_reset_is_refused() {
    // The watchdog, which leaves the number of starts, and a loss of power,
    // after which it is one again.
    for (starts, reset) in [(2, Reset::Watchdog), (1, Reset::PowerOn)] {
        // The session before the reset.
        assert_eq!(Bench::configured().state().session, SESSION);
        let mut bench = Bench::started(starts, reset);
        bench.now = OFF_US;
        for (sequence, command) in [(3, ATTACH), (4, keys(A)), (5, BEAT)] {
            assert_eq!(bench.command(sequence, command), None);
            let answers = bench.answers();
            let [(of, answer)] = answers[..] else {
                panic!("{answers:?}");
            };
            assert_eq!(of, sequence);
            assert_eq!(
                answer.reply,
                refused(command.kind(), Reason::NoSession),
                "{starts}"
            );
            assert!(!answer.state.pull_up);
            assert_eq!((answer.state.starts, answer.state.reset), (starts, reset));
        }
        // Nor in a new session, which has another number.
        let session = SESSION ^ 0x8000_0000;
        assert_eq!(bench.command(6, Command::Open { session }), None);
        for (sequence, command) in [(7, ATTACH), (8, keys(A)), (9, BEAT)] {
            assert_eq!(bench.command(sequence, command), None);
        }
        let replies = bench.replies();
        assert!(
            replies[1..].iter().all(|(_, reply)| matches!(
                reply,
                Reply::Refused {
                    reason: Reason::OtherSession,
                    ..
                }
            )),
            "{replies:?}"
        );
    }
}

// Disconnecting.

#[test]
fn detach_is_answered_whatever_the_state() {
    // Without a session, in one, and with the keyboard not configured yet.
    let mut bench = Bench::new();
    bench.now = OFF_US;
    let disconnects = |bench: &mut Bench, sequence, on: bool| {
        assert_eq!(bench.state().pull_up, on);
        let output = bench.command(sequence, Command::Detach);
        assert_eq!(output, Some(Output::Disconnect));
        bench.replies();
        assert_eq!(bench.give(Input::PullUp(false)), None);
        let reply = detached(Cause::Asked, Release::NoneHeld, bench.now);
        assert_eq!(bench.replies(), [(sequence, reply)]);
        assert_eq!(bench.state().session, 0);
    };
    disconnects(&mut bench, 1, false);
    assert_eq!(bench.command(2, OPEN), None);
    disconnects(&mut bench, 3, false);
    assert_eq!(bench.command(4, OPEN), None);
    assert_eq!(bench.command(5, ATTACH), Some(Output::Connect));
    assert_eq!(bench.give(Input::PullUp(true)), None);
    disconnects(&mut bench, 6, true);
}

#[test]
fn keys_that_were_released_are_not_released_again() {
    let mut bench = Bench::configured();
    for (sequence, report) in [(3, A), (4, KeyReport::NONE)] {
        let ticket = bench.keys(sequence, 100, report);
        bench.taken(ticket);
    }
    bench.replies();
    assert_eq!(bench.command(5, Command::Detach), Some(Output::Disconnect));
    assert_eq!(bench.give(Input::PullUp(false)), None);
    let reply = detached(Cause::Asked, Release::NoneHeld, bench.now);
    assert_eq!(bench.replies(), [(5, reply)]);
}

#[test]
fn a_report_that_waits_goes_before_the_release() {
    let mut bench = Bench::configured();
    let pressed = bench.keys(3, 100, A);
    bench.replies();
    let asked = bench.now;
    assert_eq!(bench.command(4, Command::Detach), None);
    assert_eq!(bench.wait(10 * MS), None);
    let release = release_of(bench.taken(pressed));
    assert_ne!(release, pressed);
    assert_eq!(bench.taken(release), Some(Output::Disconnect));
    assert_eq!(bench.give(Input::PullUp(false)), None);
    // No word of its own on the report that waited.
    let reply = detached(Cause::Asked, Release::Confirmed, asked);
    assert_eq!(bench.replies(), [(4, reply)]);
}

#[test]
fn a_report_without_keys_that_waits_is_waited_for_as_well() {
    let mut bench = Bench::configured();
    let empty = bench.keys(3, 100, KeyReport::NONE);
    bench.replies();
    let asked = bench.now;
    assert_eq!(bench.command(4, Command::Detach), None);
    let release = release_of(bench.taken(empty));
    assert_eq!(bench.taken(release), Some(Output::Disconnect));
    assert_eq!(bench.give(Input::PullUp(false)), None);
    let reply = detached(Cause::Asked, Release::Confirmed, asked);
    assert_eq!(bench.replies(), [(4, reply)]);
    // A fault does not wait, and nobody knows what became of the report.
    let mut bench = Bench::configured();
    bench.keys(3, 100, KeyReport::NONE);
    bench.replies();
    let fault = Input::Fault(Faults::CONTROLLER);
    assert_eq!(bench.give(fault), Some(Output::Disconnect));
    assert_eq!(bench.give(Input::PullUp(false)), None);
    let reply = detached(Cause::Fault, Release::NotConfirmed, bench.now);
    assert_eq!(bench.replies()[1..], [(0, reply)]);
}

#[test]
fn a_report_that_waits_gets_no_word_while_the_keyboard_is_disconnected() {
    for input in [
        Input::Bus(BusEvent::Reset),
        Input::Bus(BusEvent::Configured),
        Input::Bus(BusEvent::Deconfigured),
        Input::Fault(Faults::CONTROLLER),
        Input::PullUp(false),
    ] {
        let mut bench = Bench::configured();
        assert_eq!(bench.keys(3, 100, A), 1);
        bench.replies();
        assert_eq!(bench.command(4, Command::Detach), None);
        assert_eq!(bench.give(input), Some(Output::Disconnect), "{input:?}");
        assert_eq!(bench.give(Input::PullUp(false)), None);
        let reply = detached(Cause::Asked, Release::NotConfirmed, bench.now);
        assert_eq!(bench.replies(), [(4, reply)], "{input:?}");
    }
}

#[test]
fn a_report_that_is_being_taken_back_does_not_stop_the_release() {
    let mut bench = Bench::configured();
    let ticket = bench.keys(3, 100, A);
    bench.replies();
    assert_eq!(bench.wait(100 * MS), Some(Output::TakeBack { ticket }));
    assert_eq!(bench.command(4, Command::Detach), None);
    release_of(bench.give(Input::Report(ticket, Outcome::Returned)));
    assert_eq!(bench.replies(), []);
}

#[test]
fn a_disturbed_release_is_not_confirmed() {
    for input in [
        Input::Bus(BusEvent::Reset),
        Input::Bus(BusEvent::Configured),
        Input::Bus(BusEvent::Deconfigured),
        Input::Fault(Faults::CONTROLLER),
    ] {
        let mut bench = Bench::configured();
        let pressed = bench.keys(3, 100, A);
        bench.taken(pressed);
        bench.replies();
        assert_eq!(release_of(bench.command(4, Command::Detach)), 2);
        assert_eq!(bench.give(input), Some(Output::Disconnect), "{input:?}");
        assert_eq!(bench.give(Input::PullUp(false)), None);
        let reply = detached(Cause::Asked, Release::NotConfirmed, bench.now);
        assert_eq!(bench.replies(), [(4, reply)]);
    }
}

#[test]
fn keys_that_cannot_be_released_are_not_said_to_be() {
    let mut bench = Bench::configured();
    let pressed = bench.keys(3, 100, A);
    bench.taken(pressed);
    assert_eq!(bench.give(Input::Bus(BusEvent::Reset)), None);
    bench.replies();
    assert_eq!(bench.command(4, Command::Detach), Some(Output::Disconnect));
    assert_eq!(bench.give(Input::PullUp(false)), None);
    let reply = detached(Cause::Asked, Release::NotConfirmed, bench.now);
    assert_eq!(bench.replies(), [(4, reply)]);
}

#[test]
fn a_halt_stops_the_reports_until_it_ends() {
    // It comes as the loss of the configuration, and its end as a new one.
    for ended in [false, true] {
        let mut bench = Bench::configured();
        let pressed = bench.keys(3, 100, A);
        bench.taken(pressed);
        assert_eq!(bench.give(Input::Bus(BusEvent::Deconfigured)), None);
        bench.replies();
        assert_eq!(bench.command(4, keys(KeyReport::NONE)), None);
        let not_configured = refused(CommandKind::Keys, Reason::NotConfigured);
        assert_eq!(bench.replies(), [(4, not_configured)]);
        if ended {
            assert_eq!(bench.give(Input::Bus(BusEvent::Configured)), None);
        }
        let output = bench.command(5, Command::Detach);
        let release = if ended {
            let release = release_of(output);
            assert_eq!(bench.taken(release), Some(Output::Disconnect));
            Release::Confirmed
        } else {
            assert_eq!(output, Some(Output::Disconnect));
            Release::NotConfirmed
        };
        assert_eq!(bench.give(Input::PullUp(false)), None);
        let reply = detached(Cause::Asked, release, bench.now);
        assert_eq!(bench.replies(), [(5, reply)]);
    }
}

#[test]
fn a_detach_during_a_release_changes_only_its_answer() {
    let mut bench = Bench::configured();
    let pressed = bench.keys(3, 100, A);
    bench.taken(pressed);
    bench.replies();
    // The time is that at which the injector saw it.
    bench.now += LAPSE_US + MS;
    let lapse = bench.now;
    let release = release_of(bench.give(Input::Tick));
    for (sequence, command) in [(4, BEAT), (5, OPEN), (6, ATTACH), (7, keys(A))] {
        assert_eq!(bench.command(sequence, command), None);
        let releasing = refused(command.kind(), Reason::Releasing);
        assert_eq!(bench.replies(), [(sequence, releasing)]);
    }
    assert_eq!(bench.command(8, Command::Detach), None);
    assert_eq!(bench.command(9, Command::Detach), None);
    bench.now += MS;
    assert_eq!(bench.taken(release), Some(Output::Disconnect));
    assert_eq!(bench.command(10, Command::Detach), None);
    assert_eq!(bench.give(Input::PullUp(false)), None);
    let reply = detached(Cause::Lapse, Release::Confirmed, lapse);
    assert_eq!(bench.replies(), [(10, reply)]);
}

#[test]
fn of_two_detaches_the_last_one_is_answered_and_the_first_one_sets_the_limit() {
    let mut bench = Bench::configured();
    let pressed = bench.keys(3, 100, A);
    bench.taken(pressed);
    bench.replies();
    let first = bench.now;
    release_of(bench.command(4, Command::Detach));
    assert_eq!(bench.wait(100 * MS), None);
    let second = bench.now;
    assert_eq!(bench.command(5, Command::Detach), None);
    assert_eq!(bench.wait(RELEASE_US), Some(Output::Disconnect));
    assert_eq!(bench.now, first + RELEASE_US);
    assert_eq!(bench.give(Input::PullUp(false)), None);
    let reply = detached(Cause::Asked, Release::NotConfirmed, second);
    assert_eq!(bench.replies(), [(5, reply)]);
    // Also when it comes before the pull-up was read back.
    let mut bench = Bench::configured();
    assert_eq!(bench.command(3, Command::Detach), Some(Output::Disconnect));
    bench.now += MS;
    assert_eq!(bench.command(4, Command::Detach), None);
    assert_eq!(bench.give(Input::PullUp(false)), None);
    let reply = detached(Cause::Asked, Release::NoneHeld, bench.now);
    assert_eq!(bench.replies(), [(4, reply)]);
}

#[test]
fn what_the_bus_does_while_the_pull_up_goes_off_counts_for_nothing() {
    // Without a connection, so that the pull-up was off all the time.
    let mut bench = Bench::new();
    bench.now = OFF_US;
    assert_eq!(bench.command(1, OPEN), None);
    assert_eq!(bench.command(2, Command::Detach), Some(Output::Disconnect));
    assert_eq!(bench.give(Input::Bus(BusEvent::Reset)), None);
    assert_eq!(bench.state().usb, Usb::Detached);
    assert_eq!(bench.give(Input::PullUp(false)), None);
    assert_eq!(bench.command(3, OPEN), None);
    assert_eq!(bench.command(4, ATTACH), Some(Output::Connect));
}

#[test]
fn a_detach_again_says_what_became_of_the_keys() {
    let mut bench = Bench::configured();
    let detach = |bench: &mut Bench| {
        assert_eq!(bench.command(9, Command::Detach), Some(Output::Disconnect));
        assert_eq!(bench.give(Input::PullUp(false)), None);
        bench.replies().pop().unwrap().1
    };
    let pressed = bench.keys(3, 100, A);
    bench.taken(pressed);
    assert_eq!(bench.give(Input::Bus(BusEvent::Reset)), None);
    let not_confirmed = |now| detached(Cause::Asked, Release::NotConfirmed, now);
    assert_eq!(detach(&mut bench), not_confirmed(bench.now));
    // The first answer may not have arrived.
    bench.now += OFF_US;
    assert_eq!(detach(&mut bench), not_confirmed(bench.now));
    assert_eq!(bench.command(4, OPEN), None);
    assert_eq!(detach(&mut bench), not_confirmed(bench.now));
    // Another connection begins without keys.
    assert_eq!(bench.command(4, OPEN), None);
    assert_eq!(bench.command(5, ATTACH), Some(Output::Connect));
    assert_eq!(bench.give(Input::PullUp(true)), None);
    let none_held = detached(Cause::Asked, Release::NoneHeld, bench.now);
    assert_eq!(detach(&mut bench), none_held);
}

#[test]
fn a_fault_says_what_became_of_the_keys_before_it() {
    // The keys of the connection before, whose release was not confirmed.
    let lost = || {
        let mut bench = Bench::configured();
        let pressed = bench.keys(3, 100, A);
        bench.taken(pressed);
        assert_eq!(bench.give(Input::Bus(BusEvent::Reset)), None);
        assert_eq!(bench.command(4, Command::Detach), Some(Output::Disconnect));
        assert_eq!(bench.give(Input::PullUp(false)), None);
        bench.replies();
        bench.now += OFF_US;
        bench
    };
    let mut bench = lost();
    assert_eq!(bench.give(Input::PullUp(true)), Some(Output::Disconnect));
    assert_eq!(bench.give(Input::PullUp(false)), None);
    let reply = detached(Cause::Fault, Release::NotConfirmed, bench.now);
    assert_eq!(bench.replies(), [(0, reply)]);
    // Another connection begins without keys.
    let mut bench = lost();
    assert_eq!(bench.command(5, OPEN), None);
    assert_eq!(bench.command(6, ATTACH), Some(Output::Connect));
    assert_eq!(bench.give(Input::PullUp(true)), None);
    bench.replies();
    let fault = Input::Fault(Faults::CONTROLLER);
    assert_eq!(bench.give(fault), Some(Output::Disconnect));
    assert_eq!(bench.give(Input::PullUp(false)), None);
    let reply = detached(Cause::Fault, Release::NoneHeld, bench.now);
    assert_eq!(bench.replies(), [(0, reply)]);
}

#[test]
fn a_pull_up_that_is_on_after_the_start_is_not_said_to_be_off() {
    let start = Start {
        pull_up: true,
        ..start(2, Reset::Watchdog)
    };
    for on in [false, true] {
        let mut injector = Injector::new(start);
        let (_, started) = injector.next_answer().unwrap();
        assert_eq!(started.reply, Reply::Started);
        assert!(started.state.pull_up);
        assert_eq!(started.state.faults, Faults::PULL_UP);
        // It goes off before anything else.
        let open = Input::Command(1, OPEN);
        assert_eq!(injector.handle(0, open), Some(Output::Disconnect));
        let (_, answer) = injector.next_answer().unwrap();
        assert_eq!(answer.reply, refused(CommandKind::Open, Reason::Releasing));
        assert!(answer.state.pull_up);
        let output = on.then_some(Output::Restart);
        assert_eq!(injector.handle(0, Input::PullUp(on)), output);
        let end = (0, detached(Cause::Fault, Release::NoneHeld, 0));
        let answer = injector.next_answer();
        assert_eq!(
            answer.map(|(sequence, answer)| (sequence, answer.reply)),
            (!on).then_some(end)
        );
    }
}

#[test]
fn a_pull_up_that_stays_on_restarts_the_chip() {
    let mut bench = Bench::configured();
    assert_eq!(bench.command(3, Command::Detach), Some(Output::Disconnect));
    assert_eq!(bench.give(Input::PullUp(true)), Some(Output::Restart));
    assert_eq!(bench.wait(MS), Some(Output::Restart));
    assert_eq!(bench.command(4, Command::Detach), Some(Output::Restart));
    // It does not say that the keyboard is disconnected.
    assert_eq!(bench.replies(), []);
    // Nothing else leads away from it.
    for (sequence, command) in [(5, OPEN), (6, ATTACH), (7, keys(A)), (8, BEAT)] {
        assert_eq!(bench.command(sequence, command), Some(Output::Restart));
        let releasing = refused(command.kind(), Reason::Releasing);
        assert_eq!(bench.replies(), [(sequence, releasing)]);
    }
}

#[test]
fn a_reading_from_before_the_lapse_is_no_answer_to_it() {
    for on in [true, false] {
        let mut bench = Bench::configured();
        bench.now += LAPSE_US;
        assert_eq!(bench.give(Input::PullUp(on)), Some(Output::Disconnect));
        assert_eq!(bench.replies(), []);
        assert_eq!(bench.give(Input::PullUp(false)), None);
        assert_eq!(bench.replies().len(), 1);
    }
}

// Faults.

#[test]
fn a_fault_turns_the_pull_up_off_at_once() {
    let mut bench = Bench::configured();
    bench.keys(3, 100, A);
    bench.replies();
    assert_eq!(bench.give(Input::Fault(Faults::NONE)), None);
    bench.now += MS;
    let output = bench.give(Input::Fault(Faults::CONTROLLER));
    assert_eq!(output, Some(Output::Disconnect));
    assert_eq!(bench.give(Input::PullUp(false)), None);
    let not_taken = Reply::NotTaken {
        why: Why::ControllerFault,
        usb: Usb::Configured,
    };
    assert_eq!(
        bench.replies(),
        [
            (3, not_taken),
            (0, detached(Cause::Fault, Release::NotConfirmed, bench.now))
        ]
    );
    assert_eq!(bench.state().faults, Faults::CONTROLLER);
    // Another one does not take its place.
    assert_eq!(bench.give(Input::Fault(Faults::LINE_STATE)), None);
    let both = Faults::CONTROLLER.with(Faults::LINE_STATE);
    assert_eq!(bench.state().faults, both);
}

#[test]
fn a_detach_after_a_fault_does_not_change_its_time() {
    let mut bench = Bench::configured();
    let fault = bench.now;
    let output = bench.give(Input::Fault(Faults::CONTROLLER));
    assert_eq!(output, Some(Output::Disconnect));
    bench.now += MS;
    assert_eq!(bench.command(3, Command::Detach), None);
    assert_eq!(bench.give(Input::PullUp(false)), None);
    let reply = detached(Cause::Fault, Release::NoneHeld, fault);
    assert_eq!(bench.replies(), [(3, reply)]);
}

#[test]
fn a_pull_up_that_changes_by_itself_is_a_fault() {
    // On without a command.
    let mut bench = Bench::new();
    assert_eq!(bench.give(Input::PullUp(true)), Some(Output::Disconnect));
    bench.now = 300 * MS;
    assert_eq!(bench.give(Input::PullUp(false)), None);
    assert_eq!(
        bench.replies(),
        [(0, detached(Cause::Fault, Release::NoneHeld, 0))]
    );
    assert_eq!(bench.state().faults, Faults::PULL_UP);
    // Also in a session, and its host may go on with the beat.
    let mut bench = Bench::new();
    assert_eq!(bench.command(1, OPEN), None);
    assert_eq!(bench.give(Input::PullUp(true)), Some(Output::Disconnect));
    // Also together with another fault.
    let both = Faults::PULL_UP.with(Faults::CONTROLLER);
    let mut bench = Bench::new();
    assert_eq!(bench.give(Input::Fault(both)), Some(Output::Disconnect));
    // Off while the keyboard is connected.
    let mut bench = Bench::configured();
    assert_eq!(bench.give(Input::PullUp(false)), Some(Output::Disconnect));
    assert_eq!(bench.state().faults, Faults::PULL_UP);
}

#[test]
fn a_pull_up_that_reads_back_as_it_was_set_is_no_fault() {
    let mut bench = Bench::new();
    bench.now = OFF_US;
    let looks = |bench: &mut Bench, on| {
        assert_eq!(bench.give(Input::PullUp(on)), None);
        assert_eq!(bench.state().faults, Faults::NONE);
        assert_eq!(bench.state().pull_up, on);
    };
    looks(&mut bench, false);
    assert_eq!(bench.command(1, OPEN), None);
    looks(&mut bench, false);
    assert_eq!(bench.state().session, SESSION);
    let mut bench = Bench::configured();
    looks(&mut bench, true);
    let pressed = bench.keys(3, 100, A);
    bench.taken(pressed);
    let release = release_of(bench.command(4, Command::Detach));
    looks(&mut bench, true);
    assert_eq!(bench.taken(release), Some(Output::Disconnect));
}

#[test]
fn a_fault_from_before_attach_refuses_it() {
    for fault in [
        Faults::LINE_STATE,
        Faults::WATCHDOG_SCOPE,
        Faults::WATCHDOG_PAUSE,
    ] {
        let mut bench = Bench::new();
        assert_eq!(bench.give(Input::Fault(fault)), None);
        assert_eq!(bench.give(Input::Fault(Faults::NONE)), None);
        // Waiting would not help, so it comes before `too-soon`.
        for now in [0, OFF_US] {
            bench.now = now;
            assert_eq!(bench.command(1, OPEN), None);
            assert_eq!(bench.command(2, ATTACH), None);
            assert_eq!(
                bench.replies()[1],
                (2, refused(CommandKind::Attach, Reason::Fault))
            );
        }
        assert_eq!(bench.state().faults, fault);
    }
}

// Refusals.

#[test]
fn keys_need_a_keyboard_that_is_configured_and_free() {
    let mut bench = Bench::new();
    bench.now = OFF_US;
    let refusal = |bench: &mut Bench, command: Command| {
        assert_eq!(bench.command(1, command), None);
        let replies = bench.replies();
        let [(1, Reply::Refused { reason, .. })] = replies[..] else {
            panic!("{replies:?}");
        };
        reason
    };
    assert_eq!(refusal(&mut bench, keys(A)), Reason::NoSession);
    assert_eq!(
        refusal(&mut bench, Command::Open { session: 0 }),
        Reason::BadSession
    );
    assert_eq!(bench.command(1, OPEN), None);
    bench.replies();
    assert_eq!(refusal(&mut bench, keys(A)), Reason::Detached);
    assert_eq!(bench.command(1, ATTACH), Some(Output::Connect));
    assert_eq!(bench.give(Input::PullUp(true)), None);
    bench.replies();
    // The configuration of a keyboard that was connected before does not count.
    for event in [BusEvent::Deconfigured, BusEvent::Configured] {
        assert_eq!(bench.give(Input::Bus(event)), None);
        assert_eq!(refusal(&mut bench, keys(A)), Reason::NotConfigured);
    }
    assert_eq!(bench.give(Input::Bus(BusEvent::Reset)), None);
    assert_eq!(refusal(&mut bench, keys(A)), Reason::NotConfigured);
    assert_eq!(bench.give(Input::Bus(BusEvent::Configured)), None);
    let twice = KeyReport {
        modifiers: 0,
        keys: [4, 4, 0, 0, 0, 0],
    };
    assert_eq!(refusal(&mut bench, keys(twice)), Reason::BadKeys);
    bench.keys(2, 100, A);
    bench.replies();
    assert_eq!(refusal(&mut bench, keys(A)), Reason::Busy);
    // Its answer is long, and would hold up the word on the report.
    assert_eq!(refusal(&mut bench, Command::Identify), Reason::Busy);
}

// What the host is told, and in which order.

#[test]
fn identify_and_status_tell_what_the_injector_is() {
    let mut bench = Bench::started(7, Reset::Watchdog);
    bench.now = 5 * MS;
    assert_eq!(bench.give(Input::BadFrame), None);
    assert_eq!(bench.command(1, Command::Identify), None);
    assert_eq!(bench.command(2, Command::Status), None);
    let answers = bench.answers();
    let identity = start(7, Reset::Watchdog).identity;
    assert_eq!(answers[0].1.reply, Reply::Identity(identity));
    let state = answers[1].1.state;
    assert_eq!((state.starts, state.reset), (7, Reset::Watchdog));
    assert_eq!((state.now_us, state.dropped), (5 * MS, 1));
}

#[test]
fn the_word_on_a_report_goes_first() {
    let mut bench = Bench::configured();
    let ticket = bench.keys(3, 100, A);
    assert_eq!(bench.command(4, Command::Status), None);
    bench.taken(ticket);
    let sequences: Vec<u16> = bench.replies().iter().map(|(n, _)| *n).collect();
    assert_eq!(sequences, [3, 3, 4]);
    let ticket = bench.keys(5, 100, KeyReport::NONE);
    bench.taken(ticket);
    let replies = bench.replies();
    assert!(matches!(replies[0].1, Reply::Taken { .. }), "{replies:?}");
    assert!(matches!(replies[1].1, Reply::Done { .. }), "{replies:?}");
    // Whatever the word is, and two of them in their order.
    let ticket = bench.keys(6, 100, A);
    bench.taken(ticket);
    bench.keys(7, 100, KeyReport::NONE);
    assert_eq!(bench.give(Input::Bus(BusEvent::Reset)), None);
    let replies = bench.replies();
    assert!(
        matches!(
            replies[..],
            [
                (6, Reply::Taken { .. }),
                (7, Reply::NotTaken { .. }),
                (6, Reply::Done { .. }),
                (7, Reply::Done { .. })
            ]
        ),
        "{replies:?}"
    );
}

#[test]
fn a_host_that_does_not_read_loses_answers_but_no_event() {
    let mut bench = Bench::configured();
    let ticket = bench.keys(3, 100, A);
    for sequence in 4..100 {
        assert_eq!(bench.command(sequence, Command::Status), None);
    }
    // Of the 97 commands 4 got a place.
    assert_eq!(bench.state().dropped, 93);
    bench.taken(ticket);
    release_of(bench.command(200, Command::Detach));
    let end = bench.wait(RELEASE_US);
    assert_eq!(end, Some(Output::Disconnect));
    assert_eq!(bench.give(Input::PullUp(false)), None);
    // Again and again.
    for sequence in 201..300 {
        let output = bench.command(sequence, Command::Detach);
        assert_eq!(output, Some(Output::Disconnect));
        assert_eq!(bench.give(Input::PullUp(false)), None);
    }
    let replies = bench.replies();
    assert!(matches!(replies[0], (3, Reply::Taken { .. })));
    let last = replies.last().unwrap();
    assert!(matches!(last, (299, Reply::Detached { .. })), "{last:?}");
    let detached = |(_, reply): &&(u16, Reply)| matches!(reply, Reply::Detached { .. });
    assert_eq!(replies.iter().filter(detached).count(), 1);
}

#[test]
fn the_count_of_what_is_dropped_stops_at_its_end() {
    // Frames, and then commands without a place for their answers.
    let mut bench = Bench::new();
    for _ in 0..0xffff {
        assert_eq!(bench.give(Input::BadFrame), None);
    }
    assert_eq!(bench.state().dropped, 0xffff);
    assert_eq!(bench.give(Input::BadFrame), None);
    assert_eq!(bench.state().dropped, 0xffff);
    for _ in 0..10 {
        assert_eq!(bench.command(1, Command::Status), None);
    }
    assert!(bench.replies().len() < 10);
    assert_eq!(bench.state().dropped, 0xffff);
}

#[test]
fn an_answer_to_detach_does_not_hide_a_lapse() {
    let mut bench = Bench::configured();
    let pressed = bench.keys(3, 100, A);
    bench.taken(pressed);
    bench.replies();
    let lapse = bench.now + LAPSE_US;
    release_of(bench.wait(LAPSE_US));
    assert_eq!(bench.wait(RELEASE_US), Some(Output::Disconnect));
    assert_eq!(bench.give(Input::PullUp(false)), None);
    for sequence in [4, 5] {
        let output = bench.command(sequence, Command::Detach);
        assert_eq!(output, Some(Output::Disconnect));
        assert_eq!(bench.give(Input::PullUp(false)), None);
    }
    assert_eq!(
        bench.replies(),
        [
            (0, detached(Cause::Lapse, Release::NotConfirmed, lapse)),
            (5, detached(Cause::Asked, Release::NotConfirmed, bench.now)),
        ]
    );
    // The last one stands where the first one stood.
    for (sequence, command) in [
        (6, Command::Detach),
        (7, Command::Status),
        (8, Command::Detach),
    ] {
        let _ = bench.command(sequence, command);
        assert_eq!(bench.give(Input::PullUp(false)), None);
    }
    let replies = bench.replies();
    assert!(
        matches!(
            replies[..],
            [(8, Reply::Detached { .. }), (7, Reply::Done { .. })]
        ),
        "{replies:?}"
    );
}

#[test]
fn the_limits_keep_their_distances() {
    // Those of the interface page. `src/` holds what has to be true of them.
    assert_eq!(
        (BEAT_US, LAPSE_US, RELEASE_US, OFF_US, WATCHDOG_US),
        (250 * MS, 1_000 * MS, 250 * MS, 500 * MS, 500 * MS)
    );
    let injector = Injector::new(start(1, Reset::PowerOn));
    assert_eq!(injector.state(9).now_us, 9);
}
