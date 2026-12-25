//! The USB keyboard that the board sees: a boot keyboard, so that a board can
//! use it with and without its report descriptor.
//!
//! The sections named here are those of the Device Class Definition for HID
//! 1.11.

use embassy_usb::control::{InResponse, OutResponse, Recipient, Request, RequestType};
use embassy_usb::driver::Driver;
use embassy_usb::{Builder, Config, Handler, UsbDevice, UsbVersion};

use crate::KEYBOARD;

/// Test numbers of pid.codes. Others use them too, and they are for use inside a
/// workshop only: no device with them is sold or given away. The manifest of the
/// images says so as well.
const VENDOR: u16 = 0x1209;
const PRODUCT: u16 = 0x0001;

/// The bytes of a report: the modifiers, a zero and six keys.
const REPORT: u16 = 8;

/// The board asks for a report every millisecond.
const INTERVAL_MS: u8 = 1;

/// Sections 4.1 to 4.3: the class, the boot interface and the keyboard.
const HID: u8 = 3;
const BOOT_INTERFACE: u8 = 1;
const BOOT_KEYBOARD: u8 = 1;

/// Section 7.1.
const HID_DESCRIPTOR: u8 = 0x21;
const REPORT_DESCRIPTOR: u8 = 0x22;

/// Section 7.2.
const GET_IDLE: u8 = 0x02;
const GET_PROTOCOL: u8 = 0x03;
const SET_REPORT: u8 = 0x09;
const SET_IDLE: u8 = 0x0a;
const SET_PROTOCOL: u8 = 0x0b;

/// Section 7.2.5: the other one is 0, the boot protocol.
const REPORT_PROTOCOL: u8 = 1;

/// Section 7.2.1: the output report, which has no number.
const LEDS: u16 = 0x0200;

/// Appendix B.1.
const REPORTS: [u8; 64] = [
    0x05, 0x01, 0x09, 0x06, 0xa1, 0x01, // a keyboard:
    0x75, 0x01, 0x95, 0x08, 0x05, 0x07, 0x19, 0xe0, 0x29, 0xe7, // eight modifiers,
    0x15, 0x00, 0x25, 0x01, 0x81, 0x02, // each on or off,
    0x95, 0x01, 0x75, 0x08, 0x81, 0x01, // a byte without a meaning,
    0x95, 0x05, 0x75, 0x01, 0x05, 0x08, 0x19, 0x01, 0x29, 0x05, 0x91, 0x02, // five LEDs
    0x95, 0x01, 0x75, 0x03, 0x91, 0x01, // in a byte,
    0x95, 0x06, 0x75, 0x08, 0x15, 0x00, 0x26, 0xff, 0x00, // and six keys,
    0x05, 0x07, 0x19, 0x00, 0x29, 0xff, 0x81, 0x00, // each any usage
    0xc0,
];

/// Section 6.2.1: version 1.11, no country, and one descriptor of the reports.
const CLASS: [u8; 9] = [
    9,
    HID_DESCRIPTOR,
    0x11,
    0x01,
    0,
    1,
    REPORT_DESCRIPTOR,
    REPORTS.len() as u8,
    0,
];

/// What the USB stack needs while the keyboard is connected.
pub struct Memory {
    /// The descriptors of the configuration, its interface, the class and its
    /// endpoint.
    configuration: [u8; 34],
    control: [u8; 64],
    requests: Requests,
}

impl Memory {
    pub const fn new() -> Memory {
        Memory {
            configuration: [0; 34],
            control: [0; 64],
            requests: Requests::new(),
        }
    }
}

impl Default for Memory {
    fn default() -> Memory {
        Memory::new()
    }
}

/// Sets the keyboard up with this driver, which connects it: the USB stack
/// calls `Driver::start`. Returns what answers the board, and the endpoint for
/// the reports.
pub fn connect<'d, D: Driver<'d>>(
    driver: D,
    memory: &'d mut Memory,
) -> (UsbDevice<'d, D>, D::EndpointIn) {
    let mut config = Config::new(VENDOR, PRODUCT);
    config.product = Some("kyto key injector");
    config.bcd_usb = UsbVersion::Two;
    // The class is that of the interface.
    config.device_class = 0;
    config.device_sub_class = 0;
    config.device_protocol = 0;
    config.composite_with_iads = false;
    // The 5 V wire of its cable is cut.
    config.self_powered = true;
    config.max_power = 0;
    let Memory {
        configuration,
        control,
        requests,
    } = memory;
    let mut builder = Builder::new(driver, config, configuration, &mut [], &mut [], control);
    builder.handler(requests);
    let mut function = builder.function(HID, BOOT_INTERFACE, BOOT_KEYBOARD);
    let mut interface = function.interface();
    let mut setting = interface.alt_setting(HID, BOOT_INTERFACE, BOOT_KEYBOARD, None);
    setting.descriptor(HID_DESCRIPTOR, &CLASS[2..]);
    let endpoint = setting.endpoint_interrupt_in(Some(KEYBOARD.into()), REPORT, INTERVAL_MS);
    drop(function);
    (builder.build(), endpoint)
}

/// The requests of the class. A key reaches the board only by a report that
/// the injector gives word on, so the keyboard neither answers GET_REPORT nor
/// repeats a report by itself, though HID 1.11 asks both of every boot keyboard
/// (section 7.2 and appendix G).
struct Requests {
    protocol: u8,
}

impl Requests {
    const fn new() -> Requests {
        Requests {
            protocol: REPORT_PROTOCOL,
        }
    }
}

impl Handler for Requests {
    /// Section 7.2.6 and appendix F.3: the board finds the report protocol
    /// after it reset the bus.
    fn reset(&mut self) {
        *self = Requests::new();
    }

    fn control_in<'a>(
        &'a mut self,
        request: Request,
        buffer: &'a mut [u8],
    ) -> Option<InResponse<'a>> {
        if (request.recipient, request.index) != (Recipient::Interface, 0) {
            return None;
        }
        let [descriptor, number] = request.value.to_be_bytes();
        let byte = match (request.request_type, request.request) {
            (RequestType::Standard, Request::GET_DESCRIPTOR) => {
                return match (descriptor, number) {
                    (HID_DESCRIPTOR, 0) => Some(InResponse::Accepted(&CLASS)),
                    (REPORT_DESCRIPTOR, 0) => Some(InResponse::Accepted(&REPORTS)),
                    _ => None,
                };
            }
            (RequestType::Class, GET_PROTOCOL) => self.protocol,
            // Reports come only when a key changes.
            (RequestType::Class, GET_IDLE) => 0,
            _ => return None,
        };
        buffer[0] = byte;
        Some(InResponse::Accepted(&buffer[..1]))
    }

    fn control_out(&mut self, request: Request, data: &[u8]) -> Option<OutResponse> {
        if (request.request_type, request.recipient, request.index)
            != (RequestType::Class, Recipient::Interface, 0)
        {
            return None;
        }
        match (request.request, request.value) {
            // The upper byte is the time after which a report comes again.
            (SET_IDLE, 0..=0xff) => {}
            (SET_PROTOCOL, protocol @ (0 | 1)) => self.protocol = protocol as u8,
            // There is no LED to light.
            (SET_REPORT, LEDS) if data.len() == 1 => {}
            _ => return None,
        }
        Some(OutResponse::Accepted)
    }
}
