//! The keyboard as a board finds it, with a USB driver that hands the requests
//! of the board to the USB stack.

use std::cell::RefCell;
use std::collections::{BTreeMap, VecDeque};
use std::future::pending;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

use embassy_usb::driver::{
    Bus, ControlPipe, Driver, Endpoint, EndpointAddress, EndpointAllocError, EndpointError,
    EndpointIn, EndpointInfo, EndpointOut, EndpointType, Event, Unsupported,
};
use injector_chip::KEYBOARD;
use injector_chip::device::{Memory, connect};

/// What the board does, in its order.
enum Act {
    Reset,
    /// A SETUP packet, and the data that follows it.
    Ask([u8; 8], &'static [u8]),
}

/// What the keyboard gave to one request; `None` when it refused.
type Answer = Option<Vec<u8>>;

#[derive(Default)]
struct Board {
    acts: RefCell<VecDeque<Act>>,
    answers: RefCell<Vec<Answer>>,
    data: RefCell<Vec<u8>>,
    enabled: RefCell<Vec<(u8, bool)>>,
}

impl Board {
    /// Connects a keyboard, and gives its answers to `acts`.
    fn sees(acts: impl IntoIterator<Item = Act>) -> Board {
        let board = Board::default();
        board.acts.borrow_mut().extend(acts);
        board.meets_a_keyboard();
        assert!(board.acts.borrow().is_empty());
        board
    }

    fn meets_a_keyboard(&self) {
        let mut memory = Memory::new();
        let (mut keyboard, endpoint) = connect(Library(self), &mut memory);
        assert_eq!(u8::from(endpoint.info().addr), KEYBOARD);
        let run = pin!(keyboard.run());
        let Poll::Pending = run.poll(&mut Context::from_waker(Waker::noop()));
    }

    /// The answers to these requests, none of which sends data.
    fn asks(requests: impl IntoIterator<Item = [u8; 8]>) -> Vec<Answer> {
        Board::sees(requests.into_iter().map(|setup| Act::Ask(setup, &[])))
            .answers
            .take()
    }
}

struct Library<'b>(&'b Board);

struct Wire<'b> {
    board: &'b Board,
    has_power: bool,
}

struct Pipe {
    info: EndpointInfo,
}

impl<'b> Driver<'b> for Library<'b> {
    type EndpointOut = Pipe;
    type EndpointIn = Pipe;
    type ControlPipe = Library<'b>;
    type Bus = Wire<'b>;

    fn alloc_endpoint_out(
        &mut self,
        _: EndpointType,
        _: Option<EndpointAddress>,
        _: u16,
        _: u8,
    ) -> Result<Pipe, EndpointAllocError> {
        Err(EndpointAllocError)
    }

    fn alloc_endpoint_in(
        &mut self,
        ep_type: EndpointType,
        address: Option<EndpointAddress>,
        max_packet_size: u16,
        interval_ms: u8,
    ) -> Result<Pipe, EndpointAllocError> {
        Ok(Pipe {
            info: EndpointInfo {
                addr: address.ok_or(EndpointAllocError)?,
                ep_type,
                max_packet_size,
                interval_ms,
            },
        })
    }

    fn start(self, _: u16) -> (Self::Bus, Self::ControlPipe) {
        let wire = Wire {
            board: self.0,
            has_power: false,
        };
        (wire, self)
    }
}

impl Endpoint for Pipe {
    fn info(&self) -> &EndpointInfo {
        &self.info
    }

    async fn wait_enabled(&mut self) {}
}

impl EndpointIn for Pipe {
    async fn write(&mut self, _: &[u8]) -> Result<(), EndpointError> {
        Ok(())
    }
}

impl EndpointOut for Pipe {
    async fn read(&mut self, _: &mut [u8]) -> Result<usize, EndpointError> {
        pending().await
    }
}

impl Bus for Wire<'_> {
    async fn enable(&mut self) {}

    async fn disable(&mut self) {}

    async fn poll(&mut self) -> Event {
        if !std::mem::replace(&mut self.has_power, true) {
            return Event::PowerDetected;
        }
        let reset = |act: &mut Act| matches!(act, Act::Reset);
        let next = self.board.acts.borrow_mut().pop_front_if(reset);
        if next.is_none() {
            pending().await
        }
        Event::Reset
    }

    fn endpoint_set_enabled(&mut self, endpoint: EndpointAddress, enabled: bool) {
        let mut seen = self.board.enabled.borrow_mut();
        seen.push((endpoint.into(), enabled));
    }

    fn endpoint_set_stalled(&mut self, _: EndpointAddress, _: bool) {}

    fn endpoint_is_stalled(&mut self, _: EndpointAddress) -> bool {
        false
    }

    async fn remote_wakeup(&mut self) -> Result<(), Unsupported> {
        Err(Unsupported)
    }
}

