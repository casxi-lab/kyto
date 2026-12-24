//! The start of the image, and its main loop. `injector-logic` decides, and
//! this carries it out.

use core::ops::ControlFlow;

use embassy_executor::Spawner;
use embassy_futures::select::select;
use embassy_rp::config::Config;
use embassy_rp::peripherals::USB;
use embassy_rp::{Peri, bind_interrupts, usb};
use embassy_time::{Duration, Timer};
use injector_chip::device::{self, Memory};
use injector_chip::{Keyboard, controller_faults, pullup, started, tune, watchdog};
use injector_logic::{Injector, Input, Output, Start, WATCHDOG_US};
use kyto_link::{Faults, Reset};

use crate::board::{self, MAIN_LOOP, restart};
use crate::identity::identity;
use crate::keyboard::{Connected, now};
use crate::registers::Hardware;
use crate::serial::Serial;

/// The time between two passes of the main loop. The injector sees that the
/// board took a report up to this much later.
const PASS: Duration = Duration::from_micros(100);

bind_interrupts!(struct Interrupts {
    USBCTRL_IRQ => usb::InterruptHandler<USB>;
});

#[embassy_executor::main]
async fn main(_: Spawner) {
    // The pull-up may still be on from the run before. The library waits for the
    // crystal without a limit, so the watchdog runs before it.
    pullup::off(&Hardware);
    watchdog::start(&Hardware, WATCHDOG_US as u32);
    let started = started(&Hardware);
    let mut chip = embassy_rp::init(Config::default());
    let start = Start {
        identity: identity(),
        starts: started.starts,
        reset: started.reset,
        pull_up: pullup::is_on(&Hardware),
    };
    let mut image = Image {
        injector: Injector::new(start),
        serial: Serial::new(chip.UART0, chip.PIN_0, chip.PIN_1),
    };
    let Some(core) = cortex_m::Peripherals::take() else {
        restart(Reset::Fault)
    };
    board::watch_main_loop(core.SYST);
    loop {
        while image.pass(None).is_continue() {
            Timer::after(PASS).await;
        }
        image.connect(chip.USB.reborrow()).await;
    }
}

struct Image {
    injector: Injector,
    serial: Serial,
}

impl Image {
    /// Sets the USB device up, and runs it until the pull-up is off again.
    async fn connect(&mut self, usb: Peri<'_, USB>) {
        let reports = Keyboard::new(&Hardware);
        let mut memory = Memory::new();
        let library = usb::Driver::new(usb, Interrupts);
        tune(&Hardware);
        let mut faults = controller_faults(&Hardware);
        // It reads as on also when that cannot be told, so that it reads as on
        // afterwards says something only when it does not now.
        if pullup::is_on(&Hardware) {
            faults = faults.with(Faults::PULL_UP);
        }
        if !faults.is_none() {
            // The logic refuses the `attach`, and nothing is connected.
            let _ = self.give(Input::Fault(faults), None);
            return;
        }
        let driver = pullup::Driver::new(library, &reports, &Hardware);
        let (mut keyboard, endpoint) = device::connect(driver, &mut memory);
        let mut connected = Connected::new(&reports, endpoint);
        let is_on = Input::PullUp(pullup::is_on(&Hardware));
        if self.give(is_on, Some(&mut connected)).is_break() {
            return;
        }
        let until_off = async {
            while self.pass(Some(&mut connected)).is_continue() {
                Timer::after(PASS).await;
            }
        };
        select(keyboard.run(), until_off).await;
    }

    /// Gives the logic all that happened since the last pass, and the host the
    /// next answer. Breaks when the keyboard is to be connected, or when it is
    /// disconnected.
    fn pass(&mut self, mut connected: Option<&mut Connected<'_>>) -> ControlFlow<()> {
        MAIN_LOOP.runs();
        watchdog::feed(&Hardware, WATCHDOG_US as u32);
        self.give(
            Input::Fault(watchdog::faults(&Hardware)),
            connected.as_deref_mut(),
        )?;
        let is_on = Input::PullUp(pullup::is_on(&Hardware));
        self.give(is_on, connected.as_deref_mut())?;
        if let Some(connected) = connected.as_deref_mut() {
            for input in connected.look() {
                self.give(input, Some(&mut *connected))?;
            }
            while let Some(input) = connected.event() {
                self.give(input, Some(&mut *connected))?;
            }
        }
        while let Some(frame) = self.serial.receive() {
            let input = match frame {
                Ok((sequence, command)) => Input::Command(sequence, command),
                Err(_) => Input::BadFrame,
            };
            self.give(input, connected.as_deref_mut())?;
        }
        self.give(Input::Tick, connected)?;
        self.serial.send(|| self.injector.next_answer());
        ControlFlow::Continue(())
    }

    /// Gives the logic one thing that happened, and carries out what it asks
    /// for.
    fn give(
        &mut self,
        mut input: Input,
        mut connected: Option<&mut Connected<'_>>,
    ) -> ControlFlow<()> {
        let mut flow = ControlFlow::Continue(());
        while let Some(output) = self.injector.handle(now(), input) {
            let next = match (output, &mut connected) {
                (Output::Connect, None) => return ControlFlow::Break(()),
                (Output::Disconnect, keyboard) => {
                    pullup::off(&Hardware);
                    if keyboard.is_some() {
                        flow = ControlFlow::Break(());
                    }
                    Some(Input::PullUp(pullup::is_on(&Hardware)))
                }
                (Output::Submit { ticket, report }, Some(keyboard)) => {
                    keyboard.submit(ticket, report)
                }
                (Output::TakeBack { ticket }, Some(keyboard)) => keyboard.take_back(ticket),
                // The pull-up did not go off, or the logic asks for what cannot
                // be.
                _ => restart(Reset::Fault),
            };
            match next {
                Some(next) => input = next,
                None => break,
            }
        }
        flow
    }
}
