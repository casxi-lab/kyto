# Firmware requirements

This page states what the decisions of the firmware in
[`firmware/`](../../firmware) must do, and what its serial link must do. So far
these are those of the [key injector](injector.md). The
[contract](contract.md) names the tests of each requirement.

A requirement is named by the prefix of its group, `-R` and two digits: `LINK`
for the frames of the serial link, `INJ` for the decisions of the injector. Each
group is numbered from `R01`. An id is never renumbered or given to another
requirement.

Every requirement is shown so far by tests on the host: examples, and fuzz tests
that make a fixed number of cases from a fixed seed. The tests give the time and
what the chip and the board do; nothing in them sleeps or reads a clock. No test
is a run on a chip. What only a chip can show is in the contract's
[open obligations](contract.md#open-obligations).

## The serial link

### LINK-R01

**A frame has one packet and a packet has one frame.** A frame that is read
gives back exactly its bytes when its packet is written again. A field that
holds a value without a meaning makes the frame wrong.

### LINK-R02

**No bytes on the line break the reader.** Whatever comes, the reader neither
panics nor stops, and after the next zero it reads the next right frame. A
wrong frame is dropped with its reason and gives no packet.

### LINK-R03

**A frame fits.** Every frame has at most 160 bytes, and every one but that of
`identity` at most 64, so that it holds up the word on a report by no more than
5.6 ms.

### LINK-R04

**Both ends use the same package.** The firmware and the bench tool take the
frames from `firmware/link`, and both read and write the same example frames.
The two ends can be built from different revisions of it, and drop a frame with
a byte that they do not know. So a new kind or value gives the link version the
next number, and so does a change of the form of a frame, of a field, or of the
byte or the meaning of a value.

## The key injector

### INJ-R01

**Only an accepted `attach` turns the pull-up on.** After power on and after
every reset the firmware turns it off and no session is open, and no time that
passes, no event on the bus, no other command and no fault turns it on. Setting up
the USB device turns the pull-up on, so that too is asked for by nothing else.

### INJ-R02

**A command from before a reset does nothing.** After a reset, `attach`, `keys`
and `beat` with the number of the session before are refused, whether the
number of starts went on, as after the watchdog, or is the same again, as after
a loss of power. The pull-up stays off.

### INJ-R03

**`attach` while the keyboard is connected is refused and changes nothing.** So
is `open`. The session, the keys that are held and the pull-up stay as they
were.

### INJ-R04

**The keys are released before the pull-up goes off.** After a lapse and after a
`detach`, a board that may hold a key first gets the report without keys. The
pull-up goes off when the board took this report, and not on the word about an
earlier one.

### INJ-R05

**The pull-up goes off in time, whatever the board does.** It goes off at the
latest 250 ms after the lapse or the first `detach`, and at once when no key can
be held and no report waits, when the keyboard has no configuration, when the
release is disturbed or when the injector finds a fault in itself. The answer
says whether the board took the report without keys.

### INJ-R06

**A host that falls silent loses the keyboard.** When no command of the open
session was accepted for 1,000 ms, the session ends and the keyboard is
disconnected. A refused command, a dropped frame, `status` and `identify` are no
sign of life.

### INJ-R07

**Every report gets one word: taken, not taken, or that this cannot be told.**
Taken is said only of a report that the board took. That the board did not take
it is said only when its time was over, the bus ran all the time and the report
still waited; after a bus reset, a new configuration, the loss of it, a halt or
a request to end one, a bus that stood still, a fault or an acknowledgment that
did not arrive, the injector says that it cannot tell. A board that may have a
report without its acknowledgment drops the next one as a repetition, so the
injector cannot tell of that one either. The word on one report is never given
for another. A report that waits when a `detach` or a lapse begins to disconnect
the keyboard gets none, also when a fault comes before the pull-up is off.

### INJ-R08

**One report at a time.** A report goes to the USB controller only when the one
before it was taken, taken back or lost, the keyboard is configured, and the
report is valid. A configuration ends with a bus reset, when the board takes it
away, and while the board halts the endpoint of the keyboard.

### INJ-R09

**The word on a report goes first.** It is sent before every other packet that
waits. `identity`, which is long, is refused while a report waits.

### INJ-R10

**A host that sends without reading loses answers, and no event.** Every command
but `detach` gets one answer with its number, or is dropped and counted when there
is no place for its answer. A `detach` is always carried out. Of the `detached` of
one cause that wait, only the last is kept, so that an answer to `detach` does not
hide a lapse or a fault.

### INJ-R11

**A pull-up that does not read back as set is a fault.** When it does not go on,
`attach` is refused. When it does not go off, the chip is restarted and nothing
says that the keyboard is disconnected, not even after the start: `started` says
what the pull-up reads back as then. After any fault, `attach` is refused until
the next start.

### INJ-R12

**The pull-up stays off for 500 ms** before it can go on again, also after a
start.

### INJ-R13

**`detach` needs nothing, and its answer means that the pull-up is off.** It needs
no session, is carried out in every state, and is answered once the pull-up reads
back as off. Of several that come before that only the last one is answered. When
the pull-up does not go off, there is no answer, but a new start ([INJ-R11](#inj-r11)).
A bench that is about to switch the board off relies on this. A `detach` that is
sent again because its answer did not arrive still says whether the keys were
released.
