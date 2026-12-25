//! The fields that hold one of a few values, and the byte for each value.

/// Declares an enum whose values each have a byte on the line.
macro_rules! codes {
    ($(#[$about:meta])* $name:ident { $($(#[$doc:meta])* $value:ident = $code:literal,)+ }) => {
        $(#[$about])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
        pub enum $name { $($(#[$doc])* $value = $code,)+ }

        impl $name {
            /// Every value, in the order of their bytes.
            pub const ALL: &'static [$name] = &[$($name::$value),+];

            /// The byte for this value.
            pub const fn code(self) -> u8 {
                self as u8
            }

            /// The value of a byte, if it has one.
            pub const fn from_code(code: u8) -> Option<$name> {
                match code {
                    $($code => Some($name::$value),)+
                    _ => None,
                }
            }
        }
    };
}

codes! {
    /// The commands, without their fields.
    CommandKind {
        Identify = 0x01,
        Status = 0x02,
        Open = 0x03,
        Attach = 0x04,
        Keys = 0x05,
        Beat = 0x06,
        Detach = 0x07,
    }
}

codes! {
    /// Why a command was refused.
    Reason {
        /// No session is open: after a reset, a `detach` or a lapse.
        NoSession = 1,
        /// The number is not that of the open session.
        OtherSession = 2,
        /// The keyboard is connected already.
        Attached = 3,
        /// The keyboard is not connected.
        Detached = 4,
        /// USB is not [`Usb::Configured`].
        NotConfigured = 5,
        /// A report waits to be taken.
        Busy = 6,
        /// The report holds a usage that is no key, a key twice, or a gap.
        BadKeys = 7,
        /// The keyboard is being disconnected.
        Releasing = 8,
        /// The injector found a fault in itself, so it does not connect.
        Fault = 9,
        /// The number zero is no session.
        BadSession = 10,
        /// The keyboard was disconnected too short a time ago.
        TooSoon = 11,
    }
}

codes! {
    /// Why it is not known that the board took a report.
    Why {
        /// The time was over, the bus ran, and the report still waited: the
        /// board did not ask for it. With every other value the injector
        /// cannot tell.
        NotAsked = 0,
        /// The board reset the bus in between.
        BusReset = 1,
        /// The board configured the keyboard again or took the configuration
        /// away, or halted its endpoint or asked to end a halt.
        Reconfigured = 2,
        /// The time was over, and the bus did not run at some time since the
        /// report was given to the USB controller.
        BusStopped = 3,
        /// The injector found a fault in itself.
        ControllerFault = 4,
        /// The report went out, and no acknowledgment of it arrived: the board
        /// may have it. Also said of the next report that the board
        /// acknowledges, because it may drop that one as a repetition.
        Unacknowledged = 5,
    }
}

codes! {
    /// Why the keyboard was disconnected.
    Cause {
        /// A `detach` asked for it.
        Asked = 1,
        /// The host gave no sign of life.
        Lapse = 2,
        /// The injector found a fault in itself.
        Fault = 3,
    }
}

codes! {
    /// What is known of the keys when the keyboard was disconnected.
    Release {
        /// No key was held and no report waited.
        NoneHeld = 0,
        /// The board took a report without keys.
        Confirmed = 1,
        /// Keys were held or a report waited, and it is not known that the
        /// board took a report without keys.
        NotConfirmed = 2,
    }
}

codes! {
    /// How far the board got with the keyboard.
    Usb {
        /// The pull-up is off.
        Detached = 0,
        /// An `attach` was accepted, and the board has not reset the bus since.
        Attached = 1,
        /// The board reset the bus, took the configuration away or halted the
        /// endpoint of the keyboard.
        Reset = 2,
        /// The board configured the keyboard, which can send reports.
        Configured = 3,
    }
}

codes! {
    /// Whether the board keeps the bus running.
    Frames {
        /// No frame came for some time.
        Stopped = 0,
        /// Frames come.
        Running = 1,
        /// The bus is suspended.
        Suspended = 2,
    }
}

codes! {
    /// Why the injector started.
    Reset {
        Unknown = 0,
        /// Power came on.
        PowerOn = 1,
        /// The supply of the chip fell too low.
        BrownOut = 2,
        /// The RUN pin.
        RunPin = 3,
        /// A debugger.
        Debugger = 4,
        /// The watchdog ran out.
        Watchdog = 5,
        /// The firmware found a fault and restarted the chip.
        Fault = 6,
        /// The boot ROM started it, as after a UF2 file was copied.
        BootRom = 7,
        /// The main loop hung and the interrupt that watches it restarted the
        /// chip.
        Hang = 8,
    }
}

codes! {
    /// The firmware that answers.
    Product {
        KeyInjector = 1,
    }
}

codes! {
    /// The chip that it runs on.
    Chip {
        Rp2040 = 1,
        Rp2350 = 2,
    }
}

/// The faults that the injector found in itself since its start, one bit each.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Faults(u8);

impl Faults {
    pub const NONE: Faults = Faults(0);
    /// A register that tunes the USB lines does not hold its value: that of the
    /// line states or that of the pull-downs.
    pub const LINE_STATE: Faults = Faults(1);
    /// The watchdog would not reset the parts that it must.
    pub const WATCHDOG_SCOPE: Faults = Faults(1 << 1);
    /// The watchdog would stop for a debugger.
    pub const WATCHDOG_PAUSE: Faults = Faults(1 << 2);
    /// The pull-up does not read back as it was set.
    pub const PULL_UP: Faults = Faults(1 << 3);
    /// The USB controller says that its own state machine hung, did not leave the
    /// endpoint of the keyboard alone in time, or is not as it was set.
    pub const CONTROLLER: Faults = Faults(1 << 4);

    const ALL: u8 = (1 << 5) - 1;

    pub const fn is_none(self) -> bool {
        self.0 == 0
    }

    pub const fn with(self, others: Faults) -> Faults {
        Faults(self.0 | others.0)
    }

    pub const fn contains(self, others: Faults) -> bool {
        self.0 & others.0 == others.0
    }

    pub const fn code(self) -> u8 {
        self.0
    }

    pub const fn from_code(code: u8) -> Option<Faults> {
        if code & !Faults::ALL == 0 {
            Some(Faults(code))
        } else {
            None
        }
    }
}
