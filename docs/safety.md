# Safety

This page is the safety baseline of kyto's hardware: twelve requirements that
every board, prototype and device keeps to, how each is verified, and where it
stands. It also holds the requirements for the battery and the supply of each
form, the least that a charger must offer, and the general rules for sending or
flying with a battery.

**None of the twelve has been shown to be met.** There is no power circuit, no
enclosure and no battery yet, and until the rules for handling cells are
written, no lithium cell is used at all. The page is not a certificate and does
not replace a standard: where it says that a standard was not read, it was not.

It applies to the people who build and test the hardware for their own use. Who
gives a device to somebody else has duties beyond this page.

## The baseline

| No. | Subject | Forms | State | Evidence |
| --- | --- | --- | --- | --- |
| 1 | [Battery protection](#1-battery-protection) | both | not designed; two gaps are known, see there | — |
| 2 | [Polarity and overcurrent](#2-polarity-and-overcurrent) | both | not designed | — |
| 3 | [Battery compartment](#3-battery-compartment) | both | not designed | — |
| 4 | [Disconnecting and replacing the battery](#4-disconnecting-and-replacing-the-battery) | both | not designed | — |
| 5 | [Surface temperature](#5-surface-temperature) | both | not measured | — |
| 6 | [Pins of a module that is off](#6-pins-of-a-module-that-is-off) | both | not measured | — |
| 7 | [Highest voltage on the 5 V input](#7-highest-voltage-on-the-5-v-input) | both | not designed | — |
| 8 | [Limited power on the 5 V rail](#8-limited-power-on-the-5-v-rail) | both | not designed | — |
| 9 | [First power-up of a board](#9-first-power-up-of-a-board) | both | not used yet | — |
| 10 | [Charging and attendance](#10-charging-and-attendance) | both | not used yet | — |
| 11 | [Safety tests](#11-safety-tests) | both | not used yet | — |
| 12 | [Drop and hinge](#12-drop-and-hinge) | drop: both; hinge: clamshell | not designed | — |

The state of a requirement on the hardware is one of `not designed`,
`not measured`, `design checked`, `met` and `not met`; a few words may follow
it. Numbers 9 to 11 are rules of work, whose state is `not used yet` or
`followed`. Where the forms, the kinds of battery or the boards differ, the cell
names each. A requirement that was measured and cannot be judged keeps its
state, and the evidence links the record. Whoever changes a state links the
record that shows it, in the same change. For the state, the table is what
counts if another sentence on this page says otherwise. A requirement is not
removed because a design does not meet it.

What is measured follows the page on [measurements](measurement.md): the limit
is registered first. A reading is only an observation when its instrument has
neither a valid calibration certificate nor one of the checks on the spot that
the page allows in its place, and an observation does not turn a state into
`met`.

**A test that reverses a supply, triggers a protection of a supply or a battery,
or puts a fault into a power circuit is a safety test**, and number 11 holds for
it. Such a test is made with a battery simulator or a supply with a current
limit, on a board to which no module, no screen and no battery is connected.
Number 1 names the one exception. Switching the 5 V supply off is not a safety
test.

### 1. Battery protection

**Requirement.** Overcharge, over-discharge, overcurrent with short circuit, and
over-temperature are each cut off by hardware that works while the system is
off, starting or hung. A shutdown by software may come before that protection;
it is not protection.

**Verification.** For protection on kyto's own boards: the trip point of each
from the schematic and the datasheets, then each one triggered with a battery
simulator in place of the battery, with no system running. For protection
inside a bought battery: the trip points from its specification, and `unknown`
for one that is not given. The simulator does not test that protection, and a
real battery is not short-circuited or overcharged to test it (number 11). What
happens when one of two joined packs drops out under load is tried only by the
written rules for handling cells, with somebody watching and the current
limited.

**Known gaps.** Both concern the battery of two pouch packs, with the parts
considered so far:

- **Discharge at too high a temperature.** No hardware cuts it off; only the
  system could react to the sensor.
- **One of the two packs drops out.** The other then carries about 7.7 A at full
  load, which is about 21 W on the 5 V rail, when the battery is nearly empty
  (calculated). The makers of the two candidates allow 6.0 A and 4.8 A, and
  their specifications do not promise that the protection trips below 15 A and
  10 A. If it does not trip, the pack stays overloaded; if it does, the 5 V
  supply is gone at once. If a test shows that it does not trip, the design
  needs a further protection.

Until both are closed, this requirement cannot be met with that battery. If
the project accepts a gap, the state is `not met` and links the reason.

### 2. Polarity and overcurrent

**Requirement.** Connecting the battery, a charger or a device the wrong way
round, as far as the connector lets one, damages nothing and heats nothing.
The path of the battery, the charging input and every output that leaves a board
each have their own overcurrent protection.

**Verification.** Each connector is looked at for its keying and its order of
pins; then a supply with a current limit is connected in reverse once, and the
overcurrent protection of each path is triggered once. The protection inside a
bought battery is left to number 1.

### 3. Battery compartment

**Requirement.** Nothing sharp, no screw end and no loose hard part faces the
battery. A force on the enclosure does not pass through the battery. There is
room for it to swell.

**Verification.** The clearances in the model; then a trial fit and a press with
a dummy block of the same size and mass, whose surface is inspected for marks.
No real battery is pressed or pierced.

### 4. Disconnecting and replacing the battery

**Requirement.** A fitted battery can be disconnected. It is replaced only with
tools, only without power, and always as the whole set: shut the device down,
unplug the charger, disconnect the battery, and only then take it out. **A
shutdown alone leaves the 5 V supply on.** The battery is not hot-swappable.

**Verification.** With the charger unplugged and the battery disconnected, the
voltage of the 5 V output and the voltage behind the point of disconnection are
measured, and the current that the battery still gives. The steps of a
replacement are done once with a dummy block.

### 5. Surface temperature

**Requirement.** Every outer surface that a hand, a palm or a lap touches is
measured. The figure used for now is 48 °C for a contact of more than one
minute. **It has not been checked against the standard in force**: it was read
in a technical brief by UL about the first edition of IEC 62368-1 (2010), and
that standard is in its fourth edition. So temperatures are recorded, and
nothing passes or fails by this figure.

**Verification.** Thermocouples on the surface at a [steady
temperature](measurement.md#steady-temperature). On the landscape handheld: at
least the back, both grips and the keys. On the clamshell: the palm rest, the
key tops and the underside. A bare junction is insulated from every part that
carries a voltage. A thermal camera only finds the hottest spot.

### 6. Pins of a module that is off

**Requirement.** While the Compute Module 5 is powered down or off, no pin has
an external voltage, apart from the 5 V input and `VBAT`, which keeps the clock
running (table 3 in section 2.12.2, page 14 of its datasheet). That includes the
state after an orderly shutdown in which the 5 V supply stays on. The datasheet
says "when CM5 is powered-down or off, there must be no external voltage applied
to any pin, otherwise CM5 might not power up again" (RP-008180-DS-9, release 5
of 2026-12-17, section 4.2.1, page 23).

**Verification.** In both states, with the 5 V supply removed and with it on
after a shutdown, every line that leaves the module is measured, with everything
connected that will be connected in use. The 3.3 V and 1.8 V rails stay at or
below 200 mV; the datasheet gives this figure for these two rails with `PMIC_EN`
held low (section 5.1, page 28), and it is used for no other pin. After a
shutdown it is used only if the bootloader's `POWER_OFF_ON_HALT` is 1, the
default on this module: the module then
[switches the outputs of its power management chip off](https://www.raspberrypi.com/documentation/computers/raspberry-pi.html#POWER_OFF_ON_HALT).
The record gives the setting. On every other line the reading is recorded; a
limit for one is set before the measurement.

### 7. Highest voltage on the 5 V input

**Requirement.** The 5 V input of the Compute Module 5 never exceeds 6.0 V, its
absolute maximum (RP-008180-DS-9, release 5, table 7 in section 4.3.1, page 25),
not even for a moment: not at power-up, not when a load is removed, and not when
the converter before it fails. A separate cut-off, which does not depend on that
converter, sees to the last case.

A bench supply has no such cut-off, and its overvoltage protection is too slow
to count as one. Before it feeds a module directly, that protection is set to
5.5 V and the output is measured without the module, by a multimeter that has a
valid certificate: it must be between 4.75 V and 5.25 V. The output is switched
off before a module is connected or removed, and on again only afterwards. If it
gave more than 5.5 V at any time in a session, it feeds no module in that
session.

**Verification.** Without a module: an oscilloscope takes the peak at power-up,
at the removal of a load and at power-down; then the input of the cut-off gets
the worst voltage that a failed converter can pass on, and the peak behind it is
taken. **That voltage is applied suddenly, through a switch**: when it rises
slowly, a cut-off that is too slow passes as well. The oscilloscope is first
compared with a bench multimeter that has a valid certificate, at the same
point, range and offset; without that, nothing is judged by it. The ground clip
of a probe goes to the ground of the board and nowhere else. The reading must
leave room for the error of the oscilloscope: with a Rigol DHO814, a peak of
5.94 V or more counts as not met, and another model gets a limit of its own
before it is used. The trip point of the cut-off is measured too, with a voltage
that rises slowly; the design of the supply sets its value.

### 8. Limited power on the 5 V rail

**Requirement.** Raspberry Pi requires any external supply for the Compute
Module 5 to be "a limited power source or PS2 power source per IEC 62368-1"
(product brief RP-008181-DS-13). In the device the module is fed by an internal
5 V rail, so the description of every power board says either that it adopts
this, with what limits the power, the value and where the value comes from, or
that it does not, with the reason. The values in the standard have not been
read. Until they have, the description says so, and what is measured is recorded
and not judged.

**Verification.** The limits of current and power in the schematic; then the
highest output with a single fault in the circuit.

### 9. First power-up of a board

**Rule.** A new board is first inspected and its resistances measured without
power. It is then powered from a supply with a current limit, first without a
module, a screen or a battery, one stage at a time, and nothing further is
connected until the readings of the stage are right and the person responsible
releases it. In one session only one board with a connector for the Compute
Module 5 gets power for the first time. The first connection of a battery has a
session of its own. A serial console is connected only through an isolator that
has been measured.

**Verification.** The list of steps, with the reading and the release of each;
the copy in this repository gives roles and no names. After a step that failed,
the work stops.

### 10. Charging and attendance

**Rule.** Batteries are charged and cycled only while somebody is there to watch
them. A test that runs unattended uses a battery simulator. Until the rules for
handling, storing and disposing of cells are written, no lithium cell is used;
a bench supply, a simulator or a dummy block takes its place. A bench supply
cannot take in current. It stands in for a battery that is being charged only
with a load beside it that draws more than the charging current: the load is
switched on before the charger is connected, and off only after the charger was
removed.

**Verification.** The record of each charge names the role of the person who
watched it, the beginning and the end.

### 11. Safety tests

**Rule.** The method of a safety test is written and approved before the test.
No real battery is short-circuited, overcharged, crushed, pierced or heated.

**Verification.** The record links the approved method and names what took the
place of the battery.

### 12. Drop and hinge

**Requirement.** After a drop the battery is in its place and undamaged. On the
clamshell, no gap at the hinge pinches a finger at any angle, and the wires
through the hinge do not chafe or touch each other.

**Verification.** Drops with a dummy block, after which the compartment is
opened; the gaps over the whole range of the hinge; the insulation and
continuity of every wire after the number of cycles that the method gives. The
height, the number of drops and the number of cycles are part of the method.

## The battery and the supply

No battery has been chosen. Each form has candidates of two kinds: two pouch
packs in parallel, whose voltage is raised to 5 V, and two cylindrical cells in
series, whose voltage is lowered to 5 V. What a battery must meet depends more
on its kind than on the form.

For both forms:

- The supply of the module is within 4.75 V and 5.25 V in normal use.
- With no system running, the charger circuit either charges within the limits
  of the battery's specification or does not charge.
- Charging stops outside the temperature range that the battery's specification
  gives, and also when the sensor is open or shorted.
- The connector of a battery cannot be put in the wrong way round, and polarity
  and voltage are measured before a battery is connected for the first time.
- The USB-C charging port takes power and never gives it.
- For long storage the battery is taken out. The clock is then set again.

| | Two pouch packs in parallel | Two cylindrical cells in series |
| --- | --- | --- |
| Protection | inside each pack; its limits cannot be changed | one circuit on kyto's battery board, whose limits are written and read back before cells are connected |
| Matching | the same type, batch and voltage before they are joined; the rules for handling cells say how close the voltages must be. Before the first time, their maker agrees in writing to joining them, or the project accepts in writing that there is no answer | matched cells, each voltage watched, balancing confirmed |
| When one half drops out | the other carries the whole load; at full load that is, by calculation, more than its maker allows; see the known gaps of [number 1](#1-battery-protection) | does not arise |
| Charge current | set for one pack, because the other may have dropped out | set for one cell |
| Fuse | one for each pack | in the battery board |
| Danger for the 5 V rail | the raised voltage exceeds its limit: up to 19.5 V, where the overvoltage protection of the converter considered so far acts at the latest | the voltage before the converter passes through when it fails: up to 8.4 V from the battery; about 9.0 V with a charger connected, a full battery and a light load; and for a moment more, until the charger's overvoltage protection acts (by calculation up to about 10.2 V) |
| In the compartment | room to swell, an even support, no bending | vents point away from the user and the module; the joint between the cells is insulated |

### Landscape handheld

- The total load on the 5 V rail has no limit of its own yet.
- The battery is charged within the temperature range of the one that is fitted.
- Hands touch the back, both grips and the keys.
- A drop on the open screen and twisting are part of the tests.

### Clamshell

- With pouch packs, the total load on the 5 V rail stays below about 21 W. This
  is calculated, and the measured sharing between the packs may lower it.
- The battery is charged within the temperature range of the one that is fitted;
  one candidate must not be charged below +10 °C.
- Hands touch the palm rest, the key tops and the underside.
- The hinge, the wires through it and a drop while closed are part of the tests.

## The charger

The device comes without a charger. The least that one must offer:

- USB-C with USB Power Delivery, and both **5 V at 3 A and 9 V at 3 A**, 27 W.
- Both on the port that is used, also while the other ports of the charger are
  in use: many chargers share their power. What counts is the output that is
  printed on the charger, not its total power; a charger of 20 W or 25 W does
  not reach 3 A at 9 V.
- A USB-C to USB-C cable rated for 3 A. A cable from USB-A does not do, even one
  rated for 3 A: it cannot negotiate USB Power Delivery and announces only the
  default current.
- It complies with the safety standard for such chargers where it is used,
  normally IEC 62368-1 or the national standard made from it.

**The 27 W are calculated and provisional; nothing was measured.** The load that
the supply is designed for is about 21 W on the 5 V rail. A charger of 15 W
cannot carry it whatever the losses are, and 27 W is the smallest rating at
which USB Power Delivery requires both 5 V at 3 A and 9 V at 3 A. The figure is
looked at again after the measurements on the bench.

What to expect:

- **A connected charger does not promise that the battery stays full.** With
  pouch packs it probably loses charge under full load with any charger,
  because the charging current is set for one pack; this is an inference and has
  to be measured.
- A charger with only 5 V at 3 A charges the device while it is lightly loaded,
  and while it is off if the design charges with no system running. For the
  pouch packs that is not decided.
- A port that offers only the default USB current, as on many computers, charges
  it very slowly.

Never connect a supply that puts more than 5 V on USB-C without negotiating it,
or any charger to another connector than the charging port.

Chargers tested so far:

| Charger, model and rating | Offers | Cable | Form, battery and board revision | State and load | Negotiated | Battery current, + charging | Result | Record |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |

None has been tested, so the table is empty.

## Sending and flying

These are general rules as read in December 2026, by air in the edition for
2026. They change every year, so look up the rules in force and ask the carrier
or the airline each time.

- A type of cell or battery travels only if it has passed the tests of UN 38.3,
  and its maker can give the test summary. A battery made of tested cells is a
  type of its own and needs its own test.
- **Two packs that were tested one by one are not thereby tested as a pair.**
  When a device joins them, that counts as not shown until their maker confirms
  in writing that the test covers them joined, or the joined battery has been
  tested.
- **Until the tests are shown for the battery that is fitted, neither that
  battery nor a device with it is sent or taken on an aircraft.** In the United
  States, taking it along in one's own car for private purposes is not covered
  by the transport rules; handing it to a carrier is. The law has stricter rules
  for prototypes that were not tested, and never lets them on a passenger
  aircraft. Using these rules is an exception that the person responsible
  decides, after asking the carrier.
- In the United States, cells of up to 20 Wh and batteries of up to 100 Wh that
  go by road or rail are exempt from most of the papers, but not from the rules
  on packing and marking
  ([49 CFR 173.185](https://www.ecfr.gov/current/title-49/section-173.185)). **A
  pack with a single cell counts as a cell, whatever it is called.** With an
  extra mark on the package that forbids aircraft and ships, the limits there
  are 60 Wh and 300 Wh.
- **By air, batteries that are sent alone travel only on cargo aircraft and with
  full papers, however small they are.** Sent alone or beside a device, they are
  charged to at most 30 %
  ([IATA guidance](https://www.iata.org/contentassets/05e6d8742b0047259bf3a700bc9d42b9/lithium-battery-guidance-document.pdf)).
- A passenger may take batteries of up to 100 Wh each. Spare ones go in the
  cabin with their contacts covered. A device in checked baggage must be
  completely switched off, which sleep and hibernation are not, and protected
  against starting by itself
  ([49 CFR 175.10](https://www.ecfr.gov/current/title-49/section-175.10)). The
  everyday shutdown of this device is a standby, from which its alarm clock can
  start it, and does not count. **Take it into the cabin.** If it has to be
  checked, stop the alarm clock and disconnect the battery first; a battery that
  was taken out goes into the cabin as a spare one.
- The energy in watt-hours is written on the battery.
