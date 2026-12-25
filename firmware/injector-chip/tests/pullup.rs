//! The pull-up: off after every start and whenever it is asked for, and on only
//! by the start of the driver.

mod common;

use std::future::{Future, poll_fn};
use std::pin::pin;
use std::task::{Context, Poll, Waker};

use common::Chip;
use embassy_usb_driver::{
    Bus as _, ControlPipe, Direction, Driver as _, Endpoint, EndpointAddress, EndpointAllocError,
    EndpointError, EndpointIn, EndpointInfo, EndpointOut, EndpointType, Event, Unsupported,
};
use injector_chip::Register::{
    MainControl, Muxing, PhyOverride, Reset, ResetDone, SerialControl, SerialStatus, UsbClock,
    UsbClockDivider,
};
use injector_chip::pullup::{self, Driver};
use injector_chip::{Heard, KEYBOARD, Keyboard, Register, Registers};

/// USBCTRL in RESET and RESET_DONE.
const CONTROLLER: u32 = 1 << 28;
/// CLK_USB_CTRL.
const ASKED_TO_RUN: u32 = 1 << 11;
const CLOCK_RUNS: u32 = 1 << 28;
/// Two of its sources.
const PLL: u32 = 0;
const RING: u32 = 2;
/// SIE_CTRL as the library's `start` writes it.
const STARTED: u32 = 1 << 29 | PULL_UP;
const PULL_UP: u32 = 1 << 16;
const PULL_DOWNS: u32 = 1 << 15;
const DIRECT: u32 = 1 << 26;
/// MAIN_CTRL.
const RUNS: u32 = 1;
const CLOSED: u32 = 1 << 2;
/// USB_MUXING as the library's `Driver::new` writes it.
const TO_PHY: u32 = 1 << 3 | 1;
const AS_GPIO: u32 = 1 << 4;
const SWAPPED: u32 = 1 << 31;
/// The pull-up of each pin in USBPHY_DIRECT and in its override.
const PLUS: (u32, u32) = (1 << 1, 1 << 2);
const MINUS: (u32, u32) = (1 << 5, 1 << 12);
/// TX_DP and TX_DP_OE there: software drives `D+` high.
const HIGH: (u32, u32) = (1 << 10 | 1 << 8, 1 << 7 | 1 << 5);

const SETUP_RECEIVED: u32 = 1 << 17;
const BUS_RESET: u32 = 1 << 19;

/// A chip whose library set everything up.
fn ready() -> Chip {
    let chip = Chip::default();
    chip.reset();
    library_init(&chip);
    chip.wait(5000);
    Library::new(&chip);
    chip.wait(1000);
    assert!(!chip.is_pulled_up());
    chip.writes();
    chip
}

/// What the library's `init` does to the controller: it releases it with the
/// first write (`src/reset.rs`), and starts its clock.
fn library_init(chip: &Chip) {
    chip.write(Reset, 0);
    chip.phy.stopped.set(None);
    chip.write(UsbClockDivider, 1 << 16);
    chip.write(UsbClock, ASKED_TO_RUN);
}

/// A chip that the board sees as a keyboard.
fn attached() -> Chip {
    let chip = ready();
    chip.write(SerialControl, STARTED);
    chip.wait(1000);
    assert!(chip.is_pulled_up() && pullup::is_on(&chip));
    chip.rises();
    chip.writes();
    chip
}

type Change = fn(&Chip);

