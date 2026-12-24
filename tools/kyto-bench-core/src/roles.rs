//! The device roles of a bench and the quantities that confirm its supply.

use serde::{Deserialize, Serialize};

use crate::document::named_enum;

named_enum! {
    /// A device role of a bench, named as instance configurations name it:
    /// the four that every bench fills, then those that only version 2 has.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum Role {
        /// Switches the board's supply.
        Power = "power",
        /// Confirms the supply state with a reading of its own.
        PowerConfirmation = "power_confirmation",
        /// The board's serial console.
        Console = "console",
        /// Publishes payloads where the board reads them over TFTP.
        Delivery = "delivery",
        /// Presses keys on the board as a USB keyboard.
        Input = "input",
        /// Captures the board's display.
        Capture = "capture",
        /// Sets signals of the board.
        BootControl = "boot_control",
        /// Hands a payload over USB to a board that waits for one.
        UsbLoader = "usb_loader",
    }
}

impl Role {
    /// The roles that every bench fills.
    pub const REQUIRED: [Role; 4] = [
        Role::Power,
        Role::PowerConfirmation,
        Role::Console,
        Role::Delivery,
    ];

    /// Whether only version 2 of the instance configuration has the role.
    pub fn is_new(self) -> bool {
        self >= Role::Input
    }
}

/// A quantity of the supply that a meter reads and that confirms the supply
/// state, in micro-units: microvolts or microamperes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Quantity {
    SupplyVoltage,
    SupplyCurrent,
}