impl ControlPipe for Library<'_> {
    fn max_packet_size(&self) -> usize {
        64
    }

    async fn setup(&mut self) -> [u8; 8] {
        let asks = |act: &mut Act| matches!(act, Act::Ask(..));
        let next = self.0.acts.borrow_mut().pop_front_if(asks);
        let Some(Act::Ask(setup, data)) = next else {
            pending().await
        };
        self.0.data.replace(data.to_vec());
        setup
    }

    async fn data_out(
        &mut self,
        buffer: &mut [u8],
        _: bool,
        _: bool,
    ) -> Result<usize, EndpointError> {
        let data = self.0.data.take();
        buffer[..data.len()].copy_from_slice(&data);
        Ok(data.len())
    }

    async fn data_in(&mut self, data: &[u8], _: bool, last: bool) -> Result<(), EndpointError> {
        self.0.data.borrow_mut().extend_from_slice(data);
        if last {
            let data = self.0.data.take();
            self.0.answers.borrow_mut().push(Some(data));
        }
        Ok(())
    }

    async fn accept(&mut self) {
        self.0.answers.borrow_mut().push(Some(Vec::new()));
    }

    async fn reject(&mut self) {
        self.0.answers.borrow_mut().push(None);
    }

    async fn accept_set_address(&mut self, _: u8) {
        self.accept().await;
    }
}

const SET_CONFIGURATION: [u8; 8] = [0x00, 9, 1, 0, 0, 0, 0, 0];
const GET_PROTOCOL: [u8; 8] = [0xa1, 3, 0, 0, 0, 0, 1, 0];
const SET_BOOT_PROTOCOL: [u8; 8] = [0x21, 0x0b, 0, 0, 0, 0, 0, 0];

/// GET_DESCRIPTOR of up to 255 bytes.
fn describe(recipient: u8, descriptor: u8, number: u8) -> [u8; 8] {
    [0x80 | recipient, 6, number, descriptor, 0, 0, 255, 0]
}

#[test]
fn the_board_finds_a_boot_keyboard() {
    let answers = Board::asks([describe(0, 1, 0), describe(0, 2, 0)]);
    let device = [
        18, 1, // a device descriptor
        0x00, 0x02, // USB 2.0
        0, 0, 0,  // the class is that of the interface
        64, // bytes in a control packet
        0x09, 0x12, 0x01, 0x00, // pid.codes, for tests
        0x10, 0x00, // release 0.1
        0, 2, 0, // only the product has a name
        1, // configuration
    ];
    let configuration = [
        9, 2, 34, 0, 1, 1, 0, 0xc0, 0, // configuration 1, which takes no power
        9, 4, 0, 0, 1, 3, 1, 1, 0, // interface 0: HID, boot, keyboard
        9, 0x21, 0x11, 0x01, 0, 1, 0x22, 64, 0, // HID 1.11 with 64 bytes on the reports
        7, 5, 0x81, 3, 8, 0, 1, // 1 IN, interrupt, 8 bytes, every millisecond
    ];
    assert_eq!(
        answers,
        [Some(device.to_vec()), Some(configuration.to_vec())]
    );
}

#[test]
fn the_board_can_read_what_a_report_means() {
    let answers = Board::asks([describe(1, 0x22, 0), describe(1, 0x21, 0)]);
    let reports = answers[0].as_deref().unwrap();
    assert_eq!(reports.len(), 64);
    // Usage 6 of the generic desktop page, a keyboard, and one collection.
    assert_eq!(reports[..6], [0x05, 0x01, 0x09, 0x06, 0xa1, 0x01]);
    assert_eq!(reports[63], 0xc0);
    // Each input and output with the items that count for it (HID 1.11, section
    // 6.2.2). Every item here has at most two bytes of data.
    let (mut items, mut fields) = (BTreeMap::new(), Vec::new());
    let mut at = 0;
    while at < reports.len() {
        let length = usize::from(reports[at] & 3);
        let value = reports[at + 1..][..length]
            .iter()
            .rev()
            .fold(0, |value, byte| value << 8 | u32::from(*byte));
        let item = reports[at] & !3;
        if matches!(item, 0x80 | 0x90) {
            // The usages count for one field only.
            let usages = [items.remove(&0x18), items.remove(&0x28)];
            let others = [0x04, 0x14, 0x24, 0x94, 0x74].map(|item| items[&item]);
            fields.push((item, value, usages, others));
        } else {
            items.insert(item, value);
        }
        at += 1 + length;
    }
    let none = [None, None];
    assert_eq!(
        fields,
        [
            // Page, least and greatest value, how many, and bits for each. The
            // modifiers: variables, of the page of the keys.
            (0x80, 2, [Some(0xe0), Some(0xe7)], [7, 0, 1, 8, 1]),
            // Constants fill up a byte.
            (0x80, 1, none, [7, 0, 1, 1, 8]),
            (0x90, 2, [Some(1), Some(5)], [8, 0, 1, 5, 1]),
            (0x90, 1, none, [8, 0, 1, 1, 3]),
            // The keys: an array.
            (0x80, 0, [Some(0), Some(0xff)], [7, 0, 0xff, 6, 8]),
        ]
    );
    // The HID descriptor is the one inside the configuration.
    assert_eq!(
        answers[1].as_deref(),
        Some(&[9, 0x21, 0x11, 0x01, 0, 1, 0x22, 64, 0][..])
    );
}