/// How the run before can have ended, from a chip whose pull-up is on.
const ENDS: [(&str, Change); 9] = [
    ("power, brown-out, the RUN pin", |chip| chip.lose_power()),
    ("the watchdog", |chip| chip.reset()),
    ("the watchdog and the boot ROM, which releases it", |chip| {
        chip.reset();
        chip.write(Reset, chip.get(Reset) & !CONTROLLER);
    }),
    ("the processor alone", |_| {}),
    ("the processor alone, with HSTX in its reset", |chip| {
        chip.write(Reset, 1 << 3);
    }),
    ("the processor, with the clock stopped", |chip| {
        chip.write(UsbClock, 0);
        chip.wait(1000);
    }),
    ("the processor, while the clock has no source", |chip| {
        chip.phy.stopped.set(Some(PLL));
        chip.set(UsbClock, ASKED_TO_RUN);
    }),
    ("the processor, while the clock stops", |chip| {
        chip.write(UsbClock, 0);
    }),
    ("the processor, while `off` stops its slow clock", |chip| {
        chip.write(UsbClock, 0);
        chip.wait(1000);
        chip.write(UsbClockDivider, 4 << 16);
        chip.write(UsbClock, RING << 5 | ASKED_TO_RUN);
        chip.wait(1000);
        chip.write(UsbClock, RING << 5);
    }),
];

/// Turns the pull-up off, and looks at the pin and at what is said of it.
fn turn_off(chip: &Chip, case: &str) {
    pullup::off(chip);
    assert!(!chip.is_pulled_up(), "{case}");
    assert_eq!(chip.rises(), 0, "{case}");
    assert!(!pullup::is_on(chip), "{case}");
}

// Off.

#[test]
fn it_is_off_after_every_start_until_the_driver_starts() {
    for (end, happens) in ENDS {
        for slow in [false, true] {
            let chip = attached();
            chip.phy.slow_latches.set(slow);
            happens(&chip);
            turn_off(&chip, end);
            // What follows does not bring it back.
            library_init(&chip);
            chip.wait(1000);
            Library::new(&chip);
            chip.wait(1000);
            assert!(!chip.is_pulled_up() && !pullup::is_on(&chip), "{end}");
            assert_eq!(chip.rises(), 0, "{end}");
        }
    }
}

#[test]
fn a_reset_by_the_watchdog_alone_leaves_it_on() {
    // Else the test above would show nothing.
    let chip = attached();
    chip.reset();
    assert_eq!(chip.get(SerialControl) & PULL_UP, 0);
    assert!(chip.is_pulled_up());
    assert!(pullup::is_on(&chip));
}

#[test]
fn every_way_to_turn_it_on_is_taken_back() {
    let ways: [(&str, Change); 6] = [
        ("the controller", |chip| chip.write(SerialControl, STARTED)),
        ("software on the pins", |chip| {
            chip.write(SerialControl, DIRECT);
        }),
        ("the override", |chip| {
            chip.phy.direct.set(PLUS.0);
            chip.write(PhyOverride, PLUS.1);
        }),
        ("the other pin", |chip| {
            chip.phy.direct.set(MINUS.0);
            chip.write(PhyOverride, MINUS.1);
            chip.write(Muxing, SWAPPED | TO_PHY);
        }),
        ("software on the pins by the overrides", |chip| {
            chip.phy.direct.set(HIGH.0);
            chip.write(PhyOverride, HIGH.1);
        }),
        ("the GPIO functions", |chip| {
            chip.write(Muxing, AS_GPIO | TO_PHY);
        }),
    ];
    for (way, turn_on) in ways {
        let chip = ready();
        turn_on(&chip);
        chip.wait(1000);
        assert!(chip.is_pulled_up(), "{way}");
        chip.rises();
        turn_off(&chip, way);
    }
}

