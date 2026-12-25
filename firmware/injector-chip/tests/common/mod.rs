//! A chip of which only the registers are there. It keeps every write in its
//! order.

mod phy;

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;

use injector_chip::{Register, Registers};
use phy::Phy;

/// The bits of SIE_STATUS and of DEV_SM_WATCHDOG that writing a one clears
/// (section 12.7.5). The others of SIE_STATUS cannot be written.
const STATUS_CLEARED: u32 = 0xff8e_1800;
const FIRED: u32 = 1 << 20;
/// SIE_STATUS: some endpoint counted an error.
const ENDPOINT_ERROR: u32 = 1 << 23;

/// What happens to the chip by itself just before a register is read.
type Event = Box<dyn Fn(&Chip)>;

#[derive(Default)]
pub struct Chip {
    values: RefCell<BTreeMap<Register, u32>>,
    writes: RefCell<Vec<(Register, u32)>>,
    waited: Cell<u32>,
    waits: RefCell<Vec<(Option<Register>, u32)>>,
    /// The endpoints that the controller never leaves alone, as in EP_ABORT.
    pub busy: Cell<u32>,
    next: RefCell<Option<(Register, Event)>>,
    pub phy: Phy,
}

#[allow(dead_code, reason = "each test file uses a part")]
impl Chip {
    pub fn new(values: &[(Register, u32)]) -> Chip {
        let chip = Chip::default();
        for (register, value) in values {
            chip.set(*register, *value);
        }
        chip
    }

    pub fn get(&self, register: Register) -> u32 {
        *self.values.borrow().get(&register).unwrap_or(&0)
    }

    /// Sets a register as the hardware does.
    pub fn set(&self, register: Register, value: u32) {
        self.values.borrow_mut().insert(register, value);
    }

    /// The cycles that were waited for.
    pub fn waited(&self) -> u32 {
        self.waited.get()
    }

    /// The waits since the last call, each with the register that was written
    /// last before it. To be called before `writes`.
    pub fn waits(&self) -> Vec<(Option<Register>, u32)> {
        self.waits.take()
    }

    /// The writes since the last call.
    pub fn writes(&self) -> Vec<(Register, u32)> {
        self.writes.take()
    }

    /// Lets `event` happen just before `register` is read the next time.
    pub fn before(&self, register: Register, event: impl Fn(&Chip) + 'static) {
        *self.next.borrow_mut() = Some((register, Box::new(event)));
    }
}

impl Registers for Chip {
    fn read(&self, register: Register) -> u32 {
        let due = self
            .next
            .borrow()
            .as_ref()
            .is_some_and(|(at, _)| *at == register);
        if due {
            let (_, event) = self.next.take().unwrap();
            event(self);
        }
        assert!(self.arrives(register), "{register:?} is read in the reset");
        self.get(register)
    }

    fn write(&self, register: Register, value: u32) {
        self.writes.borrow_mut().push((register, value));
        if !self.arrives(register) {
            return;
        }
        let old = self.get(register);
        let new = match register {
            // The manual does not say whether the bit for the errors that are
            // counted goes while one is, nor whether an endpoint that is done
            // says so again while EP_ABORT holds it. This chip does the worse.
            Register::SerialStatus => {
                let counts = self.get(Register::TransmitErrors) | self.get(Register::ReceiveErrors);
                let kept = if counts == 0 { 0 } else { ENDPOINT_ERROR };
                old & !(value & STATUS_CLEARED & !kept)
            }
            Register::AbortDone => old & !value | self.get(Register::Abort) & !self.busy.get(),
            Register::TransmitErrors | Register::ReceiveErrors => old & !value,
            Register::StateWatchdog => (value & !FIRED) | (old & FIRED & !value),
            Register::UsbClock => self.clock(value),
            _ => value,
        };
        self.set(register, new);
        match register {
            // The tick generator says that it runs.
            Register::TickControl => self.set(register, value | (value & 1) << 1),
            Register::Abort => {
                let done = value & !self.busy.get();
                self.set(Register::AbortDone, self.get(Register::AbortDone) | done);
            }
            Register::Reset if value & 1 << 28 != 0 => self.reset_controller(),
            Register::MainControl
            | Register::SerialControl
            | Register::Muxing
            | Register::PhyOverride => self.ask(),
            _ => {}
        }
    }

    fn wait(&self, cycles: u32) {
        self.waited.set(self.waited.get() + cycles);
        let last = self.writes.borrow().last().map(|(register, _)| *register);
        self.waits.borrow_mut().push((last, cycles));
        self.clock_goes_on(cycles);
    }
}
