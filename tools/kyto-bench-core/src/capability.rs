//! What a bench can do and what an entry of a run plan needs, by the names
//! that both share (`docs/bench/formats.md`, capability names). No document
//! declares either: they follow from the documents that a run uses.

use crate::board::{Board, BootMethod, DeliveryMethod, Level};
use crate::document::named_enum;
use crate::instance::{CaptureParameters, Instance, Parameters, SetBy};
use crate::plan::Entry;
use crate::roles::Role;
use crate::steps::{Action, Comparison};

/// The version of the list of names. A later one adds names.
pub const VERSION: u32 = 1;

named_enum! {
    /// Something that a bench can do, in the order of the list.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
    pub enum Capability {
        /// Switches the supply and confirms it with readings.
        PowerCycle = "power_cycle",
        /// Records the serial console and sends bytes to it.
        SerialConsole = "serial_console",
        /// Serves the board a payload over TFTP.
        NetworkBoot = "network_boot",
        /// Hands a payload to a board that waits for one over USB.
        UsbBoot = "usb_boot",
        /// Presses keys and tells when the board took each report.
        KeyInput = "key_input",
        /// Captures the frames that the board shows.
        DisplayCapture = "display_capture",
        /// Captures them bit for bit.
        DisplayExact = "display_exact",
        /// Measures the supply over a stretch of a cold boot.
        SupplyMeasurement = "supply_measurement",
    }
}

/// What the bench of `instance` can do with a board of `board`, in the order
/// of the list.
pub fn of_bench(board: &Board, instance: &Instance) -> Vec<Capability> {
    let has = |role| instance.devices().device(role).is_some();
    held(board, instance.parameters(), has)
}

/// What a bench can do that has the `parameters` and the roles that `has`
/// names.
pub fn held(board: &Board, parameters: &Parameters, has: impl Fn(Role) -> bool) -> Vec<Capability> {
    let boots = |delivery| {
        let mut methods = board.boot_methods.iter();
        methods.any(|method| method.delivery == delivery && reaches(parameters, method))
    };
    let holds = |capability: &Capability| match capability {
        Capability::PowerCycle | Capability::SerialConsole => true,
        Capability::NetworkBoot => boots(DeliveryMethod::Tftp),
        Capability::UsbBoot => has(Role::UsbLoader) && boots(DeliveryMethod::Usb),
        Capability::KeyInput => has(Role::Input),
        Capability::DisplayCapture => has(Role::Capture),
        Capability::DisplayExact => parameters
            .capture
            .as_ref()
            .is_some_and(CaptureParameters::is_lossless),
        Capability::SupplyMeasurement => !parameters.meters.is_empty(),
    };
    Capability::ALL.into_iter().filter(holds).collect()
}

/// Whether every signal that `method` names can have its level: the tool
/// sets it, or the hand set it to that level.
fn reaches(parameters: &Parameters, method: &BootMethod) -> bool {
    method
        .signals
        .iter()
        .all(|(name, level): (&String, &Level)| {
            let mut states = parameters.board_state.iter();
            states.any(|state| {
                let level = state.set_by == SetBy::Tool || state.stated == Some(*level);
                &state.signal == name && level
            })
        })
}

/// What `entry` needs of a bench for `board`, in the order of the list.
pub fn of_entry(entry: &Entry, board: &Board) -> Vec<Capability> {
    let delivery = board
        .boot_method(&entry.boot_method)
        .map(|method| method.delivery);
    let step = |needs: fn(&Action) -> bool| entry.steps().iter().any(|step| needs(&step.action));
    let exact = |action: &Action| {
        matches!(action, Action::ExpectRegion(expect)
            if matches!(expect.comparison, Comparison::Exact { .. }))
    };
    let needs = |capability: &Capability| match capability {
        Capability::PowerCycle | Capability::SerialConsole => true,
        Capability::NetworkBoot => delivery == Some(DeliveryMethod::Tftp),
        Capability::UsbBoot => delivery == Some(DeliveryMethod::Usb),
        Capability::KeyInput => step(|action| matches!(action, Action::Inject(_))),
        Capability::DisplayCapture => step(|action| matches!(action, Action::ExpectRegion(_))),
        Capability::DisplayExact => step(exact),
        Capability::SupplyMeasurement => !entry.measure.is_empty(),
    };
    Capability::ALL.into_iter().filter(needs).collect()
}
