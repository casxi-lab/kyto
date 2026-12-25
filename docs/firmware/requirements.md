# Firmware requirements

This page states what the decisions of the firmware in
[`firmware/`](../../firmware) must do, what its serial link must do, and what the
code for its chip must do and read. So far these are those of the
[key injector](injector.md). The [contract](contract.md) names the tests of each
requirement.

A requirement is named by the prefix of its group, `-R` and two digits: `LINK`
for the frames of the serial link, `INJ` for the decisions of the injector,
`CHIP` for the code for the RP2350. Each group is numbered from `R01`. An id is
never renumbered or given to another requirement.

Every requirement is shown so far by tests on the host: examples, and fuzz tests
that make a fixed number of cases from a fixed seed. The tests give the time and
what the chip and the board do; nothing in them sleeps or reads a clock. Behind
the code for the chip they put registers that do what its manual says. No test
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
byte or the meaning of a value. Version 1 is still open to such changes until the
first image is written to any microcontroller.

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

### INJ-R14

**A main loop that hangs is noticed before the watchdog ends it.** When it did not
run for 100 ms, and at the latest after 110 ms, an interrupt says so, and
[CHIP-R05](#chip-r05) follows. The watchdog, at 500 ms, is for a chip on which
interrupts do not run either. Both count the crystal: neither ends a chip whose
crystal stopped.

## The code for the chip

The section numbers are those of the RP2350 datasheet, release 9.

### CHIP-R01

**The pull-up goes off however the run before ended, and reads as on whenever
that cannot be told.** Turning it off works at any time: before the clocks are
set up, while the USB device runs, in the middle of itself, and in an exception
that does not return to what it interrupted. It ends, and it does not turn the
pull-up on for a moment, provided that the writes to the USB controller take
effect in their order: the datasheet does not say that they do, and it matters
only after another program that set an override or moved the pins, when nothing
but the processor was reset since. It opens the latches between the registers
and the pins: they may keep the pull-up on over a reset by the watchdog, of
which the datasheet does not say what they hold after it (sections 9.7 and
12.7.2.2.1). In this image only the start of the USB driver turns the pull-up
on. It reads as off only when the registers reach the pins and none of them asks
for it. It does not notice that they do not reach them when the clock of the USB
controller says that it runs while its source has stopped, when WAKE_EN1 keeps
that clock from the controller, or when the clock stands still with the divider
that turning off leaves and the registers were changed since. This image does
not look in any of these cases.

### CHIP-R02

**Taken is read from the buffer of the report, and only when nothing but the
board can have emptied it.** The board took the report when the USB controller
gave its buffer back, and since the report was written there was no bus reset,
no configuration or loss of it, and no halt of the endpoint that began or ended.
A bus reset counts as soon as the controller shows it, also when the library has
not noticed it yet and when it comes between the two looks. The time of the word
is that of the look, which is one pass of the main loop later at most.

### CHIP-R03

**A report is taken back without losing track of it.** That happens only while
the controller leaves the endpoint alone, and when it does not do so in 0.4 ms
at 150 MHz, that is a fault. So it is when the board halts the endpoint of a
keyboard with a configuration, gives it another one or takes it away; without
one the endpoint is off, and nothing is waited for. A report that the board took
at the last moment is taken. That a report still waited is said only when, since
it was written, no acknowledgment was missing and the controller counted no
error of the line; else the board may have it. The next report goes out in the
data packet of the one that was taken back, and with DATA0 after a halt. A halt
counts as the loss of the configuration, and its end as a new one. None is
written during a halt, nor after anything else that the board did and that the
decisions have not been told yet.

### CHIP-R04

**What the libraries set wrongly holds what it must, or a fault is given.** That
is the tuning of the USB controller and of its pull-downs and the watchdog on
its state machine, set before the pull-up goes on, and the scope of a reset by
the watchdog, which counts on while a debugger holds the processor. The
registers of the watchdog are read back all the time, and those of the USB
controller before the pull-up goes on and as long as it is on.

### CHIP-R05

**The pull-up is off before the firmware restarts the chip**, and the next start
says why. After any start the firmware turns it off before all else, and nothing
is said before that: `started` comes from what the firmware read afterwards. It
says how often the injector has started since power came on and what the reason
was, by which a command from before is known.

### CHIP-R06

**The bus counts as running only while its frames come.** It is suspended when the
controller says so, and stands still when no new frame came for 5 ms. So a bus
that stopped less than that before the time of a report was over still counts as
running. A frame from before the keyboard was connected does not count, nor does a
bus reset that the controller saw then.

### CHIP-R07

**The board gets keys only by a report that has a word.** The keyboard refuses the
requests by which the board could read a report otherwise or let one be repeated.

### CHIP-R08

**The board gets no answer to a request that it gave up.** It ends a control
transfer at any time, by the next one or by a bus reset. From then on nothing more
is handed to the USB controller for the first one, and what waits there already is
kept back in the interrupt that says that the next request came. Else the board
would take it for the answer to that one, and would not find the keyboard though
it did nothing wrong.
