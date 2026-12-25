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
| 1 | [Battery protection](#1-battery-protection) | both | not designed; one gap is known | — |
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

The state of a requirement on the hardware is one of `not designed`, `not
measured`, `design checked`, `met` and `not met`. Numbers 9 to 11 are rules of
work; their state is `not used yet` or `followed`. Whoever changes a state links
the record that shows it, in the same change. A requirement is not removed
because a design does not meet it.

What is measured follows the page on [measurements](measurement.md): the limit
is registered first, and a reading of an instrument without a valid calibration
certificate, or a check on the spot that the page allows in its place, is an
observation. An observation does not turn a state into `met`.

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
real battery is not short-circuited or overcharged to test it (number 11).

**Known gap.** For the battery of two pouch packs, the parts considered so far
have no hardware that cuts off a discharge at too high a temperature; only the
system could react to the sensor. Until a design closes the gap, or the project
decides otherwise and says why, this requirement cannot be met with that
battery.

### 2. Polarity and overcurrent

**Requirement.** Connecting the battery, a charger or a device the wrong way
round, as far as the connector lets one, damages nothing and heats nothing.
Every output that leaves a board has an overcurrent limit.

**Verification.** Each connector is looked at for its keying and its order of
pins; then a supply with a current limit is connected in reverse once, and the
limit of each output is triggered once.

### 3. Battery compartment

**Requirement.** Nothing sharp, no screw end and no loose hard part faces the
battery. A force on the enclosure does not pass through the battery. There is
room for it to swell.

**Verification.** The clearances in the model; then a trial fit and a press with
a dummy block of the same size and mass, whose surface is inspected for marks.
No real battery is pressed or pierced.

### 4. Disconnecting and replacing the battery

**Requirement.** A fitted battery can be disconnected. It is replaced only with
tools, with the device off and the charger unplugged, and always as the whole
set; it is not hot-swappable.

**Verification.** After disconnecting, the voltage and the current left at the
battery's connector; the steps of a replacement done once with a dummy block.

### 5. Surface temperature

**Requirement.** Every outer surface that a hand, a palm or a lap touches is
measured. The figure used for now is 48 °C for a contact of more than one
minute. **It has not been checked against the standard in force**: it was read
in a technical brief by UL about the first edition of IEC 62368-1 (2010), and
that standard is in its fourth edition. So temperatures are recorded, and
nothing passes or fails by this figure.

**Verification.** Thermocouples on the surface at a
[steady temperature](measurement.md#steady-temperature). On the landscape
handheld: the back and both grips. On the clamshell: the palm rest, the key
tops and the underside. A bare junction is insulated from every part that
carries a voltage. A thermal camera only finds the hottest spot.

### 6. Pins of a module that is off

**Requirement.** While the Compute Module 5 is powered down or off, no pin has
an external voltage, apart from the 5 V input and `VBAT`. That includes the
state after an orderly shutdown in which the 5 V supply stays on. Its datasheet
says "when CM5 is powered-down or off, there must be no external voltage applied
to any pin, otherwise CM5 might not power up again" (RP-008180-DS-9, release 5
of 2026-12-17, section 4.2.1, page 23).

**Verification.** In both states, with the 5 V supply removed and with it on
after a shutdown, every line that leaves the module is measured, with everything
connected that will be connected in use. The 3.3 V and 1.8 V rails stay at or
below 200 mV; the datasheet gives this figure for these two rails with `PMIC_EN`
held low (section 5.1, page 28), and it is used for no other pin. On every other
line the reading is recorded; a limit for one is set before the measurement.

### 7. Highest voltage on the 5 V input

**Requirement.** The 5 V input of the Compute Module 5 never exceeds 6.0 V, its
absolute maximum (RP-008180-DS-9, release 5, table 7 in section 4.3.1, page 25),
not even for a moment: not at power-up, not when a load is removed, and not when
the converter before it fails. A separate cut-off, which does not depend on that
converter, sees to the last case. A bench supply has none: before it feeds a
module directly, its overvoltage protection is set to 5.5 V and its output is
measured without the module, and the output is off while the module is
connected. That protection is too slow to count as the cut-off.

**Verification.** Without a module: an oscilloscope, first compared with a bench
multimeter at the same point and range, takes the peak at power-up, at the
removal of a load and at power-down; then the input of the cut-off gets the
worst voltage that a failed converter can pass on, and the peak behind it is
taken. The ground clip of a probe goes to the ground of the board and nowhere
else. The reading must leave room for the error of the oscilloscope: with the
one that the project has chosen, a peak of 5.94 V or more counts as not met, and
another one gets a limit of its own before it is used. The trip point of the
cut-off is measured too; the design of the supply sets its value.

### 8. Limited power on the 5 V rail

**Requirement.** Raspberry Pi asks that a supply for the Compute Module 5 is "a
limited power source or PS2 power source per IEC 62368-1" (product brief
RP-008181-DS-13). In the device the module is fed by an internal 5 V rail, so
the description of every power board says either that it adopts this, with what
limits the power and at which value, or that it does not, with the reason. The
values in the standard have not been read, and the description says so until
they have.

