//! The packets that wait for the serial line.

use kyto_link::{Answer, Cause, Reply};

/// How many packets fit.
const PLACES: usize = 8;

/// How many places a command needs before it is looked at: one for its answer,
/// one for the word on a report or the answer to an `attach` that still comes,
/// and one for a `Detached` of each cause, which can come at any time.
const FOR_A_COMMAND: usize = 5;

type Entry = (u16, Answer);

/// The packets that wait, in the order in which they go out.
pub struct Outbox {
    entries: [Option<Entry>; PLACES],
    length: usize,
}

impl Outbox {
    pub const fn new() -> Outbox {
        Outbox {
            entries: [None; PLACES],
            length: 0,
        }
    }

    pub fn has_room_for_a_command(&self) -> bool {
        PLACES - self.length >= FOR_A_COMMAND
    }

    /// Puts a packet at its place. The word on a report goes before every other
    /// packet, since the time at which it reaches the host counts. A `Detached`
    /// takes the place of one of the same cause that still waits, so that a host
    /// that sends `detach` again and again fills no place.
    pub fn put(&mut self, sequence: u16, answer: Answer) {
        let entry = Some((sequence, answer));
        let (waiting, free) = self.entries.split_at_mut(self.length);
        if let Some(cause) = cause(&entry)
            && let Some(old) = waiting
                .iter_mut()
                .find(|old| self::cause(old) == Some(cause))
        {
            *old = entry;
            return;
        }
        // Never full: see `FOR_A_COMMAND`.
        let Some(place) = free.first_mut() else {
            debug_assert!(false, "no place for a packet");
            return;
        };
        *place = entry;
        let place = if is_word_on_a_report(&entry) {
            waiting
                .iter()
                .filter(|old| is_word_on_a_report(old))
                .count()
        } else {
            self.length
        };
        self.length += 1;
        self.entries[place..self.length].rotate_right(1);
    }

    pub fn take(&mut self) -> Option<Entry> {
        let entry = self.entries[0].take()?;
        self.entries[..self.length].rotate_left(1);
        self.length -= 1;
        Some(entry)
    }
}

fn is_word_on_a_report(entry: &Option<Entry>) -> bool {
    matches!(
        entry,
        Some((_, answer)) if matches!(answer.reply, Reply::Taken { .. } | Reply::NotTaken { .. })
    )
}

/// Why the keyboard was disconnected, if the packet says that it was.
fn cause(entry: &Option<Entry>) -> Option<Cause> {
    match entry {
        Some((
            _,
            Answer {
                reply: Reply::Detached { cause, .. },
                ..
            },
        )) => Some(*cause),
        _ => None,
    }
}
