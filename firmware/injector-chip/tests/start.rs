//! What the firmware does first, why the chip started and how often, and how the
//! firmware restarts it.

mod common;

use common::Chip;
use injector_chip::Register::{
    ChipReset, MainControl, Reset as Resets, Scratch0, Scratch1, SerialControl, UsbClock,
    WatchdogControl, WatchdogReason,
};
use injector_chip::{Registers, begin, restart, watchdog};
use injector_logic::{Injector, Start};
use kyto_link::{self as link, Faults, Identity, Product, Reply, Reset};

const RAN_OUT: u32 = 1;
const ASKED: u32 = 2;

const LIMIT: u32 = 500_000;
const IDENTITY: Identity = Identity {
    link: link::VERSION,
    product: Product::KeyInjector,
    version: [0, 1, 0],
    chip: link::Chip::Rp2350,
    stepping: 2,
    length: 3,
    image: [7; 32],
};

/// A chip whose power came on.
fn chip() -> Chip {
    Chip::new(&[(ChipReset, 1 << 16)])
}

/// Starts the firmware with `library` as what the library does.
fn start(chip: &Chip, library: impl FnOnce()) -> Start {
    let ((), start) = begin(chip, LIMIT, || {
        library();
        ((), IDENTITY)
    });
    start
}

/// How often the chip says that it has started, and why it did.
fn count(chip: &Chip) -> (u32, Reset) {
    let start = start(chip, || ());
    (start.starts, start.reset)
}

/// Turns the pull-up on, so that a board sees a keyboard.
fn connect(chip: &Chip) {
    chip.reset();
    chip.write(Resets, 0);
    chip.write(UsbClock, 1 << 11);
    chip.wait(5000);
    chip.write(MainControl, 1);
    chip.write(SerialControl, 1 << 16);
    chip.wait(1000);
    assert!(chip.is_pulled_up());
}

#[test]
fn started_is_said_only_after_the_pull_up_was_turned_off() {
    for on_again in [false, true] {
        let chip = chip();
        start(&chip, || ());
        connect(&chip);
        // The watchdog runs out, and the latches keep the pull-up.
        chip.reset();
        chip.set(WatchdogReason, RAN_OUT);
        assert!(chip.is_pulled_up());
        let start = start(&chip, || {
            // The library can wait here for a crystal that does not run.
            assert!(!chip.is_pulled_up());
            assert_eq!(watchdog::faults(&chip), Faults::NONE);
            // Then the watchdog ends it, and the next start counts on from this.
            assert_eq!(chip.get(Scratch0), 2);
            if on_again {
                connect(&chip);
            }
        });
        let (_, started) = Injector::new(start).next_answer().unwrap();
        assert_eq!(started.reply, Reply::Started);
        assert_eq!(started.state.reset, Reset::Watchdog);
        assert_eq!(started.state.pull_up, on_again);
    }
}

#[test]
fn the_pull_up_is_turned_off_before_all_else() {
    let chip = chip();
    start(&chip, || ());
    let writes = chip.writes();
    let at = |register| writes.iter().position(|(written, _)| *written == register);
    let off = writes
        .iter()
        .rposition(|(written, _)| *written == MainControl);
    assert!(off.is_some());
    assert!(off < at(WatchdogControl) && off < at(Scratch0));
}

#[test]
fn power_on_is_the_first_start() {
    for (bit, reset) in [
        (16, Reset::PowerOn),
        (17, Reset::BrownOut),
        (18, Reset::RunPin),
        (19, Reset::Debugger),
        (21, Reset::Debugger),
        (27, Reset::Debugger),
        (20, Reset::Unknown),
        (26, Reset::Unknown),
    ] {
        let chip = Chip::new(&[(ChipReset, 1 << bit), (Scratch0, 7)]);
        assert_eq!(count(&chip), (1, reset));
    }
}

#[test]
fn a_reset_by_the_watchdog_counts_on() {
    let chip = chip();
    count(&chip);
    for (starts, reason, word, reset) in [
        (2, RAN_OUT, None, Reset::Watchdog),
        (3, ASKED, Some(Reset::Fault), Reset::Fault),
        // The word on the restart before does not count again.
        (4, RAN_OUT, None, Reset::Watchdog),
        (5, ASKED, Some(Reset::Hang), Reset::Hang),
        // Only these two are words that the firmware leaves.
        (6, ASKED, Some(Reset::PowerOn), Reset::Watchdog),
        // The processor alone.
        (7, 0, None, Reset::Debugger),
        (8, 0, Some(Reset::Fault), Reset::Debugger),
    ] {
        if let Some(why) = word {
            restart(&chip, why);
        }
        chip.set(WatchdogReason, reason);
        assert_eq!(count(&chip), (starts, reset));
    }
}

#[test]
fn the_boot_rom_is_not_the_watchdog() {
    // It starts a program by the watchdog, and the mark is not there.
    let chip = chip();
    chip.set(WatchdogReason, RAN_OUT);
    assert_eq!(count(&chip), (1, Reset::BootRom));
    // Another program that used the register: one bit is enough, but for those
    // that hold the reason.
    count(&chip);
    let mark = chip.get(Scratch1);
    for bit in 8..32 {
        let chip = Chip::new(&[(WatchdogReason, RAN_OUT), (Scratch1, mark ^ 1 << bit)]);
        assert_eq!(count(&chip), (1, Reset::BootRom), "{bit}");
    }
}

#[test]
fn the_number_of_starts_does_not_wrap() {
    let chip = chip();
    count(&chip);
    chip.set(Scratch0, u32::MAX);
    assert_eq!(count(&chip), (u32::MAX, Reset::Debugger));
}

#[test]
fn the_pull_up_is_off_before_the_chip_restarts() {
    for why in [Reset::Hang, Reset::Fault] {
        let chip = chip();
        count(&chip);
        connect(&chip);
        chip.writes();
        // The last register that is read before the reset is asked for.
        chip.before(WatchdogControl, |chip| assert!(!chip.is_pulled_up()));
        restart(&chip, why);
        let writes = chip.writes();
        let (last, value) = writes.last().unwrap();
        assert_eq!((*last, value >> 31), (WatchdogControl, 1));
        let last = |register| writes.iter().rposition(|(written, _)| *written == register);
        assert!(last(MainControl).is_some() && last(MainControl) < last(Scratch1));
        // The reset keeps the latches as they are, and the next start knows.
        chip.reset();
        assert!(!chip.is_pulled_up());
        chip.set(WatchdogReason, ASKED);
        assert_eq!(count(&chip), (2, why));
    }
}