#[test]
fn turning_it_off_never_turns_it_on_for_a_moment() {
    let held_back: [(&str, Change); 6] = [
        ("by an override", |chip| {
            chip.write(PhyOverride, PLUS.1);
            chip.write(SerialControl, STARTED);
        }),
        ("on the other pin by the controller", |chip| {
            chip.write(Muxing, SWAPPED | TO_PHY);
            chip.write(SerialControl, STARTED);
        }),
        ("on the other pin by an override", |chip| {
            chip.write(Muxing, SWAPPED | TO_PHY);
            chip.phy.direct.set(PLUS.0);
            chip.write(PhyOverride, PLUS.1);
        }),
        ("by the latches", |chip| {
            chip.write(MainControl, CLOSED);
            chip.wait(1000);
            chip.write(SerialControl, STARTED);
        }),
        // They must not open before the slowest clock started and carried what
        // `off` wrote.
        ("by the latches, and the clock stands still", |chip| {
            chip.write(MainControl, CLOSED);
            chip.wait(1000);
            chip.write(SerialControl, STARTED);
            chip.wait(1000);
            chip.write(UsbClock, 0);
        }),
        ("by a clock that stands still", |chip| {
            chip.write(UsbClock, 0);
            chip.wait(1000);
            chip.write(SerialControl, STARTED);
        }),
    ];
    for (how, hold_back) in held_back {
        for slow in [false, true] {
            let chip = ready();
            chip.phy.slow_latches.set(slow);
            hold_back(&chip);
            chip.wait(1000);
            assert!(!chip.is_pulled_up(), "{how}");
            assert_eq!(chip.rises(), 0, "{how}");
            turn_off(&chip, how);
        }
    }
}

#[test]
fn it_can_be_turned_off_again_and_in_the_middle_of_that() {
    for (end, happens) in ENDS {
        for register in [Reset, UsbClock, UsbClockDivider, ResetDone, MainControl] {
            let chip = attached();
            happens(&chip);
            let clock = chip.get(UsbClock) | CLOCK_RUNS;
            // An exception.
            chip.before(register, pullup::off);
            turn_off(&chip, end);
            turn_off(&chip, end);
            assert_eq!(chip.get(UsbClock) | CLOCK_RUNS, clock, "{end}");
        }
    }
}

#[test]
fn the_pins_are_pulled_down_as_after_power_on() {
    let chip = attached();
    pullup::off(&chip);
    assert_eq!(chip.get(SerialControl), PULL_DOWNS);
}

#[test]
fn a_device_that_runs_loses_nothing_else() {
    let chip = attached();
    pullup::off(&chip);
    assert_eq!(chip.get(MainControl), RUNS);
    assert_eq!(chip.get(Muxing), TO_PHY);
    let written: Vec<Register> = chip.writes().iter().map(|write| write.0).collect();
    for register in [Reset, UsbClock, UsbClockDivider] {
        assert!(!written.contains(&register), "{register:?}");
    }
}

#[test]
fn only_the_controller_leaves_its_reset() {
    let chip = Chip::default();
    chip.reset();
    let before = chip.get(Reset);
    pullup::off(&chip);
    assert_eq!(chip.get(Reset), before & !CONTROLLER);
}

#[test]
fn the_clock_is_left_as_it_was() {
    // After a reset, and with what another program left.
    for clock in [0, 1 << 5] {
        let chip = Chip::default();
        chip.reset();
        chip.set(UsbClock, clock);
        pullup::off(&chip);
        assert_eq!(chip.get(UsbClock), clock);
    }
}

#[test]
fn it_does_not_wait_forever() {
    let chip = attached();
    let before = chip.waited();
    pullup::off(&chip);
    // Nothing is missing: only for the registers and for the latches.
    assert_eq!(chip.waited() - before, 2 * pullup::SETTLE);
    // The controller leaves its reset at the last look, or never.
    for (lingers, waits) in [(7200, 15_000), (u32::MAX, 13_000)] {
        chip.reset();
        chip.phy.lingers.set(lingers);
        let before = chip.waited();
        pullup::off(&chip);
        assert_eq!(chip.waited() - before, waits);
        assert_eq!(pullup::is_on(&chip), lingers == u32::MAX);
    }
}