**Verification.** The limits of current and power in the schematic; then the
highest output with a single fault in the circuit.

### 9. First power-up of a board

**Rule.** A new board is first inspected and its resistances measured without
power. It is then powered from a supply with a current limit, one stage at a
time, and nothing further is connected until the readings of the stage are
right and the person responsible releases it. In one session only one board
with a connector for the Compute Module 5 gets power for the first time. The
first connection of a battery has a session of its own. A serial console is
connected only through an isolator that has been measured.

**Verification.** The list of steps with a signed reading for each. After a step
that failed, the work stops.

### 10. Charging and attendance

**Rule.** Batteries are charged and cycled only while somebody is there to watch
them. A test that runs unattended uses a battery simulator. Until the rules for
handling, storing and disposing of cells are written, no lithium cell is used;
a bench supply, a simulator or a dummy block takes its place.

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
- The charger circuit charges safely with the settings it has at power-up, with
  no system running.
- Charging stops outside the temperature range that the battery's specification
  gives, and also when the sensor is open or shorted.
- The connector of a battery cannot be put in the wrong way round, and polarity
  and voltage are measured before a battery is connected for the first time.
- The USB-C charging port takes power and never gives it.
- For long storage the battery is taken out. The clock is then set again.

| | Two pouch packs in parallel | Two cylindrical cells in series |
| --- | --- | --- |
| Protection | inside each pack; its limits cannot be changed | one circuit on kyto's battery board, whose limits are written and read back before cells are connected |
| Matching | the same type, batch and voltage before they are joined | matched cells, each voltage watched, balancing confirmed |
| When one half drops out | the other carries the whole load; whether it can is measured before the design is used | does not arise |
| Charge current | set for one pack, because the other may have dropped out | set for one cell |
| Fuse | one for each pack | in the battery board |
| Danger for the 5 V rail | the raised voltage exceeds its limit | the battery's voltage, up to 8.4 V, passes through a failed converter |
| In the compartment | room to swell, an even support, no bending | vents point away from the user and the module; the joint between the cells is insulated |

| | Landscape handheld | Clamshell |
| --- | --- | --- |
| Total load on the 5 V rail | no limit of its own yet | with pouch packs, about 21 W; calculated, and the measured sharing between the packs may lower it |
| Charging temperature | the range of the battery fitted | the range of the battery fitted; one candidate must not be charged below +10 °C |
| Where hands touch | the back and both grips | the palm rest, the key tops, the underside |
| Special to the form | a drop on the open screen, twisting | the hinge, wires through it, a drop while closed |

## The charger

The device comes without a charger. The least that one must offer:

- USB-C with USB Power Delivery, and both **5 V at 3 A and 9 V at 3 A**, 27 W.
- A USB-C to USB-C cable rated for 3 A. A cable from USB-A carries less.
- It complies with the safety rules for such chargers where it is used.

**The 27 W are calculated and provisional; nothing was measured.** The load that
the supply is designed for is about 21 W on the 5 V rail. A charger of 15 W
cannot carry it whatever the losses are, and the next step of USB Power Delivery
is 27 W. The figure is looked at again after the measurements on the bench.

What to expect:

- **A connected charger does not promise that the battery stays full.** With
  pouch packs it probably loses charge under full load with any charger,
  because the charging current is set for one pack; this is an inference and has
  to be measured.
- A charger with only 5 V at 3 A charges the device while it is off or lightly
  loaded.
- The port of a computer charges it very slowly.

Never connect a supply that puts more than 5 V on USB-C without negotiating it,
or any charger to another connector than the charging port.

Chargers tested so far:

| Charger, model and rating | Offers | Cable | Form, battery and board revision | State and load | Negotiated | Battery current, + charging | Result | Record |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |

None has been tested, so the table is empty.

## Sending and flying

These are general rules as read in December 2026. They change every year, so
look up the rules in force and ask the carrier or the airline each time.

- A type of cell or battery travels only if it has passed the tests of UN 38.3,
  and its maker can give the test summary. A battery made of tested cells is a
  type of its own and needs its own test.
- **Until that is shown for the battery fitted, a device with a battery is not
  sent and not taken on an aircraft.** Taking it along in one's own car is not
  covered by these transport rules; handing it to a carrier is.
- In the United States, cells up to 20 Wh and batteries up to 100 Wh go by road
  with simplified papers
  ([49 CFR 173.185](https://www.ecfr.gov/current/title-49/section-173.185)).
  Above that, and for prototypes that have not passed the tests, stricter rules
  apply; ask first.
- By air, batteries that are sent alone or beside a device are charged to at
  most 30 %
  ([IATA guidance](https://www.iata.org/contentassets/05e6d8742b0047259bf3a700bc9d42b9/lithium-battery-guidance-document.pdf)).
- A passenger may take batteries of up to 100 Wh each. Spare ones go in the
  cabin with their contacts covered. A device in checked baggage is completely
  switched off and protected against starting by itself
  ([49 CFR 175.10](https://www.ecfr.gov/current/title-49/section-175.10)). Its
  alarm clock must not be able to start it; better, take it into the cabin.
- The energy in watt-hours is written on the battery.