#[test]
fn the_board_can_read_the_name_of_the_product() {
    let answers = Board::asks([describe(0, 3, 2)]);
    let text = answers[0].as_deref().unwrap();
    assert_eq!(usize::from(text[0]), text.len());
    let units: Vec<u16> = text[2..]
        .chunks(2)
        .map(|unit| u16::from_le_bytes([unit[0], unit[1]]))
        .collect();
    assert_eq!(String::from_utf16(&units).unwrap(), "kyto key injector");
}

#[test]
fn a_configured_keyboard_has_its_endpoint_enabled() {
    let board = Board::sees([Act::Reset, Act::Ask(SET_CONFIGURATION, &[])]);
    assert_eq!(*board.enabled.borrow(), [(KEYBOARD, true)]);
}

#[test]
fn the_requests_of_a_boot_keyboard_are_answered() {
    let done = Some(Vec::new());
    let answers = Board::asks([
        // SET_IDLE without a repetition, for all reports and for one.
        [0x21, 0x0a, 0, 0, 0, 0, 0, 0],
        [0x21, 0x0a, 1, 0, 0, 0, 0, 0],
        // GET_IDLE.
        [0xa1, 2, 0, 0, 0, 0, 1, 0],
        GET_PROTOCOL,
        SET_BOOT_PROTOCOL,
        GET_PROTOCOL,
        [0x21, 0x0b, 1, 0, 0, 0, 0, 0],
        GET_PROTOCOL,
    ]);
    assert_eq!(
        answers,
        [
            done.clone(),
            done.clone(),
            Some(vec![0]),
            Some(vec![1]),
            done.clone(),
            Some(vec![0]),
            done,
            Some(vec![1]),
        ]
    );
}

#[test]
fn the_board_can_set_the_leds() {
    let set_leds = [0x21, 9, 0, 2, 0, 0, 1, 0];
    let board = Board::sees([Act::Ask(set_leds, &[0b10])]);
    assert_eq!(*board.answers.borrow(), [Some(Vec::new())]);
    // No byte, more than one, another report, and one of another kind.
    let less = [0x21, 9, 0, 2, 0, 0, 0, 0];
    let more = [0x21, 9, 0, 2, 0, 0, 2, 0];
    let other = [0x21, 9, 1, 2, 0, 0, 1, 0];
    let feature = [0x21, 9, 0, 3, 0, 0, 1, 0];
    let board = Board::sees([
        Act::Ask(less, &[]),
        Act::Ask(more, &[0b10, 0]),
        Act::Ask(other, &[0b10]),
        Act::Ask(feature, &[0b10]),
    ]);
    assert_eq!(*board.answers.borrow(), [None, None, None, None]);
}

#[test]
fn a_bus_reset_brings_the_report_protocol_back() {
    let board = Board::sees([
        Act::Ask(SET_BOOT_PROTOCOL, &[]),
        Act::Reset,
        Act::Ask(GET_PROTOCOL, &[]),
    ]);
    assert_eq!(board.answers.borrow()[1], Some(vec![1]));
}

#[test]
fn what_would_send_keys_without_a_word_is_refused() {
    let refused = Board::asks([
        // GET_REPORT.
        [0xa1, 1, 0, 1, 0, 0, 8, 0],
        // SET_IDLE with a repetition every 500 ms, and every 4 ms.
        [0x21, 0x0a, 0, 125, 0, 0, 0, 0],
        [0x21, 0x0a, 0, 1, 0, 0, 0, 0],
        // A protocol, a descriptor and an interface that there is none of.
        [0x21, 0x0b, 2, 0, 0, 0, 0, 0],
        describe(1, 0x23, 0),
        describe(1, 0x22, 1),
        describe(1, 0x21, 1),
        [0xa1, 3, 0, 0, 1, 0, 1, 0],
        [0x21, 0x0b, 0, 0, 1, 0, 0, 0],
        // The same of the device and of an endpoint.
        [0xa0, 3, 0, 0, 0, 0, 1, 0],
        [0x22, 0x0b, 0, 0, 0, 0, 0, 0],
    ]);
    assert_eq!(refused, vec![None; 11]);
}