#[test]
fn a_controller_that_stays_in_its_reset_is_left_alone() {
    let chip = attached();
    chip.reset();
    chip.phy.lingers.set(u32::MAX);
    for _ in 0..2 {
        pullup::off(&chip);
        assert!(chip.is_pulled_up() && pullup::is_on(&chip));
    }
    for (register, _) in chip.writes() {
        let elsewhere = matches!(register, Reset | UsbClock | UsbClockDivider);
        assert!(elsewhere, "{register:?}");
    }
    // Nor does `off` say that it carried anything.
    chip.set(ResetDone, CONTROLLER);
    chip.set(MainControl, RUNS);
    assert!(pullup::is_on(&chip));
}

#[test]
fn a_clock_that_does_not_stop_keeps_its_source() {
    let chip = attached();
    chip.phy.stopped.set(Some(PLL));
    chip.write(UsbClock, 0);
    pullup::off(&chip);
    assert_eq!(chip.get(UsbClock), CLOCK_RUNS);
    assert!(chip.is_pulled_up() && pullup::is_on(&chip));
}

/// Stops the clock of the controller and the source that `off` would give it.
fn stop_the_clocks(chip: &Chip) {
    chip.write(UsbClock, 0);
    chip.wait(1000);
    chip.phy.stopped.set(Some(RING));
}

#[test]
fn without_a_clock_it_stays_on_and_counts_as_on() {
    let chip = attached();
    stop_the_clocks(&chip);
    let before = chip.waited();
    pullup::off(&chip);
    // The controller left its reset long ago.
    assert_eq!(chip.waited() - before, 5 * pullup::SETTLE);
    assert!(chip.is_pulled_up() && pullup::is_on(&chip));
    // The clock of the library carries what `off` wrote.
    library_init(&chip);
    chip.wait(1000);
    assert!(!chip.is_pulled_up() && !pullup::is_on(&chip));
}

#[test]
fn without_a_clock_the_latches_stay_closed() {
    // Before them is still the pull-up that was asked for.
    let chip = ready();
    chip.write(MainControl, CLOSED);
    chip.wait(1000);
    chip.write(SerialControl, STARTED);
    chip.wait(1000);
    stop_the_clocks(&chip);
    pullup::off(&chip);
    assert!(!chip.is_pulled_up() && pullup::is_on(&chip));
    assert_eq!(chip.rises(), 0);
}

// What is said of it.

#[test]
fn what_cannot_be_told_counts_as_on() {
    let chip = ready();
    assert!(!pullup::is_on(&chip));
    for (register, value) in [
        // It is in its reset.
        (ResetDone, !CONTROLLER),
        // The registers do not reach the pins.
        (MainControl, CLOSED | RUNS),
        (SerialControl, PULL_UP),
        (SerialControl, DIRECT),
        (UsbClock, ASKED_TO_RUN),
        (UsbClock, CLOCK_RUNS),
        (Muxing, TO_PHY & !1),
        // Another than the controller has a say.
        (Muxing, AS_GPIO | TO_PHY),
    ] {
        let chip = ready();
        chip.set(register, value);
        assert!(pullup::is_on(&chip), "{register:?}: {value:#x}");
    }
    // The clock stands still, with each divider that the library may set.
    for divider in 1..=4 {
        let chip = ready();
        chip.set(UsbClock, 0);
        chip.set(UsbClockDivider, divider << 16);
        assert!(pullup::is_on(&chip), "divider {divider}");
    }
    // Any override counts. The other bits have no meaning.
    for bit in 0..32 {
        let chip = ready();
        chip.set(PhyOverride, 1 << bit);
        let counts = matches!(bit, 0..=12 | 15..=18);
        assert_eq!(pullup::is_on(&chip), counts, "override {bit}");
    }
}

// The driver.

/// The library's driver: it does to the registers what `src/usb.rs` does.
struct Library<'c> {
    chip: &'c Chip,
}

impl<'c> Library<'c> {
    fn new(chip: &'c Chip) -> Library<'c> {
        for register in [MainControl, SerialControl, SerialStatus, Muxing] {
            chip.write(register, 0);
        }
        chip.phy.direct.set(0);
        chip.write(PhyOverride, 0);
        chip.write(Muxing, TO_PHY);
        chip.write(MainControl, RUNS);
        Library { chip }
    }
}

impl<'c> embassy_usb_driver::Driver<'c> for Library<'c> {
    type EndpointOut = Point;
    type EndpointIn = Point;
    type ControlPipe = Pipe;
    type Bus = LibraryBus<'c>;

