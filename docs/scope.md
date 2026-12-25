# Scope

This page describes the complete target scope of kyto: what it will provide,
which other parts of casξ it works with, and the status of each part. The two
forms, the compute module they are built on, the screen panel of both forms
(DXQ667003-V0, a 6.67 in 20:9 flexible AMOLED) and the keyboard switch family
and controller of both forms (Snaptron F-Series metal domes with a custom
printed and die-cut membrane overlay and a Raspberry Pi RP2040 USB HID
controller) are fixed. The battery and power circuit are narrowed to two
candidate designs, which will both be prototyped before one is chosen. No other
part of the device has been chosen, and the key count, the key pitch and the
arrangement within each form remain open.
kyto has no design files or models of the device yet. The bench tool, the board
descriptions, the run plans and receipts, the bench self-test, the input
injection and display capture and the environment for measurements are partly
written: the bench tool runs run plans on a bench of the devices that it has
drivers for and on simulated devices, the bench self-test has run on simulated
devices and on a bench, and the input injection and display capture have
interfaces, simulated devices on which run plans use them, the packets and the
decisions of the injector, which no image uses yet, and a first image of its
firmware that only starts its chip and must not be written to a board yet, but
no drivers yet, and no board has run the environment for measurements; every
other part has the status `planned`.

| Status | Meaning |
| --- | --- |
| `planned` | Described on this page; nothing is designed, modelled, written, built or fitted |
| `partial` | Part of the item is designed, modelled, written, built, measured or fitted; the row links each record and states what remains |
| `built` | The item is designed, modelled or written, and made in a stated revision. Its electrical results, design rule checks, power-flow results, dimension checks, interference checks, print checks, fit tests and bench checks are recorded separately and linked from the row; this status does not say that any of them passed |

When a part changes status, the same change gives its row the new status and
links its design files, models, programs and records.

## Responsibilities

kyto designs the hardware of a portable device in two forms, a landscape
handheld and a clamshell, both built on the Raspberry Pi Compute Module 5, and
the bench used to check it:

- **Electrical design.** A carrier board for each form holds the circuits that
  power, boot and debug the compute module and connects the input, display
  and power parts to it; these circuits are one design shared by both carrier
  boards, and the compute module itself is not redesigned. The development
  boards are the whole Raspberry Pi 5 board and the Compute Module 5 in its
  official IO board. The work covers the choice of the screen and
  keyboard of each form and of the power parts, the circuits and boards around
  them, the bills of materials and manufacturing outputs, and the measurements
  that show what the hardware does: electrical rule checks, wiring, signals,
  power consumption, the power flow and tests on built boards.
- **Structural design.** The whole-device assembly, the enclosure, the keycaps
  and key mechanism, the thermal parts, parametric models and printed test
  parts. It checks dimensions, interference, key travel, prints and the fit of
  the actual parts. Paper mockups and partial prints verify the layout first;
  the three-dimensional fit is checked before each carrier board is frozen;
  each enclosure is frozen only after fit tests with the actual parts.
- **Hardware-in-the-loop bench.** A bench tool and bench hardware that run
  images on real boards and record what happens, without depending on any one
  bench or on the system under test. The same bench serves the checks of
  kyto's own hardware and the runs of the systems built for the device. A
  whole Raspberry Pi 5 board, which has the same processor and I/O controller
  as the compute module, is a development board and the first board the bench
  will support.

The detailed dimension sources and the PCB and electrical sources are both
kept in kyto; they are checked against the same revision before either is
released, with nominal and measured dimensions recorded separately.

Other parts of casξ work with kyto's hardware:

- **krepi**, the operating system, will drive it. It provides the display
  and input drivers, the power management service (battery level, charging
  state, backlight, sleep and saving before a low-battery shutdown), the
  temperature and fan policy, which depends on kyto's thermal design, and the
  controlled shutdown. It decides the display, input and rendering stack that
  the screen and keyboard connect to. krepi will obtain its results on the
  Raspberry Pi 5 by running a pinned revision of kyto's bench tool against
  its own images, and it decides which runs it needs and what they must show.
  The joint tests of the hardware with the real system, including the
  measurements of heat and energy under sustained load, belong to krepi.
