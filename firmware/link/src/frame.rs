//! Frames: a packet with its CRC, without zeros, and the zero that ends it.

use crate::packet::{Packet, Reader, Writer};

/// The most bytes of a frame, its zero included.
pub const MAX_FRAME: usize = 160;

/// Why a frame was dropped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum FrameError {
    /// It has more than [`MAX_FRAME`] bytes.
    TooLong,
    /// Its zeros cannot be put back.
    Stuffing,
    /// It has no room for a kind, a sequence number and a CRC.
    TooShort,
    /// The CRC is another.
    Crc,
    /// No packet of this direction has this kind.
    Kind,
    /// The packet is shorter or longer than its kind.
    Length,
    /// A field holds a value without a meaning.
    Field,
}

/// Writes `packet` with the number `sequence` to the start of `frame`; returns
/// the bytes to send, the zero included.
pub fn encode<'a, P: Packet>(
    sequence: u16,
    packet: &P,
    frame: &'a mut [u8; MAX_FRAME],
) -> &'a [u8] {
    // The first byte stays free for the first mark of the stuffing.
    let mut writer = Writer::new(&mut frame[1..]);
    writer.byte(packet.kind());
    writer.bytes(&sequence.to_le_bytes());
    packet.write(&mut writer);
    let crc = crc(writer.written());
    writer.bytes(&crc.to_le_bytes());
    let end = 1 + writer.written().len();
    // Every zero becomes the distance to the next one, or to the end.
    let mut mark = 0;
    for at in 1..end {
        if frame[at] == 0 {
            frame[mark] = distance(mark, at);
            mark = at;
        }
    }
    frame[mark] = distance(mark, end);
    frame[end] = 0;
    &frame[..=end]
}

/// Reads a frame without its zero: the sequence number and the packet.
pub fn decode<P: Packet>(frame: &[u8]) -> Result<(u16, P), FrameError> {
    let mut packet = [0; MAX_FRAME];
    let packet = unstuff(frame, &mut packet)?;
    let Some((covered, sent)) = packet
        .split_last_chunk::<2>()
        .filter(|(covered, _)| covered.len() >= 3)
    else {
        return Err(FrameError::TooShort);
    };
    if crc(covered).to_le_bytes() != *sent {
        return Err(FrameError::Crc);
    }
    let mut reader = Reader::new(covered);
    let kind = reader.byte()?;
    let sequence = u16::from_le_bytes(reader.bytes()?);
    let packet = P::read(kind, &mut reader)?;
    reader.end()?;
    Ok((sequence, packet))
}

/// The distance between two places of a frame.
fn distance(from: usize, to: usize) -> u8 {
    const { assert!(MAX_FRAME < 0xff, "a distance does not fit in a byte") }
    (to - from) as u8
}

/// Puts the zeros back into `frame`. Every byte of the packet lies one place
/// before its place in the frame.
fn unstuff<'a>(frame: &[u8], packet: &'a mut [u8; MAX_FRAME]) -> Result<&'a [u8], FrameError> {
    if frame.len() >= MAX_FRAME {
        return Err(FrameError::TooLong);
    }
    let mut mark = 0;
    for (at, &byte) in frame.iter().enumerate() {
        if byte == 0 {
            return Err(FrameError::Stuffing);
        }
        let is_mark = at == mark;
        if is_mark {
            mark += usize::from(byte);
        }
        if at > 0 {
            packet[at - 1] = if is_mark { 0 } else { byte };
        }
    }
    if mark != frame.len() {
        return Err(FrameError::Stuffing);
    }
    Ok(&packet[..frame.len().saturating_sub(1)])
}

/// CRC-16/IBM-3740: the polynomial 0x1021, from 0xFFFF, the highest bit first.
fn crc(bytes: &[u8]) -> u16 {
    let mut crc = 0xffff;
    for &byte in bytes {
        crc ^= u16::from(byte) << 8;
        for _ in 0..8 {
            let carry = crc & 0x8000 != 0;
            crc <<= 1;
            if carry {
                crc ^= 0x1021;
            }
        }
    }
    crc
}

/// Finds the frames in the bytes of a serial line.
pub struct Receiver {
    frame: [u8; MAX_FRAME],
    /// The bytes since the last zero, of which only the first are kept.
    length: usize,
}

impl Receiver {
    pub const fn new() -> Receiver {
        Receiver {
            frame: [0; MAX_FRAME],
            length: 0,
        }
    }

    /// Takes the next byte of the line. A zero ends a frame, and gives its
    /// sequence number and its packet, or why it is dropped. Nothing between
    /// two zeros is no frame, so that a sender can end noise with a zero.
    pub fn push<P: Packet>(&mut self, byte: u8) -> Option<Result<(u16, P), FrameError>> {
        if byte != 0 {
            if let Some(place) = self.frame.get_mut(self.length) {
                *place = byte;
                self.length += 1;
            }
            return None;
        }
        let length = core::mem::take(&mut self.length);
        (length > 0).then(|| decode(&self.frame[..length]))
    }
}

impl Default for Receiver {
    fn default() -> Receiver {
        Receiver::new()
    }
}