    fn alloc_endpoint_out(
        &mut self,
        ep_type: EndpointType,
        ep_addr: Option<EndpointAddress>,
        max_packet_size: u16,
        interval_ms: u8,
    ) -> Result<Point, EndpointAllocError> {
        let addr = ep_addr.ok_or(EndpointAllocError)?;
        assert_eq!(addr.direction(), Direction::Out);
        Point::new(addr, ep_type, max_packet_size, interval_ms)
    }

    fn alloc_endpoint_in(
        &mut self,
        ep_type: EndpointType,
        ep_addr: Option<EndpointAddress>,
        max_packet_size: u16,
        interval_ms: u8,
    ) -> Result<Point, EndpointAllocError> {
        let addr = ep_addr.ok_or(EndpointAllocError)?;
        assert_eq!(addr.direction(), Direction::In);
        Point::new(addr, ep_type, max_packet_size, interval_ms)
    }

    fn start(self, control_max_packet_size: u16) -> (LibraryBus<'c>, Pipe) {
        self.chip.write(SerialControl, STARTED);
        (
            LibraryBus { chip: self.chip },
            Pipe(control_max_packet_size),
        )
    }
}

#[derive(Debug)]
struct Point(EndpointInfo);

impl Point {
    fn new(
        addr: EndpointAddress,
        ep_type: EndpointType,
        max_packet_size: u16,
        interval_ms: u8,
    ) -> Result<Point, EndpointAllocError> {
        Ok(Point(EndpointInfo {
            addr,
            ep_type,
            max_packet_size,
            interval_ms,
        }))
    }
}

impl Endpoint for Point {
    fn info(&self) -> &EndpointInfo {
        &self.0
    }

    async fn wait_enabled(&mut self) {}
}

impl EndpointOut for Point {
    async fn read(&mut self, _: &mut [u8]) -> Result<usize, EndpointError> {
        Err(EndpointError::Disabled)
    }
}

impl EndpointIn for Point {
    async fn write(&mut self, _: &[u8]) -> Result<(), EndpointError> {
        Err(EndpointError::Disabled)
    }
}

/// A control pipe on which the board never goes on.
struct Pipe(u16);

impl ControlPipe for Pipe {
    fn max_packet_size(&self) -> usize {
        self.0.into()
    }

    async fn setup(&mut self) -> [u8; 8] {
        poll_fn(|_| Poll::Pending).await
    }

    async fn data_out(&mut self, _: &mut [u8], _: bool, _: bool) -> Result<usize, EndpointError> {
        poll_fn(|_| Poll::Pending).await
    }

    async fn data_in(&mut self, _: &[u8], _: bool, _: bool) -> Result<(), EndpointError> {
        poll_fn(|_| Poll::Pending).await
    }

    async fn accept(&mut self) {}

    async fn reject(&mut self) {}

    async fn accept_set_address(&mut self, _: u8) {}
}

/// The library's bus, on which the board resets the bus each time.
struct LibraryBus<'c> {
    chip: &'c Chip,
}

impl embassy_usb_driver::Bus for LibraryBus<'_> {
    async fn enable(&mut self) {}

    async fn disable(&mut self) {}

    async fn poll(&mut self) -> Event {
        self.chip.write(SerialStatus, BUS_RESET | SETUP_RECEIVED);
        Event::Reset
    }

    fn endpoint_set_enabled(&mut self, _: EndpointAddress, _: bool) {}

    fn endpoint_set_stalled(&mut self, _: EndpointAddress, _: bool) {}

    fn endpoint_is_stalled(&mut self, _: EndpointAddress) -> bool {
        false
    }

    async fn remote_wakeup(&mut self) -> Result<(), Unsupported> {
        Err(Unsupported)
    }
}