- **kosmo**, the desktop environment and application framework, draws into
  the surfaces that appear on the screen and builds its interaction on the key
  layout.

## Target scope by part

### Electrical design

| Part | What kyto will provide | Works with | Status |
| --- | --- | --- | --- |
| Product screen | For each form, a screen module and its connection to the compute module: resolution, orientation, pixel format, interface, update regions, backlight and refresh target, and the electrical interface and timing that krepi's display driver uses. For the landscape handheld, the chosen panel is DXQ667003-V0, a 6.67 in 20:9 flexible AMOLED bare panel (1080 × 2400 native portrait used rotated in landscape as 2400 × 1080, active area 69.552 × 154.56 mm, outline 71.532 × 165.16 × 0.36 mm requiring a rigid front cover and backing, 40-pin FPC, operating temperature −20 to 70 °C). Its primary interface is native 4-lane MIPI DSI on the RP1 DSI host with hardware tear-effect (TE) on an RP1 GPIO and an external S-Wire AMOLED PMIC driven directly by the panel's `OLED_EN` and `EL_CTRL` outputs; an internal 50 × 50 × 6.5 mm bay is retained for an HDMI-to-MIPI fallback on BCM2712 HDMI0 (leaving HDMI1 for external and test output). Software rotation runs in kosmo compositing, and minimal recovery bitmaps use the native 1080 × 2400 portrait orientation; the panel's on-cell touch layer is unused in the initial product release. Known limits to verify with a formal datasheet and samples before board bring-up: display driver IC identity, exact 40-pin connector part number and mating receptacle, supply rail voltage ranges and current draw, power sequencing, initialization sequence, compatible external S-Wire PMIC part and pulse table, minimum FPC bend radius and OLED lifetime. The clamshell uses the same panel with the same primary interface. It mounts the panel rotated by 270° counterclockwise, where the landscape handheld uses 90°, so the software rotation and the content of the recovery bitmaps differ between the two forms while their size and format are the same. The panel's own FPC folds behind the panel and does not cross the hinge; a separate cable carries its signals and supply rails through the hinge. One of the two clamshell layouts under comparison has a bay for the HDMI-to-MIPI fallback; the other has none and depends on the compute module driving the panel directly. The panel has no backlight to turn off, so when the lid closes the carrier board must cut the enable or the input of the panel's PMIC in hardware, even when krepi is not running. Further limits to verify for the clamshell: the number of bends that the FPC allows, the bend radius and number of bends of the chip-on-plastic tail in the layout that folds it, and the height behind the panel after folding. Until the module exists, development uses a separate display | krepi display driver and service; the enclosure's screen window and mounting | `planned` |
| Keyboard | For each form, the key count and layout, the switches, the key matrix and its debouncing, and the path by which key presses reach the compute module: USB HID on the RP1 xHCI ports, at a root port or behind a single-tier hub, or I2C on the RP1 with a GPIO interrupt or polling; a key matrix is not scanned directly through the compute module's GPIO. Press and release, including the modifier keys, reach the software through krepi's input driver. Key repeat, long presses, combinations and the key layers are produced in kosmo's display server. A short press of the stop key cancels the job that has the focus through the display server; a long press of the reserved stop key is recognized by krepi's input driver and goes directly to the root supervisor. For the landscape handheld, the chosen switches are Snaptron F-Series four-legged metal domes (default F08400 on standard Peel-N-Place sheet PNP-08, or 6 mm / 7 mm F-Series catalog domes on PNP-06 / PNP-07 or a custom Peel-N-Place array sheet when key pitch is below 12.70 mm) under a custom printed and die-cut membrane overlay, scanned by a Raspberry Pi RP2040 (QFN-56, B2 stepping) acting as a USB 2.0 Full Speed HID keyboard on the USB 2.0 pair of an RP1 xHCI USB 3.0 port or behind a single-tier internal USB hub (not on BCM2712 DWC2), with an optional dedicated RP1 GPIO line for the reserved stop key. The RP2040 firmware will report physical key press, release and modifier state only (key repeat and layer resolution run in kosmo, and reserved stop-key long-press recognition runs in krepi's input driver), declare a HID Boot Protocol keyboard interface for basic keys alongside a report-protocol path for extended keys, and drive layer-lock indicator LEDs only from host HID output reports; key backlighting is unpopulated. Known limits and undecided items: dome travel, lifetime qualification criteria, tape and custom membrane thickness, and individual dome specifications are not yet verified with formal manufacturer specifications and sample testing; key count, key pitch, dome force grade, layout, membrane supplier, keyboard PCB, external QSPI flash and 12 MHz crystal are not yet decided. The RP2040 firmware will follow the [rules of the firmware](../CONTRIBUTING.md#firmware). The clamshell uses the same kind of keyboard: F-Series domes of 6 mm or 7 mm on PNP-06 or PNP-07 sheets, because the 12.70 mm adhesive squares of PNP-08, the standard sheet for the 8.5 mm domes, do not fit the key pitch of the two layouts under comparison, under the same kind of membrane overlay and scanned by an RP2040 that reaches the compute module by the same USB path. That controller also reports the built-in pointing device, on an interface of its own so that the keyboard's boot protocol stays usable; the pointing device itself has not been chosen. The clamshell layout keeps a key that turns touch input off, because the panel has a touch layer. No keyboard line crosses the hinge. Further limits to verify for the clamshell: the thickness of the finished key stack, and whether pressure on the closed lid can press the keys. Until the keyboard exists, development uses a USB keyboard | krepi input driver; the keycaps and key mechanism; kosmo key layout | `planned` |
| Power | A battery with its charger and fuel gauge, the supply to the compute module and the power button. The shutdown flow saves state, stops computation, cuts power and powers up again as separate steps; a real power-off needs a power circuit outside the compute module. Battery capacity and runtime are fixed only after the consumption has been measured. The battery and power circuit are not chosen: two lithium-ion designs will both be prototyped. The plan is that one of them becomes the power circuit of both forms, which requires both forms to use the same kind of battery. The first design connects two pouch packs, each with its own protection board, in parallel. It uses one BQ25895 charger, a TPS61288 converter that boosts to 5 V, and a BQ27Z561-R2 fuel gauge on the carrier board. The second uses two 21700 cells in series, a BQ25798 charger, an LM61460 converter that steps down to 5 V, and a BQ28Z610-R1 in the pack that gauges, protects and balances the cells. In both designs a TPS25730D controller negotiates the power taken from the USB-C charging port. The pouch design allows thinner layouts, but it carries twice the battery current, it cannot power the device from the charger alone while the battery is empty or disconnected, and in the thinner clamshell layout the protection boards of the packs limit the output power. In both designs the battery is meant to be replaceable with tools, but not while the device runs; whether the clamshell layout with 21700 cells has room for this is not confirmed. The clock of the compute module will run from the main battery, so it must be set again after a replacement. Everyday power-off stops before the step that cuts power: it is a software shutdown that leaves the 5 V supply on and the compute module's power management chip in standby, so that an alarm of its clock can start the device again; this shortens the time that a charged battery lasts while the device is off. One design is chosen, at the latest before work starts on the shared circuits of the first landscape carrier board, after the layouts that use each battery have been compared as printed mockups and both prototypes have been measured. To settle on the prototypes: how the current divides between the two pouch packs, how the output power is limited, what happens when one of the packs disconnects, how the carrier board detects that a shutdown has finished, and the current drawn while the device is off. Until rules for handling lithium cells are written, measurements use a bench supply or a battery simulator instead of cells. The [safety page](safety.md) holds the requirements for the battery, the supply and the charger. Until the power circuit exists, the development boards run from a stable external supply | krepi power management service, temperature and fan policy and shutdown; the enclosure's battery space, button and port positions | `planned` |
| Debug and expansion connections | Access to the compute module's dedicated debug UART, which the module does not bring out on its board-to-board connectors, kept apart from the peripherals behind the RP1 I/O controller. The Compute Module 5 used in the official IO board gets a three-pin header fitted to its existing, unpopulated top-side footprint; fitting the header does not redesign the module, and the change is recorded with the module's sample record. The product carrier boards use the 4.0 mm stacking height and reach the module's rear test points TP35 and TP36 with spring-loaded pins, which a trial board confirms first (Raspberry Pi Compute Module 5 datasheet, release 3, §2.8 and §4.1). A covered service port, with the same pin order on both forms, carries the debug UART and the test signals the bench uses. Expansion goes only through externally reachable USB host ports, each current-limited and protected and with a stated current allowance (at least one on each device, at least two on the landscape handheld); there is no on-board expansion header. The carrier boards state the RP1 GPIO pins that krepi's power, thermal and lifecycle services use, with their voltage levels. Data acquisition and controlled outputs are in a separate acquisition box, not on the device | krepi drivers | `planned` |
| Carrier boards | For each form, the carrier board for the compute module: the circuits that power, boot and debug it, which are one design shared by both forms, and the connections of the screen, keyboard and power parts, with mounting holes and connector positions agreed with the enclosure and assembly | Enclosure; assembly | `planned` |
| Bills of materials | For every design revision, the parts it uses with their manufacturers, part numbers, quantities and reference designators | — | `planned` |
| Manufacturing outputs | For every released revision, the files sent to a manufacturer, generated from the committed design revision with the pinned tool version | — | `planned` |
| Measurements | Electrical rule checks, wiring, signals, power consumption at idle, under computation load and with the display and peripherals, the fan, temperature and throttling, shutdown and wake, and tests on built boards; each record names the design revision and the board. Raw files of measurements taken by hand, not by the bench tool, and photos are kept outside this repository: each record names them by file name and SHA-256, and the repository holds the summary tables. The raw output of a bench run is its receipt, kept with the bench instance that ran it, outside this repository. Measurements that need a running Linux use the [reference environment](../tools/reference-environment/README.md), one fixed Raspberry Pi OS image with fixed packages and settings | krepi for tests with the real system; thermal parts and fit tests | `partial`: [how a measurement is made and recorded](measurement.md) and the reference environment are written; the environment has not run on a board, and nothing has been measured with it |
| Data acquisition and expansion hardware | A separate acquisition box, connected to the device over USB, holds the expansion controller, the analog and timing front ends, the digital ports and the controlled outputs, with their electrical definitions; an industrial I/O version is a variant of the same box. The box's first release covers the channel classes of the TI CBL 2 and the Vernier LabQuest Mini: three analog channels, two digital channels, ultrasonic distance and photogate timing, and chemistry probes such as pH, with two logic-level controlled outputs; pin compatibility with BTA probe connectors is not part of the first release. Chemistry probes bring storage and disposal requirements, which the records and the user documentation state. The box is not isolated: it has input protection, common-ground rules and an optional differential input. The ground potential difference between the box and the circuit it measures is measured with the device charging, connected to a computer and on battery, and a marked ground loop reopens the isolation decision; isolated channels come with the industrial variant. The box's USB transport and device class follow krepi's acquisition interface. The box is developed and released separately from the devices, with revisions of its own; the devices do not wait for it, and each device configuration lists the box revisions it works with | krepi acquisition service and controlled input and output; the devices' USB host ports | `planned` |
| Connection hardware | Wireless: a compute module with wireless, connected through U.FL to the official antenna kit certified with the module, routed to a plastic edge of the enclosure or the top edge of the clamshell's lid. The `WL_nDisable` and `BT_nDisable` signals reach a hardware switch or the service port, so wireless can be switched off in hardware. On compute module boards, bench regression runs keep wireless off; a run that krepi needs with wireless on enables it through `WL_nDisable` and `BT_nDisable` on the service port, and the receipt records the state. There is no RJ45 jack: the Ethernet pairs go to the service port, which a first board confirms, and the bench connects them through an adapter with the magnetics and an RJ45 jack for network boot; USB device boot is the recovery and fallback path. The compute module's own USB 2.0 port works only as a device port. A switch on the carrier board routes it to the USB-C charging port by default and to the service port when the bench selects that route; the port serves flashing, recovery and USB device mode. The charging port only takes power and never supplies it. The configuration pins of the charging port go to the power delivery controller on the carrier board, not to the compute module. From a computer port that offers only default USB power, the device draws at most what USB allows by default, so it charges slowly even when it is off, and may not charge while it runs. krepi will support USB device mode; krepi's interface specification will fix which device classes a computer sees | krepi connections | `planned` |

### Structural design

| Part | What kyto will provide | Works with | Status |
| --- | --- | --- | --- |
| Paper and size mockups | Paper mockups and partial prints that verify the layout before the enclosure is modelled, with nominal dimensions from cited sources and measured dimensions recorded separately | Screen, keyboard and battery dimensions | `planned` |
| Enclosure | For each form, a housing for the carrier board with its compute module, the screen, keyboard and battery (a single shell for the landscape handheld, two halves joined by a hinge for the clamshell): the screen window, the button and port positions, the height limit, and the space for cables and maintenance | Carrier boards, screen, keyboard and battery | `planned` |
| Keycaps and key mechanism | Keycaps and the key mechanism with its key travel, fitted to the chosen switches | Keyboard switches and key pitch | `planned` |
| Assembly | The mounting holes and stacking height of the compute module, the board edges and ports of the carrier boards, the cooling parts and fan, the screen window, the height limit, the key travel, the cables, including those through the hinge of the clamshell, and the maintenance space | Carrier boards | `planned` |
| Thermal parts | The cooling parts, fan and air path for the compute module in each form; the thermal design that krepi's temperature thresholds depend on | krepi temperature and fan policy; power measurements | `planned` |
| Parametric models and exports | Editable parametric models and assembly sources; STEP exports for exchange with the board design; print models, all generated from a committed model revision | Board design | `planned` |
| Printed test parts and print checks | Printed test parts with their print checks, each recorded with the model revision, printer and material | — | `planned` |
| Fit tests | Records of the actual parts fitted together, with nominal and measured dimensions apart; the enclosure is frozen only after them | Boards and parts | `planned` |

### Hardware-in-the-loop bench

| Part | What kyto will provide | Works with | Status |
| --- | --- | --- | --- |
| Bench tool | A Rust program under `tools/` that drives a bench through device interfaces: power control with a confirmation of power-on and power-off that does not rely on the relay's own reply, the serial console, image delivery and network boot, input injection, display capture and measurement. Host tests run it against simulated devices | krepi runs on the Raspberry Pi 5; measurements and sample checks | `partial`: [`tools/`](../tools) holds the tool, whose commands are `kyto-bench run`, which runs a run plan on a bench, or on simulated devices, and writes its receipt and the receipt's public version, `kyto-bench power-off`, which switches a bench's supply off with a confirmation, and `kyto-bench publish`, which publishes the payload of one entry, as the [formats page](bench/formats.md) shows with the [example instance configuration](../tools/examples/instance.toml); the library that reads the formats of board descriptions, identity records, instance configurations and run plans, checks payloads, reads what a cold boot shows, judges cold boots, entries and runs, writes and reads receipts, re-derives their verdicts and makes and checks their public versions; the write gate; the interfaces of four kinds of device, each with a simulated device: power commands, a supply meter that also confirms power-on and power-off, the serial console, and payload delivery to the directory that the board reads over TFTP; the interfaces of [input injection and display capture](#hardware-in-the-loop-bench), of the signals that choose how a board boots, of a loader that hands a payload over USB and of a meter that measures a stretch of a cold boot, each with a simulated device on which run plans use it; and, in [`tools/kyto-bench/src/drivers`](../tools/kyto-bench/src/drivers) over the serial ports of [`tools/kyto-bench-os`](../tools/kyto-bench-os), the drivers of an LCUS-1 USB relay module, a TI INA228 power monitor read through a Microchip MCP2221A USB bridge, a USB serial adapter and a TFTP server's directory, with an [instance configuration template](../tools/templates/instance.toml). The drivers of these five, and measurements of anything but the supply, remain |
| Board descriptions | For each supported board, how it boots and what its boot log must show, such as the network boot markers and the firmware versions; the Raspberry Pi 5 comes first | krepi version records | `partial`: the [Raspberry Pi 5 description](../tools/boards/raspberry-pi-5.toml), in the [board description format](bench/formats.md#board-descriptions), against which a run checks the console output of every cold boot, in the tests on simulated devices that replay [example console output](../tools/examples/captures) and [two recordings of a Raspberry Pi 5 boot](../tools/kyto-bench/tests/data/recorded), and whose markers the [bench self-test plan](../tools/self-test/run-plan.toml) reads. Runs on a bench are recorded with the bench's private instance, outside this repository. The descriptions of other boards remain |
| Run plans and receipts | A run plan names the image by digest and the steps to run; a receipt records the tool revision, the bench hardware revision, the image digest, the commands sent, the console transcript and every observation, with a verdict. A run refuses an image whose digest does not match, and a run that fails powers the board off and says that it did | krepi version records and regression runs | `partial`: the formats of [run plans](bench/formats.md#run-plans), [receipts](bench/formats.md#receipts) and their [public versions](bench/formats.md#public-versions), an [example run plan](../tools/examples/run-plan.toml), the [bench self-test plan](../tools/self-test/run-plan.toml), whose payload each bench pins in its instance configuration, the rules that decide checks and verdicts, the [re-derivation of verdicts](bench/formats.md#re-deriving-verdicts) from a receipt, the command that runs a plan on a bench or on simulated devices and writes its receipt and public version, fuzz tests of the parsing of console transcripts, run plans and receipts, and the [requirements](bench/requirements.md) of the rules that decide a verdict, check a payload digest and power the board off after a failure, with their [contract](bench/contract.md), which names the tests of each requirement. Runs on a bench are recorded with the bench's private instance, outside this repository. The tests that the contract lists as [open obligations](bench/contract.md#open-obligations) remain |
| Bench self-test | A pinned self-test image and run that show a bench works; its result says nothing about any system tested on the bench | — | `partial`: [`tools/self-test/`](../tools/self-test) holds the payload's kernel for the Raspberry Pi 5, which answers lines on the debug UART and which the `kyto-self-test` program writes from its instruction words, its `config.txt` and its [run plan](../tools/self-test/run-plan.toml): one cold boot that checks the network boot, the TFTP reads and the absence of EEPROM writes up to the start of the payload, and one that sends a line and checks the payload's answer. A bench pins the kernel and `config.txt`, with the official device tree files that the [self-test README](../tools/self-test/README.md) names, in its private instance configuration. Host tests check the kernel's bytes against its source, what the kernel writes to the UART when run on a model of the core and the UART, the plan against an instance configuration that pins the set, and a run of the plan on simulated devices. Runs on a bench are recorded with the bench's private instance, outside this repository. A self-test for boards other than the Raspberry Pi 5 remains |
| Input injection and display capture | A device that injects key presses (press, release, holding a key for a set time, modifier keys and cancel) as a USB HID keyboard under the bench's control, and a device that captures the display and compares regions or test patterns with what is expected; the receipt records the time from input to display and from cancel to the final state. A failed injection and a frame that did not change are each detected. While it holds a key, the injector sends no repeated presses: key repeat comes from the software under test. The chosen devices are a Raspberry Pi Pico 2 with headers, which needs [firmware](../CONTRIBUTING.md#firmware) that kyto writes, and a Magewell USB Capture HDMI Gen 2. The capture device's factory-default output format, YUY2, is lossy. Regions are therefore compared bit for bit only when the device outputs RGB at the resolution and quantization range of its input and a known pattern captured on the bench has come back exact; otherwise the comparison uses test patterns or a similarity threshold set before the run | krepi input and display tests; product screen and keyboard | `partial`: the [interfaces](../tools/kyto-bench/src/device.rs) of the two devices, with a [simulated injector](../tools/kyto-bench/src/sim/injector.rs) and a [simulated capture device](../tools/kyto-bench/src/sim/capture.rs); the [steps of a run plan](bench/formats.md#steps-of-version-2) that press, release and hold a key and that wait for a region of the display, compared bit for bit, within limits for each color, or by a pattern of light and dark cells; their fields in a receipt; and the [rules that judge them](bench/formats.md#new-checks), which tell a key that the board did not take from an injector that failed, and a display that did not change from a capture device that stopped. The injector says when it sent each report and when the board took it, that the board had not taken it in time, or that it cannot tell. Host tests run whole plans on the simulated devices, with devices that fail and boards that do not answer. The [packets](firmware/injector.md) between the bench host and the injector and [what the injector decides](../firmware/injector-logic) are written, with [requirements](firmware/requirements.md) and a [contract](firmware/contract.md), and are tested on the host; the time limits on that page are design values that nobody has measured. The [image](../firmware/injector) of the injector's microcontroller does not use them: it only starts the chip and feeds its watchdog, and must not be written to a board yet. The drivers of the two chosen devices and the rest of the injector's firmware remain |
| Bench hardware | The adapter boards, fixtures and other parts that connect a bench to a board under test, with design files under `bench/` | Electrical and structural design rules | `planned` |

## Rules every design follows

- The Raspberry Pi 5 is used as a whole board for development and on the
  bench, and the Compute Module 5 in its official IO board for development
  and on the carrier boards of the product; neither is redesigned. Their
  interfaces, board edges, mounting holes, connector heights, ports, cooling
  parts and cable space are taken from their official drawings and datasheets
  or measured on the board, never carried over from older boards or from one
  to the other.
- Every parameter or nominal dimension of a bought part comes from a cited
  datasheet, specification or drawing; measured values are recorded apart from
  nominal values.
- The dedicated debug UART is kept apart from the peripherals behind RP1.
- A connector is not a working function: the fan, the temperature readings
  and the power button need drivers and a policy in krepi.
- The rating of the recommended supply is not the device's continuous
  consumption. A successful boot does not show that a supply path carries
  full load; its rating, voltage drop, heating and USB-C negotiation are
  checked separately.
- Design sources and models are edited by hand; bills of materials list only
  parts whose selection is recorded; manufacturing outputs, exports and print
  models are generated, never edited.
- Electrical results, design rule checks, power-flow results, dimension
  checks, interference checks, print checks, fit tests and bench checks are
  recorded separately; one never stands for another.

## Rules every bench follows

- The bench tool does not depend on any one bench or on the system under
  test. A bench's instance configuration, such as addresses, relay channels,
  local paths and credentials, is kept outside this repository; kyto holds
  templates and examples only.
- Power-on and power-off are each confirmed by a signal that does not rely on
  the relay's own reply.
- Operations that write firmware, EEPROM contents or storage media are off by
  default and run only when a run plan enables them explicitly.
- Receipts are written by the tool and never edited. A result names the tool
  revision and the bench hardware revision it was taken with; when either
  changes, the results that depend on it are taken again.
- The rules that decide a verdict, check an image digest and power a board
  off after a failure have written [requirements](bench/requirements.md) and
  a [contract](bench/contract.md), contract tests with negative cases, and
  fuzz tests on untrusted input such as console transcripts; the tests that
  remain are [open obligations](bench/contract.md#open-obligations) of the
  contract.
- A bench self-test shows only that the bench works.

## Open questions

- **Form.** The two forms are fixed. The landscape handheld has a single
  shell sized around the 6.67 in 20:9 landscape screen format and a compact
  thumb QWERTY keyboard without a separate mathematics and navigation key
  area; single-shell enclosure selection for the landscape handheld is
  deferred to printed hard-shell mockups before landscape carrier board and
  enclosure design starts, keeping three single-shell layouts open (a flat
  dual-pouch slab, a rear-bay cylindrical-cell layout, and a flat-base
  tilted-screen layout) because paper mockups verify outer envelope, grip
  and thermal clearance, and desk stability while hard-shell stiffness and
  battery weight distribution require printed mockups, and the exact shell
  geometry, battery form factor, key count, key pitch, internal arrangement
  and compute module placement remain open. The clamshell has the same
  6.67 in 20:9 screen in the lid. The base has a compact QWERTY keyboard, with
  the mathematics keys on a function layer, and a built-in pointing device.
  Two clamshell layouts remain open: a thinner one with two pouch packs in the
  base, and a deeper one with two 21700 cells in a cylinder along the rear
  edge. The choice waits for printed mockups of both, because paper mockups
  have neither the weight of the device nor the stiffness of a hard shell. It
  is made before work starts on the clamshell's screen and keyboard module
  prototypes, its two enclosure halves and its carrier board. The outer
  dimensions of both layouts are nominal values so far; the printed mockups
  will be measured. The key count, the key pitch, the pointing device, the
  hinge, the internal arrangement and the place of the compute module also
  remain open.
- **Compute module variant.** Both forms use the same Compute Module 5 order
  code, with wireless. The memory size, the on-board storage capacity and
  whether a Lite module without eMMC is used are chosen by a comparison
  before the design of the first form's carrier board starts, using
  measurements on the Compute Module 5 in the official IO board. Product change notices and successor modules of the
  compute module are tracked and checked against the design.
- **Screen and keyboard.** The landscape handheld screen is chosen
  (DXQ667003-V0, a 6.67 in 20:9 flexible AMOLED, 1080 × 2400 native portrait,
  primary native 4-lane RP1 MIPI DSI with a BCM2712 HDMI0 fallback bay, pending
  formal datasheet and sample verification of the driver IC, 40-pin connector,
  rail ratings, power sequencing, external S-Wire PMIC, initialization sequence
  and OLED lifetime). The landscape handheld keyboard switch family and
  controller are chosen (Snaptron F-Series metal domes with a custom printed
  and die-cut membrane overlay and a Raspberry Pi RP2040 USB HID controller on
  RP1 xHCI or behind a single-tier internal USB hub, with key count, key pitch,
  dome force grade, layout, formal dome specifications and membrane design
  not yet decided). The clamshell uses the same screen panel and
  primary interface; only one of its two layouts under comparison has the
  fallback bay. The clamshell keyboard uses the same switch family, with 6 mm
  or 7 mm domes, and the same controller and USB path; its key count and
  layout, its dome force grade, its membrane design and its pointing device are
  not decided.
- **Battery and power circuit.** Two designs remain, one with pouch packs and
  one with 21700 cells; the Power row describes them. The choice waits for the
  layout of each form and for measurements of both prototypes. One shared
  circuit works only if both forms end up with the same kind of battery; what
  to do otherwise is open. The battery housing and connector, the exact parts
  of the design that is chosen and the battery capacity are open too.
  Development uses a stable external supply.
- **Design tools.** Chosen: KiCad 10.0.9 for electronic design and build123d
  0.13.0 for mechanical models, with the directory layout and the rules in
  [Contributing](../CONTRIBUTING.md#design-files), and the
  [checks](../CONTRIBUTING.md#checking-design-files) that run both tools on
  every KiCad project and try the export of a model.
- **Display, input and rendering stack.** krepi's display stack covers RP1 MIPI
  DSI (with RP1 I2C and GPIO control side-channels) and BCM2712 HDMI over the
  HVS, with CPU software rendering and software rotation in kosmo; the screen
  panel chosen for both forms operates within those display interfaces (native
  4-lane RP1 MIPI DSI primary, with a BCM2712 HDMI0 fallback bay in the
  landscape handheld and in one of the two clamshell layouts under comparison).
  The keyboards chosen for both forms stay within the input path of the
  Keyboard row: USB HID on the RP1 xHCI ports, at a root port or behind a
  single-tier hub.
- **Thermal design.** The cooling parts, fan and air path have not been chosen; they
  follow measurements of the device under sustained load.
- **Measurement data and binary files.** Raw files of measurements taken by
  hand are kept outside this repository, as the Measurements row states;
  small de-identified data tables may be committed later. Large exports and print
  models are not kept in Git: they are attached to releases and listed in the
  repository, and no large-file extension is used
  ([Contributing](../CONTRIBUTING.md#design-files)).
- **Response times.** No numeric targets for start-up, cancellation or
  response times have been set; they will be set after measurements on a
  prototype.
- **Bench devices.** The power confirmation reads the supply voltage on the
  board side of the relay with a TI INA228 power monitor on an Adafruit 5832
  board, whose 15 mΩ shunt sits in the supply conductor between the relay
  and the board, read from the bench host through a Microchip MCP2221A USB
  bridge; each bench sets its thresholds from readings taken on it. The
  input injection device is a Raspberry Pi Pico 2 with headers, whose
  microcontroller is an RP2350, and the display capture device is a Magewell
  USB Capture HDMI Gen 2. The injector connects only to a USB 3.0 Type-A
  port of the board under test, through a cable whose +5 V wire is cut, and
  never to the USB-C power input (J11) of the official Compute Module 5 IO
  board. Its firmware is written in Rust on the Embassy libraries; whether
  they serve on the board is not shown yet. The
  measurements that remain on a bench include whether the injector's USB data
  lines stay free of voltage after every kind of reset while the board under
  test is off, whether the HDMI port of the capture device feeds voltage into
  a board that is off, the delay that the capture device adds, and up to
  which frame rate RGB capture at 1080p is exact, since 24-bit RGB at 60
  frames per second comes close to the usable bandwidth of USB 3.0.
