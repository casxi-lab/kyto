# The key injector

The key injector is the bench device that presses keys on the board under test:
a Raspberry Pi Pico 2 that the board sees as a USB keyboard. The bench host
commands it over a serial line. This page is the interface between the two:
the frames, the commands, the answers, and what a program on the host has to
do. The [requirements](requirements.md) state what the firmware must do, and the
[contract](contract.md) names the tests.

The packets are in `firmware/link`, the decisions in `firmware/injector-logic`
and what the libraries lack for the chip in `firmware/injector-chip`. These are
tested on the host. The image in `firmware/injector`, which connects them to the
chip, has not run on one yet, and no time on this page has been measured on
hardware: each is a design value.

`tools/kyto-bench` tests the same packets from the host's side. A pull request
that changes the packets in `firmware/link` changes those tests as well.

## Words

- **Board**: the board under test, whose USB port the injector is plugged into.
- **Pull-up**: the resistor on the USB data line `D+`. While it is on, the board
  sees a USB device. It also puts a voltage on the board, so it must be off
  whenever the module of the board is off, also after a shutdown that leaves the
  supply on ([safety, number 6](../safety.md#6-pins-of-a-module-that-is-off)).
- **Report**: the list of every key that is held, as a USB keyboard sends it.
- **Taken**: the board acknowledged a report. It says nothing about what the
  software of the board did with it.
- **Session**: the time in which the injector obeys one program on the host.
- **Lapse**: the end of a session because the host gave no sign of life.

## Line and frames

The line is UART0 of the Pico 2, GPIO0 out and GPIO1 in, at 3.3 V, with 115,200
baud, 8 data bits, no parity and 1 stop bit.

A packet is a kind (1 byte), a sequence number (2), the fields of the kind, and a
CRC-16 (2) over all bytes before it: the polynomial 0x1021, from 0xFFFF, not
reflected, without a final XOR (CRC-16/IBM-3740). Numbers are little-endian. A
frame is a packet in consistent overhead byte stuffing (COBS), which leaves no
zero in it, and then one zero. It has at most 160 bytes with that zero.

- After noise or lost bytes a reader is in step again at the next zero. A sender
  can send one zero first, to end whatever came before: nothing between two
  zeros is no frame.
- The injector drops and counts a frame that is too long, whose stuffing or CRC
  is wrong, whose kind it does not know, or that is longer or shorter than its
  kind. It does not answer it. It also drops a command, other than `detach`, that
  comes while more than three answers wait to be sent.
- `firmware/link/tests/frames.txt` has one frame of each kind.
- A new kind or value gives the link version the next number, and so does a change
  of the form of a frame, of a field, or of the byte or the meaning of a value.
  [LINK-R04](requirements.md#link-r04) says until when version 1 is still open to
  such changes.

## Commands

The host numbers its commands from 1 to 65535 and then from 1 again. Zero is the
number of what the injector says by itself.

| Kind | Command | Fields | What it does |
| --- | --- | --- | --- |
| 0x01 | `identify` | none | Asks for `identity` |
| 0x02 | `status` | none | Asks for `done`, for the state in it |
| 0x03 | `open` | session (4) | Opens a session under this number, which the host draws at random and which is not zero. A session that is open ends |
| 0x04 | `attach` | session (4) | Turns the pull-up on. This command alone does so |
| 0x05 | `keys` | session (4), time in ms (2), modifiers (1), keys (6) | Sends one report: every key that is held from now on. The time is how long the board may take to take it |
| 0x06 | `beat` | session (4) | Shows that the host is alive |
| 0x07 | `detach` | none | Releases every key, then turns the pull-up off and ends the session |

Modifiers has one bit for each of the usages 0xE0 to 0xE7, from the lowest bit.
Keys are usages 0x04 to 0xDF of the keyboard page, each once, then zeros.

`identify`, `status` and `detach` need no session, so that a program that only
switches the supply off can disconnect a keyboard that another one connected.
A session makes a command from before a reset harmless: after any reset no
session is open, and the number of the one before is refused. The number of
starts would not do alone, since it is 1 again after the injector lost its
power.

A sign of life is a command of the open session that is accepted. A command that
is refused, `status`, `identify` and a dropped frame are none.

## Answers

Every command gets one answer with its sequence number: `identity`, `done`,
`refused`, or `detached` for `detach`. Three cases differ:

- a `detach` that comes while the keyboard is being disconnected takes the place
  of the one before, so only the last one is answered. It does not make the
  time for the release longer. The same happens when it comes while the answer to
  the one before still waits to be sent;
- a pull-up that does not go off: the chip restarts, and `started` comes in the
  place of `detached`. Its state says what the pull-up reads back as then;
- a command that is dropped gets none.

Every time is the clock of the injector in microseconds.

| Kind | Answer | Fields | When |
| --- | --- | --- | --- |
| 0x81 | `identity` | link version (1), product (1), version (3), chip (1), stepping (1), length (4), SHA-256 (32) | The answer to `identify`. The link version is 1, the product 1 for the key injector, and the chip 1 for an RP2040 and 2 for an RP2350. The version is that of the image: major, minor and patch. The stepping is the revision that the chip gives for itself. The last two fields are of the image in flash, worked out at the start. They are the `bytes` and the `sha256` of `image` in the manifest of the firmware |
| 0x82 | `done` | kind of the command (1), time (8) | The command was carried out, and came at this time. For `attach`: the pull-up reads back as on. For `keys`: the report is with the USB controller |
| 0x83 | `refused` | kind of the command (1), [reason](#reasons) (1) | Nothing was done, or, for an `attach` that waited for the pull-up, that goes off again |
| 0x84 | `taken` | time (8) | The board took the report of the `keys` command with this sequence number, at this time |
| 0x85 | `not-taken` | why (1), USB (1) | It is not known that the board took it. The second field is how far the board had got then |
| 0x86 | `detached` | cause (1), release (1), time (8) | The pull-up is off, and the session is closed. The time is when the command came, or when the injector saw the lapse or the fault. A `detach` that comes while one of these disconnects the keyboard is answered with their cause and time |
| 0x87 | `started` | none | Once after every reset |

`taken`, `not-taken` and, when a lapse or a fault disconnects the keyboard,
`detached` come by themselves. A lapse without a connected keyboard only ends
the session, and a fault then only shows in the state, except a pull-up that is on
without an `attach`, also at the start: the injector turns it off, ends the session
and says `detached` with the cause `fault`.

`taken` and `not-taken` go before all other packets that wait, so `taken` can come
before the `done` of its own `keys`. A report that still waits when a `detach` or a
lapse begins to disconnect the keyboard gets no word of its own: `detached` ends it
too. The board can still take such a report, so a key can go down after the
`detach`; the release follows it. When it is a fault that disconnects the keyboard,
a report that waits gets `not-taken` first.

Every answer then has the same state (24 bytes), as it was when the answer was
made. Since some packets go before others that wait, the clock in it can go back
from one packet to the next:

| Field | Size | Content |
| --- | --- | --- |
| now | 8 | The clock of the injector, from its reset |
| starts | 4 | How often it has started since power came on, this start included. The RUN pin and a debugger that resets the whole chip begin again with 1 |
| reset | 1 | Why it started: 0 unknown, 1 power, 2 brown-out, 3 the RUN pin, 4 a debugger, 5 the watchdog ran out, 6 a fault that the firmware found, 7 the boot ROM, as after a UF2 file was copied, 8 the main loop hung |
| session | 4 | The open session, or zero |
| pull-up | 1 | 1 when its register said at the last look that it is on. The firmware looks after every change, at its start and every few milliseconds |
| USB | 1 | 0 `detached`, 1 `attached`: an `attach` was accepted, and no bus reset since, 2 `reset`: the board reset the bus, 3 `configured`. A board that takes the configuration away or halts the endpoint of the keyboard brings it back to 2. When it ends the halt and the keyboard still has a configuration, it is 3 again |
| frames | 1 | 0 the bus stands still, 1 it runs, 2 it is suspended |
| faults | 1 | One bit each: 0 the register of the line states or that of the pull-downs lost its value, 1 the watchdog would not reset all that it must, 2 the watchdog would stop for a debugger, 3 the pull-up does not read back as set, 4 the USB controller hung, did not leave the endpoint of the keyboard alone in time, or is not as it was set |
| waiting | 1 | 1 while a report waits to be taken |
| dropped | 2 | The commands and frames that were dropped, up to 65535 |

### Why a report is not taken

| Value | Name | Meaning |
| --- | --- | --- |
| 0 | `not-asked` | The time was over, the bus ran all the time, and the report still waited |
| 1 | `bus-reset` | The board reset the bus in between |
| 2 | `reconfigured` | The board configured the keyboard again or took the configuration away, or halted its endpoint or asked to end a halt, also when there was none |
| 3 | `bus-stopped` | The time was over, and the bus did not run at some time since the report was given to the USB controller |
| 4 | `controller-fault` | The injector found a fault in itself |
| 5 | `unacknowledged` | The time was over. The report had gone out, and no acknowledgment of it arrived |

Only `not-asked` says that the board did not take the report. With the others
the injector cannot tell. After `unacknowledged` the board may have the report,
and would then drop the next one as a repetition of it, although it acknowledges
it. So the next one that the board acknowledges is `unacknowledged` too.

The next `keys` can go at once after `not-asked`, `bus-stopped` and
`unacknowledged`, after `bus-reset` and `reconfigured` once USB is `configured`
again, and after `controller-fault` only once the injector started again.

### How a keyboard is disconnected

The cause is 1 `asked`, 2 `lapse` or 3 `fault`. The release is 0 when no key was
held and no report waited, 1 when the board took the report without keys, and 2
when it is not known that it did. A `detach` while no keyboard is connected gets
the release of the one that was connected last, so that it is not lost with an
answer that did not arrive. After a start and after an `attach` it is 0 again.

### Reasons

| Value | Name | Meaning |
| --- | --- | --- |
| 1 | `no-session` | No session is open: after a reset, a `detach` or a lapse |
| 2 | `other-session` | The number is not that of the open session |
| 3 | `attached` | `open` or `attach` while the keyboard is connected |
| 4 | `detached` | `keys` while it is not |
| 5 | `not-configured` | `keys` while USB is not `configured` |
| 6 | `busy` | `keys` or `identify` while a report waits to be taken |
| 7 | `bad-keys` | A key that is no usage from 0x04 to 0xDF, a key twice, or a zero before a key |
| 8 | `releasing` | The keyboard is being disconnected |
| 9 | `fault` | `attach` after the injector found a fault in itself. It connects again only after its next start |
| 10 | `bad-session` | `open` with the number zero |
| 11 | `too-soon` | `attach` within 500 ms of a start or of the pull-up going off |

## Times

| Name | Value | Why |
| --- | --- | --- |
| Beat of the host | 250 ms | Two can go missing before a lapse: the third still comes in time |
| Answer | 100 ms | After this an answer is overdue. At most four packets go before it, so it takes less than 30 ms on the line |
| Lapse | 1,000 ms | |
| Release | 250 ms | Shorter than the watchdog |
| Watch on the main loop | 100 ms | When the loop does not run for this long, and 10 ms later at most, the firmware turns the pull-up off and restarts the chip |
| Watchdog | 500 ms | For a chip on which not even that runs |
| Pull-up off | 500 ms | The board has to see that the keyboard went away |
| Interval between two polls | 1 ms | What the keyboard asks of the board (`poll_interval_ns`) |

`[input]` of an [instance configuration](../bench/formats.md#capture-and-input-parameters)
depends on them:

- `poll_interval_ns` is 1,000,000;
- `taken_error_ns` covers how late the injector sees that a report was taken, at
  first taken as 1 ms, one packet of at most 64 bytes that is on the line
  already, 5.6 ms, the packet with the word itself, and the delay of the serial
  adapter and of the host. Measure it before a latency is judged;
- `link_timeout_ms` is at least 1,500, and more than the longer of two times,
  each from the first `detach` on. A `detach` that does not arrive while the
  injector runs: the lapse and the release, 1,250 ms, and the packet. An injector
  that hangs after the `detach` arrived, while it still waits for the board to
  take the release: the packet, the release and the watchdog, 750 ms, and the
  time from its reset until the firmware has opened the latches of the USB pins,
  so that its registers hold them again. That is later than its first write to a
  register. It is not known yet;
  [measure it](#what-to-measure-before-a-board-is-connected) before a board is
  connected.

## What the board sees

A USB 2.0 full-speed keyboard with one interface of the boot protocol, one
interrupt endpoint for reports of 8 bytes, asked every millisecond, and no power
drawn from the bus. The vendor and product numbers, 0x1209 and 0x0001, are the
test numbers of pid.codes, for use inside a workshop only: no device with them is
sold or given away.

A key reaches the board only by a report whose word the host gets. So the
keyboard refuses two requests that HID 1.11 asks every boot keyboard to support
(section 7.2 and appendix G): to read a report by GET_REPORT, and to send a report
again at an interval, by SET_IDLE with another value than zero. Either would give
the board keys that no word is on. When the driver of a board gives the keyboard up
because of that, `taken` is `"no"` and the receipt says that the board failed,
though the fault is this limit of the injector. The host cannot see that this was
the reason. The keyboard accepts the state of the lock lights and shows it
nowhere, and it keeps the choice between the boot and the report protocol, whose
reports are the same.

## What the host does

1. **One command at a time**: the next one goes out when the one before was
   answered, or 100 ms after it, when its answer is overdue. Only `detach` waits
   for nothing. An answer that got lost does not come again. So a `beat` without
   one is only followed by the next `beat` in time. `identify` and `status` can be
   sent again, and `open` before the `attach`. An `attach` whose `done` is late may
   have been carried out: go on with the `beat`, and wait for the `done` as long as
   `link_timeout_ms`. Never send `keys` again, since the board may have the report:
   wait for the word on it.
2. **First** `identify`: compare the link version and the product with those that
   the program knows, the version, as `0.1.0`, and the SHA-256 with `firmware` of
   the instance configuration, and the length with the manifest of the firmware
   when the program has it. When it is refused as `busy`, a report of a program
   that ran earlier still waits: `detach` first, and ask again after its
   `detached`.
3. **In each cold boot, once readings confirmed that the board has power**: `open`
   with a new random number, then `attach`. The `detach` before the power off
   ended the session before. When a program that ran earlier left the keyboard
   connected, `open` is refused as `attached` or `releasing`: then `detach` first,
   and wait 500 ms after its `detached`. When `attach` is refused as `too-soon`,
   the injector started or turned the pull-up off less than 500 ms ago: send it
   again after that time, within the same `link_timeout_ms`.
4. **Send `beat` every 250 ms** from `open` on, also while a step waits for
   something else.
5. **Send `keys` only when the last state says that USB is `configured`.** Else
   ask `status` until it does, each time within 10 ms of the answer before. This
   wait is part of the step that sends the keys, and not of the `attach`: a board
   that gets its payload over USB does not run yet then. It counts into the
   `taken_within_ms` of the step, and the report counts as sent when it begins.
   When `keys` is refused as `not-configured`, that changed in between: ask again.
   When fewer than 40 ms are left and no `keys` went out, or the last one was
   refused, send none any more. Wait for the answer to a command that is still
   under way, as in step 1, and then ask `status` one last time, before a `beat`
   that is due. Wait for that answer as in step 1 too, also when the time of the
   step is over by then: so the step ends 160 ms after its time at the latest.
   This answer alone counts, however late in these 100 ms it comes. The injector
   gave it when no report could go out any more, while an earlier one can be
   from when the board still had time. The board was too slow when it says that
   USB is still not `configured`, and shows a healthy injector: the pull-up is
   on, `faults` is zero and the session is that of the program. Then `taken` is
   `"no"`. Else nobody can tell, and `taken` is `"unknown"`: the board was
   ready, but too late to get the report, or lost or late answers used up its
   time, or the injector has a fault, or this answer did not come. `usb` is that
   of this answer, or `null` without one. So the driver of the injector must not
   say that a report was not taken just because the time is over: while this
   answer is to come, it waits for it, and says `"unknown"` when it is overdue.
6. **One `keys` for each change** of the keys that are held, and the next one only
   after the word on the one before, or after the end of its time when none came.
   To release every key is a `keys` without keys and modifiers.
7. **`detach` before every power off**, whatever the state, also before the first
   one. `detach` as well before the board shuts itself down: its module is then
   off while the supply is still on. A receipt has no place for that `detach` yet,
   so an entry with `inject` steps does not let the board shut itself down. Send
   no `beat` after a `detach`, else one that gets lost would leave the pull-up on
   for good. It may be sent again. Then wait for `detached` with the pull-up off,
   for at most `link_timeout_ms` from the first `detach` on. The one with the
   sequence number of a `detach` is the answer. When it does not come, any other
   that came after the last `attach` says as well that the pull-up is off,
   whatever its cause, but with the time at which that happened. After a `started`
   send `detach` again, since the injector forgot it. A report that waits gets no
   word after a `detach`, so wait for its word or for the end of its time first,
   unless the supply has to go off at once.
8. **Without that answer** wait the whole time, also when the serial port failed
   at once, because the injector disconnects by itself only then. Then switch the
   supply off all the same, record a bench fault, end the run, and start no other
   one until a person unplugged the injector.
9. **After the injector went silent** take the voltage on `D+` as unknown until
   the state in a packet says that the pull-up is off, also that of `started`:
   the pull-up may have stayed on. When the watchdog runs out while the pull-up
   is on, it may stay on until the firmware runs again and has opened the latches
   of the USB pins, which is the first thing that it does. The datasheet does not
   say what these latches hold after such a reset; the
   [contract](contract.md#open-obligations) says what it does say. No watchdog runs
   until then: a chip that hangs before this first step stays silent, with the
   pull-up as it was. A chip whose boot ROM finds no valid image after a reset
   turns the pull-up on by itself, as a USB device that waits for one, and stays
   silent here.

The time in `keys` is how long the injector lets the report wait. The rest of the
way takes up to 12.7 ms: 1.7 ms for the command, 1 ms to see that the time is
over, 1 ms to take the report back, and two packets of 5.6 ms and 3.4 ms. The
delay of the serial adapter and of the host comes on top. So the host gives 30 ms
less than what is left of `taken_within_ms`: then the word comes before the step
is over, and before the release of a `"hold"` has to go. The board gets these
30 ms less than the plan says, and less again when the host has to ask `status`
first: up to 9.7 ms for the command, a packet before the answer and the answer,
and the same delays. With a short time that is a large part of it, and a good
board could fail. So a program refuses a plan with a `taken_within_ms` under
70 ms: 30 ms to ask once, 30 ms for the way of the report, and 10 ms for the
board. The last two are the 40 ms of step 5, so no report goes out with less than
10 ms for the board. It also refuses one that needs more than the 65,535 ms that
fit in the field. The 30 ms, the 10 ms and the 70 ms are design values too.

What the injector says becomes these parts of a [receipt](../bench/formats.md#new-events):

| Receipt | From |
| --- | --- |
| `attach`, `detach`: `confirmed` | `done` for `attach`, `detached` with the pull-up off for `detach`, each within `link_timeout_ms` |
| `starts`, `injector_ns` | `starts` of the state, and the time in `done` or `detached`, times 1,000. Both are `null` when it is not confirmed |
| `inject`: `taken` | `taken`: `"yes"`. `not-taken` with `not-asked`, and no `keys` sent, or the last one refused, because USB was not `configured` up to the end (step 5): `"no"`. Any other `not-taken`, a refusal of `keys` for another reason, no `keys` sent for another reason, and no word when the time is over: `"unknown"`, followed by a `device_error` that names it |
| `inject`: `taken_at_ns` | When `taken` arrived, by the clock of the host, else `null` |
| `inject`: `usb` | The USB field of `not-taken`, or of the state in `taken`. When no `keys` was sent, or the last one was refused, that of the answer that counts in step 5. `null` when no such packet came |
| `inject`: `injector_ns` | The time in `taken`, times 1,000, else `null` |
| `device_error` | Between the `done` of `attach` and the `detach`: a `started`, a `detached`, or a refused `beat` |

- The injector started again in between when `started` comes, when `starts` is
  another, when its clock went back, or when it went on over a second less than
  that of the host: after a loss of power `starts` is 1 again. For the clock
  compare the times in the `done` of `attach` and in the `detached` that answers
  the `detach`, not the states of any two packets. When a lapse or a fault was
  just disconnecting the keyboard as the `detach` came, that answer has the time
  of the lapse or the fault, at most a little over 250 ms earlier, which does
  not matter here. A `detached` that came by itself before can be much older,
  and compared with the clock of the host it looks like a restart.
- After a fault it connects the keyboard only after its next start. No command
  restarts it; a person has to unplug it from its supply.
- A board that does not configure the keyboard has failed only when the injector
  shows no fault of its own: the pull-up is on, `faults` is zero, it did not
  restart since `attach`, and the cable passed the self-check of the bench
  before the run, since nothing shows a bad cable during it. That no fault shows
  does not prove that the USB controller works.
- The injector cannot see that the board lost its power or shut down, since the
  5 V wire of the cable is cut. Only a `detach`, a lapse or a fault of the
  injector takes the pull-up away.
- To find the keyboard, a system goes by the interface class of USB keyboards,
  not by the USB vendor and product numbers: they are test numbers that others
  use too.
- After a UF2 file was copied the first start says `boot ROM`, not `watchdog`,
  though the chip gives the same reason for both: the firmware tells them apart
  by a mark of its own.

## What to measure before a board is connected

Nobody has seen yet what `D+` does over a reset while the pull-up is on. Look at
that with no board on the USB cable. The pull-up needs only commands, and a
resistor from `D+` to ground stands for the board: 15 kΩ, or any between 14.25 and
24.8 kΩ, since a USB host may have any of these (USB 2.0, section 7.1.5, and its
change notice on pull-up and pull-down resistors). The pull-up of the chip has
0.87 to 1.55 kΩ (RP2350 datasheet, release 9, section 14.9.4), so `D+` is at about
3 V while it is on, and at about 0 V while it is off. USB takes a line above 2.0 V
as high and one below 0.8 V as low.

The result is recorded as [the page on measurements](../measurement.md) says. What
an instrument without a valid calibration certificate shows is an observation.

First look at `D+` before any `attach`: it is low from the power on, and stays so
for at least ten seconds. Then give `open` and `attach`, keep the `beat` going, and
trigger one reset after the other. None of them needs another image.

| Reset | How to trigger it while the pull-up is on | What the injector says then |
| --- | --- | --- |
| Power | Take the supply of the injector away, wait until its 3.3 V is near 0 V, and give it back. The serial adapter and a debugger can keep it up through its pins | `started` with the reset 1, power. The reset 2, brown-out, means that it had not gone down far enough: do it again |
| The RUN pin | Pull RUN to ground, and let it go | `started` with the reset 3, the RUN pin |
| The watchdog | With a debugger on the SWD pins, write 1 to WATCHDOG LOAD (0x400D8004) while the firmware runs. The counter is then at its end after a microsecond. Write again if the firmware has fed it in between | `started` with the reset 5, the watchdog ran out |
| The USB controller alone | With the debugger, set bit 28 of RESETS RESET (0x40020000), and clear it again | `detached` with the cause `fault`, and no `started`: the firmware finds the controller changed. Whether a register can be read while its controller is in the reset is not in the datasheet; if not, `started` with the reset 6, a fault |

**The debugger writes these two registers and nothing else**: no flash, no
one-time programmable memory, and no other image.

A multimeter is enough for this:

- after each of the four, `D+` stays low until the next `attach`, for at least ten
  seconds and with the `beat` going on.

It does not show how `D+` got there. That takes an oscilloscope or a logic
analyzer, and without one it is recorded as not measured:

- the time from the reset until `D+` stays low;
- whether it stays high until then, or goes low and up again in between.

The host can give a limit for that time without either of them. It takes its clock
just before it has the debugger write WATCHDOG LOAD, and again when `started` is
there. The pull-up was turned off before `started` could be sent
([CHIP-R05](requirements.md#chip-r05)), so it was on for less than the time in
between. That holds only when the state in `started` says that the pull-up is off.
The release and the watchdog, 750 ms, the packet with the `detach`, 10 ms with the
delay of the serial adapter, and the longest such time of ten tries together have
to be less than `link_timeout_ms`. With 1,500 ms, that time has to be less than
740 ms.

When the firmware restarts the chip itself, after a fault or because its main loop
hung, it has turned the pull-up off before. It stays off over the reset whether
the latches keep what they had or not, since the registers do not ask for it after
a reset. No reset of the table shows that.

- The main loop does not have to hang for the reset by the watchdog, and that
  could not be used: the watch on the loop turns the pull-up off before the
  watchdog runs out.
- A debugger can write these registers while the processor runs (the same
  datasheet, sections 3.5.2 and 10.6.2). To halt the processor instead also lets
  the watchdog run out, since the firmware clears the bits that would pause it. But
  whether the processor then starts by itself after the reset is not in the
  datasheet, and until it does the latches stay as they are.
- Do not connect the debugger under reset. Its request to reset the whole chip
  clears the latches, and what is seen is then another reset.
