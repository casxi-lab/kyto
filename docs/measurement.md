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

- a result under the [reference environment](../tools/reference-environment/README.md)
  does not stand for one under krepi;
- a result on a Raspberry Pi 5 does not stand for a Compute Module 5;
- a result on a bare board does not stand for the device, and the temperature of
  a heat sink does not stand for that of an enclosure;
- a result on one sample is one sample, and its record says so.

A value is judged only against a limit that was registered, with its source,
before the measurement. Without one the value is recorded and not judged. A
limit chosen after the reading is not a limit.

## The five groups of a record

Every record has the five groups below, and every field in them. A field whose
value is not known says `unknown`; one that does not apply says `not
applicable`, and why; one that was left out says `not measured`. No field is
left empty, and nothing is filled in from memory or from what is usual.

| Group | Fields |
| --- | --- |
| **Object** | What was measured, its manufacturer and model; the design commit for a board of kyto's own; the revision of the board; kyto's own number for the sample; how it was cooled, enclosed and placed; what was connected to it |
| **Software** | The version and settings of the bootloader; the system with its version, or `none`; the version of the reference environment; the load, by the name and the arguments of its script |
| **Method** | Who took it, as a role and not by name; the date and the time in UTC; the points measured, where the ground was taken, and a photograph for each point; the instruments by manufacturer and model, their range and kyto's own number for them, and their calibration; the ambient temperature and where it was taken; the interval between readings; the time under load; the number of repetitions, and what was done again for each |
| **Result** | For each quantity one row: nominal value, measured value with its uncertainty, unit, and every single reading; what was seen besides, such as flags, resets and noises; what was not measured |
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

where each $u_i$ is one standard uncertainty, and the record lists them:

- **Repetition.** The standard deviation of the repeated values divided by the
  square root of their number. Three values give a rough figure only, which is
  one reason why every single value is in the record.
- **Instrument.** From its calibration certificate if that states an
  uncertainty; otherwise from the limits $\pm a$ that its manufacturer gives for
  the range, the temperature and the time since calibration, as $a/\sqrt{3}$.
- **Set-up.** What the way of measuring adds, such as the drop along a lead, the
  contact of a thermocouple, or the resolution of a scale.

An effect that shifts every reading in one direction is not hidden in $U$. It is
corrected, or named with its sign and size beside the result. When a part cannot
be stated, $U$ is `unknown`, and the record says which part is missing. A
manufacturer's limit alone is not $U$, and is labelled as what it is.

## Instruments

An instrument **without a valid calibration certificate gives observations
only**: its readings are recorded, marked "observation", and nothing is judged
by them. A certificate names the model, the serial number, the date and a
traceable standard, and says that the instrument passed. The certificate of a
manufacturer that comes with an instrument is one; a statement that an
instrument was "inspected" is not. It is valid for the interval that the
manufacturer gives, or for 12 months when none is given.

For a few quantities a check on the spot can take the place of the certificate.
The step list then names the reference, the points and the largest difference
allowed, the check is done before and after the measurement, and its values are
in the record. If it fails, the readings of that session are observations.

A judgement that was made while the certificate was valid stands after it
expires. If a later calibration finds the instrument out of its limits, what
was judged with it is measured again.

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

The result is the mean over the last 10 minutes. **Both means are in the
record.** If the rule is not met after 2 hours, the record says `steady state
not reached` and gives the last two means; that value is not used as a steady
temperature.

Means are compared because the sensor of the processor moves in steps of about
half a degree, and a fan that starts and stops moves the temperature with it.
The ambient temperature is taken away so that a warming room does not look like
a warming board.

**The result is a little too low, never too high**, because the temperature
still creeps up. For a body that warms with one time constant $\tau$, the last
mean is below the final value by at most

$$\Delta = \frac{0.5\ {}^\circ\mathrm{C}}{e^{10\ \mathrm{min}/\tau} - 1}$$

which is 0.3 °C for 10 minutes, 0.8 °C for 20, 1.3 °C for 30 and 2.8 °C for 60.
These are calculated, not measured. The shift is not part of $U$; the record
names it. The rule was made for boards in the open. In an enclosure the time
constant is longer, so the rule is looked at again before the first measurement
of an enclosed device.

How it is read:

- One reading every 10 seconds or more often, all temperatures at the same
  moments; the record gives the interval.
