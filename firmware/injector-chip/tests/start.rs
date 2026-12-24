//! Why the chip started and how often, and how the firmware restarts it.

mod common;

use common::Chip;
use injector_chip::Register::{
    ChipReset, MainControl, Reset as Resets, Scratch0, Scratch1, SerialControl, UsbClock,
    WatchdogControl, WatchdogReason,
};
use injector_chip::{Registers, Started, restart, started};
use kyto_link::Reset;

const RAN_OUT: u32 = 1;
const ASKED: u32 = 2;

/// A chip whose power came on.
fn chip() -> Chip {
    Chip::new(&[(ChipReset, 1 << 16)])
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
        assert_eq!(started(&chip), Started { starts: 1, reset });
    }
}

#[test]
fn a_reset_by_the_watchdog_counts_on() {
    let chip = chip();
    started(&chip);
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
        assert_eq!(started(&chip), Started { starts, reset });
    }
}

#[test]
fn the_boot_rom_is_not_the_watchdog() {
    // It starts a program by the watchdog, and the mark is not there.
    let chip = chip();
    chip.set(WatchdogReason, RAN_OUT);
    let first = Started {
        starts: 1,
        reset: Reset::BootRom,
    };
    assert_eq!(started(&chip), first);
    // Another program that used the register.
    let chip = Chip::new(&[(WatchdogReason, RAN_OUT), (Scratch1, 0x6ab7_3121)]);
    assert_eq!(started(&chip), first);
}

#[test]
fn the_number_of_starts_does_not_wrap() {
    let chip = chip();
    started(&chip);
    chip.set(Scratch0, u32::MAX);
    assert_eq!(started(&chip).starts, u32::MAX);
}

#[test]
fn the_pull_up_is_off_before_the_chip_restarts() {
    for why in [Reset::Hang, Reset::Fault] {
        let chip = chip();
        started(&chip);
        // The board sees a keyboard.
        chip.reset();
        chip.write(Resets, 0);
        chip.write(UsbClock, 1 << 11);
        chip.wait(5000);
        chip.write(MainControl, 1);
        chip.write(SerialControl, 1 << 16);
        chip.wait(1000);
        assert!(chip.is_pulled_up());
        chip.writes();
        // The last register that is read before the reset is asked for.
        chip.before(WatchdogControl, |chip| assert!(!chip.is_pulled_up()));
        restart(&chip, why);
        let writes = chip.writes();
        let (last, value) = writes.last().unwrap();
        assert_eq!((*last, value >> 31), (WatchdogControl, 1));
        // The reset keeps the latches as they are, and the next start knows.
        chip.reset();
        assert!(!chip.is_pulled_up());
        chip.set(WatchdogReason, ASKED);
        assert_eq!(
            started(&chip),
            Started {
                starts: 2,
                reset: why
            }
        );
    }
}