/// Polls a future once.
fn once<F: Future>(future: F) -> Poll<F::Output> {
    pin!(future).poll(&mut Context::from_waker(Waker::noop()))
}

#[test]
fn only_the_start_of_the_driver_turns_it_on() {
    let chip = ready();
    let keyboard = Keyboard::new(&chip);
    let mut driver = Driver::new(Library::new(&chip), &keyboard, &chip);
    let interrupt = EndpointType::Interrupt;
    let point = driver.alloc_endpoint_in(interrupt, Some(KEYBOARD.into()), 8, 1);
    let info = EndpointInfo {
        addr: KEYBOARD.into(),
        ep_type: interrupt,
        max_packet_size: 8,
        interval_ms: 1,
    };
    assert_eq!(point.unwrap().info(), &info);
    let point = driver.alloc_endpoint_out(EndpointType::Bulk, Some(2.into()), 64, 0);
    let info = EndpointInfo {
        addr: 2.into(),
        ep_type: EndpointType::Bulk,
        max_packet_size: 64,
        interval_ms: 0,
    };
    assert_eq!(point.unwrap().info(), &info);
    chip.wait(1000);
    assert!(!chip.is_pulled_up() && !pullup::is_on(&chip));
    driver.start(64);
    chip.wait(1000);
    assert!(chip.is_pulled_up() && pullup::is_on(&chip));
}

#[test]
fn the_driver_gives_the_bus_and_the_control_pipe_of_this_package() {
    let chip = ready();
    let keyboard = Keyboard::new(&chip);
    let (mut bus, mut control) = Driver::new(Library::new(&chip), &keyboard, &chip).start(64);
    assert_eq!(once(bus.poll()), Poll::Ready(Event::Reset));
    assert_eq!(keyboard.heard(), Some(Heard::Reset));
    assert_eq!(control.max_packet_size(), 64);
    assert_eq!(once(control.data_in(&[0], true, true)), Poll::Pending);
    chip.set(SerialStatus, SETUP_RECEIVED);
    let given_up = Poll::Ready(Err(EndpointError::Disabled));
    assert_eq!(once(control.data_in(&[0], true, true)), given_up);
}

#[test]
fn a_device_that_goes_on_after_it_was_turned_off_does_not_turn_it_on() {
    let chip = ready();
    let keyboard = Keyboard::new(&chip);
    let (mut bus, mut control) = Driver::new(Library::new(&chip), &keyboard, &chip).start(64);
    chip.wait(1000);
    chip.rises();
    pullup::off(&chip);
    assert!(once(bus.poll()).is_ready());
    bus.endpoint_set_enabled(KEYBOARD.into(), true);
    bus.endpoint_set_stalled(KEYBOARD.into(), true);
    bus.endpoint_set_stalled(KEYBOARD.into(), false);
    bus.endpoint_set_enabled(KEYBOARD.into(), false);
    assert!(once(control.accept_set_address(1)).is_ready());
    assert!(once(control.reject()).is_ready());
    assert!(once(bus.disable()).is_ready());
    assert!(once(bus.enable()).is_ready());
    assert!(once(bus.remote_wakeup()).is_ready());
    assert_eq!(bus.force_reset(), Err(Unsupported));
    chip.wait(1000);
    assert!(!chip.is_pulled_up() && !pullup::is_on(&chip));
    assert_eq!(chip.rises(), 0);
}

#[test]
fn it_can_go_on_again() {
    let chip = attached();
    for _ in 0..2 {
        turn_off(&chip, "detach");
        let keyboard = Keyboard::new(&chip);
        Driver::new(Library::new(&chip), &keyboard, &chip).start(64);
        chip.wait(1000);
        assert!(chip.is_pulled_up() && pullup::is_on(&chip));
        assert_eq!(chip.rises(), 1);
    }
}