- The ambient temperature is taken by a sensor of the same logger, in the open
  air, level with the object and about 20 cm to its side, outside the air stream
  of a fan and of the object. The record says where it was.
- The sensor inside a processor gives the temperature of the chip and no
  surface. Surfaces are measured with thermocouples; a thermal camera only finds
  where the hottest spot is.
- A thermocouple that came off or lost contact makes its column invalid from
  that moment, and the table shows it as `invalid`, not as a temperature.

## Full load

The record of a measurement under full load names three things besides the
fields above: the cooling, the ambient temperature and the limit on the power,
or that there was none. It runs to the steady state, and its result is the
temperature, the clock of the processor, and the time at which the clock was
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
| Object | Connected to it | |
| Software | Bootloader, version and settings | |
| Software | System | |
| Software | Reference environment | |
| Software | Load | |
| Method | Taken by | |
| Method | Date and time (UTC) | |
| Method | Points and ground | |
| Method | Instruments, range, number | |
| Method | Calibration | |
| Method | Ambient temperature, and where | |
| Method | Interval, time under load | |
| Method | Repetitions | |
| Source | Raw files, SHA-256 | |
| Source | Nominal values and limits from | |
| Source | Steps followed, and departures | |

| Quantity | Nominal | Measured, ± U (k = 2) | Unit | Single readings |
| --- | --- | --- | --- | --- |

Seen besides:
Not measured:
```

## An example

An older reading, written into the form afterwards. It shows what `unknown`
looks like: the record of that day had no ambient temperature, no calibration
and no uncertainty, and none can be added now.

**Supply voltage of a Raspberry Pi 5 on the bench, 2026-11-21**

| Group | Field | Value |
| --- | --- | --- |
| Object | Manufacturer and model | Raspberry Pi 5 |
| Object | Design commit | not applicable: a bought board |
| Object | Board revision | revision code `d04171`, revision 1.1 |
| Object | Sample | unknown: it had no number then |
| Object | Cooling, enclosure, position | a heat sink; the rest unknown |
| Object | Connected to it | a relay and an INA228 power monitor in the 5 V line, Ethernet, the debug UART |
| Software | Bootloader, version and settings | 2026-09-25; settings unknown |
| Software | System | none: the bootloader loaded two placeholder files from the network, from which nothing starts |
| Software | Reference environment | none |
| Software | Load | none: the bootloader tried to start again and again |
| Method | Taken by | the operator of the bench |
| Method | Date and time (UTC) | 2026-11-21; on at 08:57:17, 09:01:06 and 09:03:42; off at 08:58:28, 09:02:16 and 09:04:53 |
| Method | Points and ground | the bare wire at the terminal of the power monitor on the side of the board; ground at the shell of a USB-A port of the board |
| Method | Instruments, range, number | Klein Tools MM325, DC 20 V range; it had no number |
| Method | Calibration | unknown, so every reading is an observation |
| Method | Ambient temperature, and where | unknown |
| Method | Interval, time under load | one reading in each state, about a minute after switching on and a few seconds after switching off |
| Method | Repetitions | 3; the supply was off between them, and nothing was wired anew |
| Source | Raw files, SHA-256 | the receipts of the three runs: `36e1c3fe1028efff24a983d7dd9d89665c9bf0e7b5f49edfa71212b694068bac`, `5211d6a1ed8300f1315201485ea974e122089a4355e89c52e9b5d17bf81429b1`, `ea059972c8869b1a805546719f50aeafd79470da897a71b90a376adf0e143f68` |
| Source | Nominal values and limits from | not stated in the record |
| Source | Steps followed, and departures | the bench's steps for confirming its power readings; the points were changed, because the cable had no terminals |

| Quantity | Nominal | Measured, ± U (k = 2) | Unit | Single readings |
| --- | --- | --- | --- | --- |
| Voltage, supply on | not stated | 4.96, U unknown | V | 4.96, 4.96, 4.96 |
| Voltage, supply off | not stated | 0.10, U unknown | V | 0.10, 0.10, 0.09 |

Seen besides: the power monitor read about 5.09 V in the same periods, at its
own terminals. The two points differ, so the values are not averaged, and the
record does not explain the difference.

Not measured: the current, the voltage at the board's own connector, any
temperature, and the flags for a low supply voltage.
