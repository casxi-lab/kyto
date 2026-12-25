# Measurements

This page says how a measurement taken by hand on kyto's hardware is made and
written down: the supplies, temperatures, consumption, signals and displays of
development boards, test boards and the device. What the bench tool measures in
a run is in its receipt, which has [a format of its own](bench/formats.md).

No measurement has been recorded in this form yet, apart from the
[example](#an-example) at the end, which fills the form with an older reading.

## What a result says

kyto settles how something is measured. Which load the real system puts on the
hardware, and whether a result is good enough for it, is settled by the project
that runs that system, krepi. So a record states observations, and:

- a result under the [reference
  environment](../tools/reference-environment/README.md) does not stand for one
  under krepi;
- a result on a Raspberry Pi 5 does not stand for a Compute Module 5;
- a result on a bare board does not stand for the device, and the temperature of
  a heat sink does not stand for that of an enclosure;
- a result on one sample is one sample, and its record says so.

A value is judged only against a limit that was registered, with its source,
before the measurement. Without one the value is recorded and not judged. A
limit chosen after the reading is not a limit.

## The five groups of a record

Every record has the five groups below, and every field in them. A field without
a value says one of three things:

- `not measured`: a reading that nobody took, or that is not on record;
- `unknown`: anything else that has an answer which is not at hand, such as the
  revision of a board that nobody wrote down;
- `not applicable`, and why.

No field is left empty, and nothing is filled in from memory or from what is
usual.

| Group | Fields |
| --- | --- |
| **Object** | What was measured, its manufacturer and model; the design commit for a board of kyto's own; the revision of the board; kyto's own number for the sample; how it was cooled, enclosed and placed; its supply, and what else was connected to it |
| **Software** | The version and settings of the bootloader; the system with its version, or `none`; the version of the reference environment, marked as a reference and not evidence for krepi; the load, by the name and the arguments of its script |
| **Method** | Who took it, as a role and not by name; the date and the time in UTC; the points measured, where the ground was taken, and a photograph for each point; the instruments by manufacturer and model, their range and kyto's own number for them, and their calibration; the ambient temperature and where it was taken; the interval between readings; the time under load; the number of repetitions, and what was done again for each; for [full load](#full-load) and for [displays](#displays) what those sections ask for |
| **Result** | For each quantity one row: nominal value, measured value with its uncertainty, unit, and every single reading; the parts of the uncertainty; for a [steady temperature](#steady-temperature) both means and the shift; what was seen besides, such as flags, resets and noises; what was not measured |
| **Source** | The file name and the SHA-256 of each raw file and photograph; the source of every nominal value and limit, with document, version and page; the plan or step list that was followed, and where the work departed from it |

Raw files and photographs are kept outside this repository, which holds the
tables. A record in this repository has no serial number, MAC address, network
address, name of a person or path on a computer. Before a photograph is named
in a record, its content is checked for them too.

## Nominal and measured values

They are in separate columns, and neither fills a gap in the other. The nominal
value is what a datasheet, a schematic or a setting says, and it has a source.
The measured value was read on the object. When nothing was read, the measured
column says `not measured`, even if the nominal value is certain.

The same holds for the settings of an instrument. A supply that is set to 5.1 V
has a nominal 5.1 V; the measured value is what a meter shows at the point where
the board takes it.

## Uncertainty

A measured value is written as $x \pm U$ with a coverage factor $k = 2$, for
example $5.093 \pm 0.004\ \mathrm{V}$. $U$ has at most two significant digits,
and the value ends at the same decimal place. It is

$$U = 2\sqrt{u_1^2 + u_2^2 + \dots}$$

where each $u_i$ is one standard uncertainty, and the record lists them. The
measured value $x$ is the mean of the repeated values, after the corrections.

- **Repetition.** The standard deviation of the $n$ repeated values, calculated
  with $n - 1$, divided by $\sqrt{n}$. Three values give a rough figure only,
  which is one reason why every single value is in the record.
- **Instrument.** $a/\sqrt{3}$, from the limits $\pm a$ that its manufacturer
  gives for the range, the temperature and the time since calibration. The
  uncertainty in a calibration certificate does not take their place: it says
  how well the instrument was compared on that day, and leaves out the error
  that was found and the drift since. It is used only when the readings are
  corrected by the errors that the certificate lists. It is then divided by its
  own $k$, and drift, temperature and resolution are added as parts of their
  own.
- **Set-up.** What is left of the effects of the set-up after they were
  corrected, such as how well the drop along a lead is known, and what the place
  and the pressure of a probe change from one time to the next.

An effect that shifts every reading in one direction is not hidden in $U$. It is
corrected, or named with its sign and size beside the result. When a part cannot
be stated, $U$ is `unknown`, and the record says which part is missing. A
manufacturer's limit alone is not $U$, and is labelled as what it is.

## Instruments

An instrument **without a valid calibration certificate gives observations
only**: its readings are recorded, marked "observation", and nothing is judged
by them. A certificate names the model, the serial number, the date and a
traceable standard, and says that the instrument passed. The certificate of a
manufacturer that comes with an instrument is one. A statement that an
instrument was "inspected", a description of how a maker calibrates, and a
seller's own test sheet are not. It is valid for the interval that the
manufacturer gives, from the day that the manufacturer names; when none is
given, for 12 months from the date of the certificate.

A judgement that was made while the certificate was valid stands after it
expires. Readings between that day and the next calibration are observations,
and stay so even if the calibration finds the instrument within its limits. If
it finds the instrument outside them, what was judged with it is measured again.

### Checks on the spot

For ten things a check on the spot takes the place of the certificate. **The
list is closed**: it holds for these things only, and neither a step list nor an
operator adds to it. "The multimeter" is one with a valid certificate, except in
the first row.

| What is judged | Read with | The check, and the largest difference |
| --- | --- | --- |
| Whether the 5 V of the bench is on | INA228 monitor | Against any multimeter when it is fitted: 25 mV |
| Whether the error of a recorded delay is within 2 ms, and whether the delay from input to display plus that error is within its registered limit | Time stamps of a Pico 2 | The spread of at least 100 calibration events; the record says how the two clocks are aligned |
| Whether the supply node is above 3.05 V, less the error, when the shutdown is complete | INA228 monitor | Against the multimeter near 3.05 V: 10 mV |
| Whether charging has stopped | INA228 monitor | The zero with the charger off; the current that counts as stopped is set beforehand, above the change of the zero |
| Capacity of a battery, and the error of its gauge | INA228 monitor | Against the multimeter at 0.4, 0.9 and 2.5 A: 0.5 %; near 3.05 V: 10 mV; the error of its time base is in $U$, or the clock of the host is used |
| Temperature rise beside the pins of a connector, and of a battery | Thermocouple wires on a logger with a certificate | All junctions in one cup of water at about 50 °C: 1 °C between them, which is taken off the readings; in ice water: 1 °C from 0 °C |
| Whether a battery has reached the temperature at which the test stops | The same | The same. If it fails beforehand, the session does not start; if it fails afterwards, its temperatures are void. The limit is moved inwards by the error |
| Torque of the hinges | A scale and an arm of 100 mm | A 1 kg weight with a certificate gives the factor for all readings: 0.05 % between before and after; zero: 0.3 g |
| The 100 mm scale on a paper print | A caliper | A gauge rod of 25 mm: 0.03 mm |
| How far a hinge moves within 10 minutes | An angle gauge | Only the difference of two readings is used; its error is the spread of 10 repeats on the spot |

The first two are checked once, the last one during the session, and the others
before and after every session. The values are in the record. If a check fails,
the readings of that session are observations. The wires of a thermocouple have
no certificate, so they are checked even when their logger has one.

## Repetitions

Three, unless the plan of a measurement says otherwise and why. Each starts from
the beginning: the supply off, the object back at ambient temperature, the same
steps again. When a heat sink or a thermal pad is part of what is compared, at
least one repetition takes it off and mounts it anew with a new pad, because the
mounting often changes more than the reading.

A repetition that went wrong is not dropped. It stays in the record with the
reason, and another one is added.

## Steady temperature

A temperature under load is read when it no longer rises. That is so when all
of this holds:

1. the load has run for at least 30 minutes;
2. for every temperature, less the ambient temperature at the same moment, the
   mean over the last 10 minutes differs from the mean over the 10 minutes
   before by less than 0.5 °C.

The result is how far the temperature is above the ambient temperature: the mean
of that difference over the last 10 minutes. The mean ambient temperature of the
same 10 minutes stands beside it, and the two add up to the temperature itself.
**Both means of rule 2 are in the record.** If the rule is not met after 2
hours, the record says `steady state not reached` and gives the last two means;
that value is not used as a steady temperature.

Means are compared because the sensor of the processor moves in steps of about
half a degree, and a fan that starts and stops moves the temperature with it.
The ambient temperature is taken away so that a warming room does not look like
a warming board.

**As long as the load, the clock, the fan and the ambient temperature stay the
same, the result is a little too low and not too high**, because the temperature
still creeps up. For a body that warms with the time constant $\tau$, the
longest one if it has several, the last mean is below the final value by at most

$$\Delta = \frac{0.5\ {}^\circ\mathrm{C}}{e^{10\ \mathrm{min}/\tau} - 1}$$

which is 0.3 °C for 10 minutes, 0.8 °C for 20, 1.3 °C for 30 and 2.8 °C for 60.
These are calculated, not measured. The shift is not part of $U$; the record
names its direction and size. Two things change it:

- **The clock is reduced, or the fan goes to another speed.** The two means can
  then lie on both sides of a peak, agree, and be too high. The 30 minutes start
  again at the change, and the 2 hours do not. A fan or a clock that keeps going
  back and forth is not such a change: the means contain it, and the record says
  so. Whenever the last mean is lower than the one before, the record says that
  too, and does not call the result too low.
- **The ambient temperature drifts.** The object follows the room late, so in a
  room that warms, the result is lower by the rate of change times $\tau$, on
  top of $\Delta$; in a room that cools, it is higher. The record says by how
  much the ambient temperature changed in the last 20 minutes.

The rule was made for boards in the open. In an enclosure the time constant is
longer, so the rule is looked at again before the first measurement of an
enclosed device.

How it is read:

- One reading every 10 seconds or more often, all temperatures at the same
  moments; the record gives the interval.
- The ambient temperature is taken by a sensor of the same logger, in the open
  air, level with the object and about 20 cm to its side, outside the air stream
  of a fan and of the object. The record says where it was.
- The sensor inside a processor gives the temperature of the chip and no
  surface. It has no certificate, so it gives observations. Surfaces are
  measured with thermocouples; a thermal camera only finds where the hottest
  spot is.
- A thermocouple that came off or lost contact makes its column invalid from
  that moment, and the table shows it as `invalid`, not as a temperature.

## Full load

The record of a measurement under full load names three things besides the
fields above: the cooling, the ambient temperature and the limits on the power,
which are the current limit of the supply and the power limit that is set in the
system, or that there was none. It runs to the steady state, and its result is
the temperature, the clock of the processor, and the time at which the clock was
first reduced, or that this was not seen during the time measured.

It does not say that a board or the device "does not throttle". That depends on
the load, the room and the sample, and holding the full clock under a permanent
full load is not a goal of the design.

## Displays

The screens of the device light up by themselves; there is no backlight. What a
display draws and how bright it is depends on two things, which a record
gives separately:

- the **brightness command**, as the value that is sent to the panel;
- the **picture**, one of the fixed ones: all black, all white, a grey of half
  the code value, and a white area of a tenth of the screen in the middle on
  black.

Both are nominal. A luminance is a measured value only if a calibrated meter
read it; a photodiode gives ratios and times.

## The form

```markdown
## <what was measured>, <date>

| Group | Field | Value |
| --- | --- | --- |
| Object | Manufacturer and model | |
| Object | Design commit | |
| Object | Board revision | |
| Object | Sample | |
| Object | Cooling, enclosure, position | |
| Object | Supply, and what else was connected | |
| Software | Bootloader, version and settings | |
| Software | System | |
| Software | Reference environment | <version>; a reference, not evidence for krepi |
| Software | Load | |
| Method | Taken by | |
| Method | Date and time (UTC) | |
| Method | Points and ground | |
| Method | Instruments, range, number | |
| Method | Calibration, or the check on the spot | |
| Method | Ambient temperature, and where | |
| Method | Interval, time under load | |
| Method | Repetitions | |
| Method | Limits on the power (full load only) | |
| Method | Brightness command and picture (displays only) | |
| Source | Raw files, name and SHA-256 | |
| Source | Photographs, one for each point, name and SHA-256 | |
| Source | Nominal values and limits from | |
| Source | Steps followed, and departures | |

| Quantity | Nominal | Measured, ± U (k = 2) | Unit | Single readings |
| --- | --- | --- | --- | --- |

Parts of U:
Both means, mean ambient temperature, its change, shift (steady temperature only):
Clock, and when it was first reduced (full load only):
Seen besides:
Not measured:
```

## An example

An older reading, written into the form afterwards. It shows what `unknown` and
`not measured` look like: the record of that day has no ambient temperature, no
calibration and no uncertainty, and none can be added now.

**Supply voltage of a Raspberry Pi 5 on the bench, 2026-11-21**

| Group | Field | Value |
| --- | --- | --- |
| Object | Manufacturer and model | Raspberry Pi 5 |
| Object | Design commit | not applicable: a bought board |
| Object | Board revision | revision code `d04171`, revision 1.1 |
| Object | Sample | unknown: it had no number then |
| Object | Cooling, enclosure, position | a heat sink; the rest unknown |
| Object | Supply, and what else was connected | a USB-C supply of 27 W, its cable cut and led through a relay and an INA228 power monitor; Ethernet; the debug UART; a resistor between pins 11 and 13 of the header; pin 39 to the ground of the power monitor |
| Software | Bootloader, version and settings | 2026-09-25; `POWER_OFF_ON_HALT` is 0, and it tries the network, then the SD card, then starts over; the other settings unknown |
| Software | System | none: of the four placeholder files on the network the bootloader loaded two, from which nothing starts |
| Software | Reference environment | none |
| Software | Load | none: the bootloader tried to start again and again |
| Method | Taken by | the operator of the bench |
| Method | Date and time (UTC) | 2026-11-21; read with the supply on at 08:57:17, 09:01:06 and 09:03:42; read with the supply off at 08:58:28, 09:02:16 and 09:04:53 |
| Method | Points and ground | the bare wire at the terminal of the power monitor on the side of the board; ground at the shell of a USB-A port of the board |
| Method | Instruments, range, number | Klein Tools MM325, DC 20 V range; it had no number |
| Method | Calibration, or the check on the spot | no certificate on record and no check, so every reading is an observation |
| Method | Ambient temperature, and where | not measured |
| Method | Interval, time under load | one reading in each state, about a minute after switching on and about 5 seconds after switching off |
| Method | Repetitions | 3; the supply was off between them, and nothing was wired anew |
| Source | Raw files, name and SHA-256 | `receipt.json` of three runs: 20261121T085617Z `36e1c3fe1028efff24a983d7dd9d89665c9bf0e7b5f49edfa71212b694068bac`; 20261121T090005Z `5211d6a1ed8300f1315201485ea974e122089a4355e89c52e9b5d17bf81429b1`; 20261121T090242Z `ea059972c8869b1a805546719f50aeafd79470da897a71b90a376adf0e143f68` |
| Source | Photographs, one for each point, name and SHA-256 | none with the probes in place. The wiring, before the last changes to it: `01-cable-splices.jpg` `0f4997fbf63988597678e6d3530ee56110db5ff5398a8d365a3b6d1bf0d8bd47`; `02-5832-terminal-header.jpg` `2e6c6d6b9d8d9312bfe0dcbee00a092a8c3c7672e1ac206b5bc47e78f373e21b`; `03-5832-4471-breadboard.jpg` `66a7f27241ef6304dc28d89e23a82f9c8bfdae805525452218d2e0853c101e2e`; `04-hub-relay-adapter.jpg` `ccc373fab7ae8f45f486d6fd6c87b9971be1c5a2c4cfe4197871831f119df94a`; `05-bench-overview.jpg` `0595ea3ec47013267e91b2614d92776f28b1e264a6d0bdded938d9e84d187a88` |
| Source | Nominal values and limits from | no nominal value on record; limits registered before the runs: 4.5 V or more counts as on, 0.6 V or less as off |
| Source | Steps followed, and departures | the bench's steps for confirming its power readings; the points were changed, because the cable had no terminals |

| Quantity | Nominal | Measured, ± U (k = 2) | Unit | Single readings |
| --- | --- | --- | --- | --- |
| Voltage, supply on | unknown | 4.96, U unknown | V | 4.96, 4.96, 4.96 |
| Voltage, supply off | unknown | 0.10, U unknown | V | 0.10, 0.10, 0.09 |

Parts of U: only the repetition is known. The error of the multimeter and what
the probes add are not on record.

The readings were sorted by the two limits at the time. Under the rules of this
page they are observations, because the multimeter had no certificate.

Seen besides:

- With the supply on, the power monitor read about 5.09 V. After switching off,
  its last values in the three runs were 0.44, 0.47 and 0.46 V, about 1.3
  seconds after the switch and still falling. It measures on the supply side of
  its shunt resistor, and the multimeter read on the side of the board, against
  another ground. The values are not averaged, and the record does not explain
  the difference.
- The bench tool rated the third run as failed, because the bootloader was
  trying the SD card when the time was up. That has nothing to do with the
  voltage.
- After the photographs an adapter with an SSD was taken off the board, and a
  supply module and an LED off the breadboard.

Not measured: the voltage at the board's own connector, the temperature of the
board, and the flags for a low supply voltage.
