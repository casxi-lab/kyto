# Bench tool formats

This page describes the documents of the kyto bench tool in
[`tools/`](../../tools): those it reads,
[board descriptions](#board-descriptions),
[identity records](#identity-records),
[instance configurations](#instance-configurations) and
[run plans](#run-plans); those it writes, [receipts](#receipts), the records
of runs, and their [public versions](#public-versions); the
[rules common to them](#common-rules); and how the verdicts of a receipt are
[derived again from it](#re-deriving-verdicts). The library of the tool,
`kyto-bench-core`, reads and checks the first four, checks payloads, reads
what a cold boot shows, judges cold boots, entries and runs, renders
receipts and reads them back strictly, re-derives their verdicts, and makes
and checks public versions.

The command of the tool, `kyto-bench`, has three subcommands. `run` reads a
run plan and an instance configuration, checks the payload of every entry,
runs the plan on the bench that the configuration describes, and writes the
receipt of the run, `receipt.json`, its public version,
`receipt.public.json`, and the [samples of each
measurement](#measurements-in-a-receipt) into a new directory. `power-off` and
`publish` switch the supply of a bench off and publish the payload of one
entry, as [commands without a run](#commands-without-a-run) describes. The
tool drives devices of four real kinds, one for each role of version 1, and
devices of the kind `simulated` for every role, which the
[local settings](#local-settings) describe; a bench's devices are all
simulated or all real. From the
repository root, this command runs the example run plan on the simulated
devices of the example instance configuration,
[`tools/examples/instance.toml`](../../tools/examples/instance.toml), whose
console replays the example console output in
[`tools/examples/captures/`](../../tools/examples/captures):

```sh
cargo run --locked --release --manifest-path tools/Cargo.toml -- run \
  --plan tools/examples/run-plan.toml \
  --instance tools/examples/instance.toml \
  --payload-root tools/examples/payload \
  --out tools/target/example-run
```

It prints its result and the path of the receipt,
`PASS: tools/target/example-run/receipt.json`. `--payload-root` is the
directory that holds the `payload_dir` of every entry, and `--out` a
directory that does not exist yet, which the command creates, so another
run needs another one. Four more options make the run one
[part of a longer one](#parts-of-a-series). The exit status gives the result:

| Status | Result |
| --- | --- |
| 0 | The run is `"PASS"` |
| 1 | The run is `"FAIL"` |
| 2 | A usage or input error: the command line is not valid, the run plan, the instance configuration, a picture of the plan or the receipt of the part before cannot be read, a document does not pass its checks, the bench cannot be opened or the output directory cannot be created; or the receipt cannot be written, and the error gives the result of the run. No receipt is left: a receipt that cannot be written whole is removed, and so are the samples written before it |
| 3 | The run is `"BENCH FAULT"` |
| 4 | The run was [refused](#refused-runs) before any power command; the receipt says why |
| 5 | The receipt was written, but not its public version: the [leak check](#the-leak-check) refused it, and the error names the rule and the field of each value found, or it cannot be written, and the error says why. The receipt gives the verdict or the refusal |
| 101 | The run stopped on an error of the tool itself, a panic. A panic while the entries ran switched the supply off once more and says on standard error whether readings confirmed it, also when the driver of the meter that takes these readings panics then; one before them sent no power command. No receipt is left, and the output directory is removed |
| 130 | An interrupt, SIGINT, SIGTERM or SIGHUP, stopped a run on a bench of real devices after the run opened the bench. One that came after the run's first power command let the cold boot under way end with its power off, then switched the supply off once more and says on standard error whether readings confirmed it, also when the driver of the meter that takes these readings panics then; one before sent no power command, and gives this status even when staging the payloads then refused the run. No receipt is left, and the output directory is removed. An interrupt before the run opens the bench, while the inputs and the payload sources are read and checked, is not caught: it ends the process as the signal does by default and can leave the empty output directory |

A message or result that cannot be written, as when nothing reads standard
output or standard error any more, changes no exit status. The tool's own
messages on standard error start with `kyto-bench: `.

### Commands without a run

`kyto-bench power-off --instance <file>` opens the bench of an instance
configuration, sends one power off, without a retry, and takes readings until
they confirm it, as a run confirms a power off, or `off_timeout_ms` has passed.
On a bench with an [injector](#instance-configurations-of-version-2) it tells
the injector to disconnect its keyboard first, as a run does before every power
off, and sends the power off whatever the injector says. It writes no receipt
and does not stop for an interrupt. It takes no lock, so that it works while a
run holds the bench; on a bench of real devices it first says when a run or a
publication holds the [TFTP directory](#local-settings) of the bench, since
that run's receipt does not show this power off and is no evidence. Such a run
or publication also holds the meter's USB bridge, exclusively on macOS, the
host of a bench, so `power-off` then still sends its power off but cannot
confirm it and exits with 3; run `power-off` again once that run has ended to
confirm the supply off. Its exit status:

| Status | Result |
| --- | --- |
| 0 | Readings confirmed the power off; standard output gives the last reading |
| 2 | A usage or input error: the command line is not valid, the instance configuration cannot be read or does not pass its checks, or the bench cannot be opened |
| 3 | `BENCH FAULT`: readings did not confirm the power off, or a device failed: the power switch, so that the power off was not sent, or the meter, such as one that cannot be opened, after it was sent; standard error says which, and whether the power off was sent, with the last reading. Or the injector did not say within `link_timeout_ms` that it disconnected its keyboard, also when readings confirmed the power off |
| 101 | An error of the tool itself |

`kyto-bench publish --plan <file> --instance <file> --payload-root <dir>
--entry <name>` makes the payload of the entry `name` of a run plan the
generation that the board is served. It reads the plan and the instance
configuration as `run` does, makes the [payload checks](#payload-checks) of
the entry, stages its payload and checks the staged copy, and then, without
any power command, takes readings until they confirm the supply off, as for
a power off, within `off_timeout_ms`. Only then does it switch, and it
checks the copy that the board is served after the switch with
`payload.served_digest`. It never switches back: a run powers a board only
for a generation that the run itself published and checked. It writes no
receipt. An interrupt before the switch stops it; one after the switch does
not. Its exit status:

| Status | Result |
| --- | --- |
| 0 | Published: the board is served the new generation, whose copy has the digests of the run plan; standard output names the generation |
| 2 | A usage or input error, as for `run`, or a plan with no entry of that name |
| 3 | `BENCH FAULT`: the meter failed while readings were taken before the switch, the switch failed or the served copy could not be read, or the copy that the board is served after the switch differs; standard error names each failure and each file that differs, and the generation now served |
| 4 | Refused: a payload check failed, the TFTP directory could not be staged, as when another run or publication holds it or a write fails, or readings did not confirm the supply off; what the board is served did not change |
| 101 | An error of the tool itself |
| 130 | An interrupt stopped it before the switch, also when staging or the readings would have refused it; what the board is served did not change |

Since `publish` relies on readings alone to tell that the board is off,
switch the supply off with `power-off` first when its state is unknown.

The tests of the tool read the Raspberry Pi 5 description, the identity
record and instance configuration templates and the examples under
`tools/examples/`, run the example run plan through the command, and run
from the repository root with:

```sh
cargo test --locked --manifest-path tools/Cargo.toml
```

## Common rules

Every document is a file in UTF-8 with two top-level keys that name its
format: `format`, a fixed name, and `format_version`, an integer. Receipts
and their public versions are JSON; the other documents are TOML. The tool
reads these two keys first, so a document of another format or version is
refused with its format and version named. This version of the tool reads
versions 1 and 2 of every document and writes receipts and their public
versions in version 2; the sections before [version 2](#version-2) describe
version 1. A document is checked against exactly the version it declares. Until
a bench keeps the first record of a run made with a version of a format, that
version may still change; from then on, any change to the format gives it a new
version.

A run reads the run plan and the instance configuration once, into memory,
and each source file of a payload once for each entry whose payload lists
it, and uses those bytes for everything. The SHA-256 that a receipt records
for the run plan, the instance configuration and each source file of an
entry's payload is that of the bytes read, and the same bytes are parsed as
the document, or checked and staged as the entry's payload file, so a
digest and what the run used cannot differ, even when the file changes
during the run. Nothing is normalized in
between: line endings, a byte order mark and a final newline count as they
are written. A run plan or an instance configuration that is not UTF-8 is an
input error. The board description is not read from a file: a run uses the
description built into the tool whose `id` the run plan's `board` names, and
records its text with the SHA-256 of that text.

Documents are read strictly, at every level except inside the tables of
[local settings](#local-settings), whose keys belong to device drivers. A key
that the format does not have, a missing key and a value of the wrong type are
errors. The values are then checked against the rules that this page states
for each key, and an error names the value and the rule it breaks. In board
descriptions and run plans, every array and every table, nested ones too,
has at most 100 items, which is checked before any line pattern is compiled.

These forms of values recur in every format:

- **Names** are a lowercase ASCII letter followed by lowercase letters,
  digits, `_` and `-`, at most 64 bytes, such as `raspberry-pi-5` or
  `network_boot`. The things that a document names, such as its sources,
  markers and pinned sets, have distinct names within their list.
- **Lines of text** are not empty and have no control characters and no
  white space at either end.
- **Payload names** name a file of a boot payload relative to the directory
  that the board reads it from, such as `overlays/bcm2712d0.dtbo`: segments
  separated by `/`, each made of ASCII letters, digits, `.`, `_` and `-` and
  not ending with `.`, so neither `.` nor `..`, with no empty segment and no
  leading `/`, at most 255 bytes. A TFTP directory on a case-insensitive file
  system serves two names that differ only in ASCII case as one file, and no
  directory holds a file and a directory of the same name, so the names in
  one list differ ignoring ASCII case, and none is, ignoring ASCII case, a
  directory of another, as `overlays` is of `overlays/a.dtbo`. Such file
  systems, FAT among them, also drop a trailing `.` from a name, so that
  `pieeprom.upd.` would be served as the write trigger `pieeprom.upd`; that is
  why no segment ends with `.`. A file name is a payload name of one
  segment.
- **SHA-256 digests** are 64 lowercase hexadecimal digits.
- **Release dates** are written `YYYY/MM/DD`, as the Raspberry Pi 5
  bootloader prints them, and name a day that exists.

### Lines

Console output is read as lines. A line is a run of bytes ended by LF; one
CR immediately before the LF is not part of its content. The offset of a line
is the offset of its first byte. Bytes after the last LF form a last line
that is not terminated; a CR at its end is content. When console output
arrives in chunks, each stamped by the bench clock when it is received, the
time of a line is that of the chunk that holds its LF, and the time of an
unterminated last line is that of the last chunk. Lines are not decoded:
patterns match their bytes.

### Line patterns

A line pattern is a regular expression in the syntax of the Rust `regex`
crate, matched against the bytes of the content of one line, without its
line ending. Patterns are compiled with Unicode mode off:

- `\d`, `\s` and `\w` are ASCII classes, and `.` is any one byte except LF,
  including bytes that are not UTF-8;
- `(?i)` folds the case of ASCII letters only, and every other character
  matches its UTF-8 bytes as written;
- a pattern that needs a Unicode class, such as `\pL` or `(?u)\w`, or
  Unicode case folding, such as `(?iu)k`, does not compile. Turning Unicode
  mode on is not an error by itself: `(?u).` matches one UTF-8 encoded
  character.

A pattern matches anywhere in the line unless it is anchored with `^` or
`$`. Its compiled form is at most 64 KiB. Named groups are written
`(?P<name>...)`; where the use of a pattern needs a group, such as `value`,
the pattern must have it.

Every pattern of a board description comes with `example`: one example line,
or a list of them, at least one. Each example must match its pattern, so the
examples document the line forms that the description reads, and the tests
of the description run on them. Examples hold documentation values only,
never values of a real board or bench.

Patterns and examples are best written as TOML literal strings, `'...'`, in
which a backslash stands for itself; one that contains `'` is written as a
multi-line literal string, `'''...'''`.

## Board descriptions

A board description holds what the bench tool needs to know about one type of
board, as data: the settings of its serial console, the order of a cold boot
and the off interval, the lines its firmware writes, how each identity field
of a board is read, the payload files each variant needs, the rules that give
the earliest bootloader release a board needs, the payload files that let its
firmware write, the settings that no payload may contain, and the lines that
hold values identifying a board or a network. Every official document it
relies on is cited with its version. It holds no fact of a bench: the address
of the TFTP server and the path prefix of the files that the board reads are
parameters of the [instance configuration](#instance-configurations).

The tool has the descriptions in `tools/boards/` built in;
[the Raspberry Pi 5](#the-raspberry-pi-5) is the only one so far. The tests
also read `tools/kyto-bench/tests/data/synthetic-board.toml`, a board that
exists only for tests, with other line forms, another cold-boot order and
another off interval, as a second board of the same format.

| Key or table | Required | Content |
| --- | --- | --- |
| `format`, `format_version` | yes | `"kyto-bench board description"`, `1` |
| `id` | yes | The name of the board type, which identity records and instance configurations give as their `board` |
| `name` | yes | The name of the board type as a line of text |
| `[[sources]]` | no | The [documents it cites](#sources) |
| `[console]`, `[cold_boot]` | yes | The [console and the cold boot](#console-and-cold-boot) |
| `[[markers]]`, `[boot_mode]`, `[tftp]`, `[[firmware_versions]]` | `[boot_mode]` and `[tftp]` | The [lines of the firmware](#firmware-lines) |
| `[identity.<field>]` | one for each of the ten fields | The [ways of reading each identity field](#identity-reads) |
| `[[variants]]` | no | The [payload files of each variant](#variants) |
| `[min_bootloader]` | yes, possibly empty | The [minimum bootloader rules](#minimum-bootloader) |
| `[[write_triggers]]`, `[refused_properties]` | no | The [writes a payload can cause](#write-triggers-and-refused-properties) |
| `[[sensitive]]`, `[deidentify]` | no | The [lines with values that identify a board or a network](#sensitive-lines) |

### Sources

`[[sources]]` lists the documents that the description cites: `id`, a name;
`title`, a line of text; `url`, an `https` address without spaces; and
`version`, a line of text that names the commit or the release of the
document that the description relies on. Every `sources` or `source` key
elsewhere in the description names sources listed here, and every source
listed is cited. A line form that no official document describes cites none.

The descriptions in kyto cite official documents only, each at a fixed
version: a Raspberry Pi repository at a full commit, which its address names,
or a Raspberry Pi product change notice with its document number and release.
A test checks this for the Raspberry Pi 5.

### Console and cold boot

`[console]` gives the settings of the board's serial console: `baud`, at
least 1; `data_bits`, 5 to 8; `parity`, `"none"`, `"even"` or `"odd"`;
`stop_bits`, 1 or 2; and optional `sources`.

`[cold_boot]` gives the order of a cold boot in `order`, which lists each of
these four steps once, with `power_on` last:

- `publish`: make the payload the one the board is served;
- `wait_off_interval`: wait until the off interval has passed since the
  supply was confirmed off;
- `open_console`: open the console, so that every byte from power-on is kept;
- `power_on`: switch the supply on.

`off_interval_ms` is the off interval, 1 ms to one hour, counted from the
confirmation that the supply is off.

### Firmware lines

`[[markers]]` name lines of the firmware, each with `name`, `line` and
`example`.

`[boot_mode]` reads the boot mode that the firmware tries: `line`, with the
groups `mode` and `code`; `example`; `network`, the value of `mode` for a
network boot; `network_marker`, a marker each of whose examples is a boot
mode line of that mode; and optional `sources`.

`[tftp]` reads the TFTP transfers of a network boot: `servers`, a list of at
least one `{ line, example }` whose line names the TFTP server in the group
`server`; `read`, a file read in full, with the groups `path` and `bytes`;
and `read_failed`, a file that could not be read, with the group `path`. The
payload name of a path that the board read is what follows the path prefix
of the instance configuration, byte for byte, with each run of `/` collapsed
to one and a leading `/` removed; a path that does not start with the prefix
names no payload file.

`[[firmware_versions]]` read the versions of the firmware, each with `name`,
`line` with at least one named group, `example`, and optional `sources`.

### Identity reads

`[identity.<field>]` has one table for each of the
[ten identity fields](#the-ten-fields), with `read`, the list of the ways of
reading the field. Each way has `from`, which names it, the keys it needs,
and optional `sources`. Every way except `tftp_reads` can also have `part`,
which names the part of a field with parts that it reads; a way without
`part` reads every part. Every field, and every part of a field with parts,
has at least one way of reading it.

| `from` | Keys | Reads | Fields |
| --- | --- | --- | --- |
| `firmware_log` | `line` with the group `value`, `example` | The group `value` of a line of the firmware log; for a number field, the `value` of each example is decimal digits | Text and number fields |
| `firmware_log_presence` | `line`, `value`, `example` | `value`, a line of text other than `unknown` in any ASCII case, when the line appears; when it does not, the value stays unknown | Text fields |
| `firmware_version` | `name`, `group` | The group `group`, which the line must have, of the firmware version `name` | Text and number fields |
| `tftp_reads` | `files`, at least one payload name | Which of `files` the board reads over TFTP | `boot_files` |
| `visual` | `how`, a line of text | Looking at the board, as `how` says | Text and number fields |
| `software` | `how`, a line of text | Software running on the board, as `how` says | Text and number fields |

The ways that read the firmware log, a firmware version or the TFTP reads
describe what a cold boot shows, as [a cold boot is read](#how-a-cold-boot-is-read):
`tftp_reads` gives the boot files, each with the SHA-256 that the payload of
the run plan entry gives for a file of that name. `visual` and `software` tell
the person who fills in an identity record how to read the value.

### Variants

`[[variants]]` each list the payload files that a board needs for one value
of an identity field: `field`, a text field or part, written `field` or
`field.part`, such as `soc_stepping` or `memory.part`; `value`, a line of
text other than `unknown` in any ASCII case; `payload`, at least one payload
name; and optional `sources`. A field and value appear in one variant at
most.

### Minimum bootloader

`[min_bootloader]` gives the rules for the earliest bootloader release that a
board needs:

- `releases` lists the earliest release with each manufacturing version, as
  `{ version, date }`, with versions from 1 and both versions and dates in
  increasing order; `sources` cites them;
- `[[min_bootloader.bounds]]` each give `field`, a text field or part;
  `any_of`, one or more lines of text other than `unknown` in any ASCII case
  that differ from each other ignoring ASCII case; `at_least`, a release
  date; and `source`. A board whose value of `field` is one of `any_of`,
  ignoring ASCII case, needs a release of `at_least` or later.

From the identity record of a board, the tool takes the minimum as the latest
of these dates:

- the date of the first release in `releases` whose version is at least the
  board's manufacturing version: the `min_boot_version` of the record, or its
  `manufacturing_version` when `min_boot_version` is unknown. Both are the
  same number, read in two ways, and a record that gives both with different
  numbers is refused;
- the `at_least` of every bound whose field the record gives as one of
  `any_of`, ignoring ASCII case, so that a part number written in lower case
  applies the same bound.

A bound whose field the record gives as another value does not apply. A rule
that needs a value the record does not give is undecided: an unknown
manufacturing version, or one above every version in `releases`, and a
bound whose field is unknown. The result is the latest decided date, if
there is one, and the list of every undecided rule, in the order of the
description, whether its date is before or after the decided date. The
minimum is decided when the list is empty; otherwise it is marked undecided:
the board needs a release of the decided date or later, possibly later
still.

### Write triggers and refused properties

The writes that a payload can let the firmware make fall into three classes:
`firmware`, `eeprom` and `storage`. The tool has no class or command for
any other kind of write, such as a write to one-time-programmable memory
or secure-boot provisioning.

`[[write_triggers]]` each give `class`, `files`, at least one file name, and
`source`. A payload file is a trigger of the class when its file name, the
last segment of its payload name, is one of `files` ignoring ASCII case. A
delivery device of the tool writes only payload files that the write gate of
a run plan entry has checked against the write triggers and the refused
properties of the board description: a trigger is staged only through the
gate of an entry that enables its class, and a file that sets a refused
property is never staged; only the tool itself builds a write gate. Every
class is off
unless a [run plan](#run-plans) entry enables it in `[entries.writes]`, and
a run refuses a payload with a trigger of a class that its entry does not
enable before anything is staged or powered, under the rule
`write.not_enabled` of the [payload checks](#payload-checks). An entry's
enable is needed for a write, but it does not authorize one: whoever runs a
plan that enables a write decides that outside the tool.

`[refused_properties]` lists settings that no payload file may contain,
whatever writes are enabled: `files`, a line pattern over payload names that
is matched ignoring the case of ASCII letters; `example`, one or more payload
names that `files` matches; and `properties`, at least one `{ name, source }`,
whose names are ASCII letters, digits and `_` and differ ignoring ASCII case.
Every payload file whose payload name matches `files` is read. For this
check, a line starts at the start of the file and after every CR and every
LF, so that the check holds whichever of them a reader of the file takes for
a line end. A line sets a property when it is, in order, optional spaces,
tabs, vertical tabs and form feeds, the name of the property in any ASCII
case, optional ASCII white space, CR and LF included, and `=`.

These rules see only payload files. They cannot stop software that the board
runs from writing storage that it can reach.

### Sensitive lines

`[[sensitive]]` each give `name`, `line` with at least one named group, and
`example`: a line whose named groups hold values that identify a board or a
network, such as a serial number, MAC addresses or IP addresses. These are
values that a record of a run published from a bench must not show.
`[deidentify]` has `never`, distinct values that are never taken as such
values, even where a sensitive line holds them, such as `0.0.0.0` for an
address that is not set.

The `line` of a sensitive line is not anchored: it starts with no `^` and
ends with no `$`. A [public version](#values-to-hide-in-a-receipt) searches
for every match of it anywhere in the streams that a receipt records, so a
stray byte before or after a line, or two lines run together, keep no line
from its form.

### The Raspberry Pi 5

The description of the Raspberry Pi 5 is
[`tools/boards/raspberry-pi-5.toml`](../../tools/boards/raspberry-pi-5.toml),
built into the tool. It describes a network boot as the bench tool sees it on
the debug UART and cites the Raspberry Pi documentation, the rpi-eeprom
repository and the Raspberry Pi Linux repository at fixed commits, and four
product change notices with their releases. Its comments give the support of
each value. In short:

- **Console.** The debug UART at 115200 baud, with 8 data bits, no parity and
  1 stop bit. The bootloader writes to it when its configuration sets
  `BOOT_UART=1`, at the rate that `UART_BAUD` sets, which must be unset or
  115200. The lines of the later firmware stage, which start with `MESS:`,
  such as the start of the operating system and the overlays loaded, appear
  only when the payload's `config.txt` sets `uart_2ndstage=1`.
- **Cold boot.** The payload is published, the off interval passes, the
  console is opened and the supply is switched on, in this order. The off
  interval is 5000 ms, counted from the confirmation that the supply is off.
  It is a chosen interval: no official document gives it, and it is not a
  measured discharge time of the supply rails.
- **Markers.** The release lines of the BOOTSYS, BOOTLOADER and RECOVERY
  stages (`bootsys`, `bootloader`, `recovery`); the network boot mode,
  `Boot mode: NETWORK (02)` (`network_boot`), and the SD card boot mode
  (`sd_boot`); TFTP timeouts, after which the firmware can retry and still
  boot (`tftp_timeout`); the start of the operating system (`os_start`); and
  the lines of an EEPROM write (`eeprom_write`, `eeprom_updated`).
- **Firmware versions.** The release of the bootloader in the EEPROM, with
  its hash, date and time (`bootloader`), the same for BOOTSYS (`bootsys`),
  the manufacturing version of the bootloader image that is read, which is
  not that of the board (`bootloader_image_mfg`, the `MFG_VER` line), and the
  BL31 version and build lines (`bl31`, `bl31_built`). In every boot of a
  Raspberry Pi 5 recorded so far, from the network or from its SD card, the
  BL31 lines follow the `os_start` line, so an entry that expects `bl31`
  ends at a later marker or at its boot timeout.
- **Identity.** The ways of reading the ten fields are listed under
  [the ten fields](#the-ten-fields).
- **Variants.** A board of the stepping C1 needs `bcm2712-rpi-5-b.dtb`; one
  of the stepping D0 needs that file and `overlays/bcm2712d0.dtbo`, the
  overlay that the downstream device tree loads on D0 devices. No official
  sentence says that the firmware requests the first file on a C1 board, or
  that it requests `bcm2712d0-rpi-5-b.dtb` on a D0 board. Both variants list
  files under the defaults of `upstream_kernel`, `os_prefix`,
  `overlay_prefix` and `device_tree`, and `payload.variant_missing` compares
  the payload with these names only: a payload whose `config.txt` sets one
  of them is refused when it holds the files under the names that it sets
  but not under the default names, and passes when it holds the default
  names but not the files that the firmware then requests. The board is
  served the payload's files alone, so the firmware's request for a file
  that is not in the payload is a failed read, which no rule judges: such a
  cold boot is judged by its markers, its end and its other checks only.
- **Minimum bootloader.** The earliest releases with the manufacturing
  versions 1, 2 and 3 are those of 2026/05/11, 2026/09/23 and 2026/10/23. A
  board of PCB revision 4 needs a release of 2024/03/01 or later, as its
  change notice says "from March 2024 onwards", and one of PCB revision 7 a
  release of 2026/09/25 or later. The 15 alternative memory parts of release
  5 of their change notice need 2026/09/25 or later, and the three
  alternative SPI flash parts 2026/05/05 or later, which the release of
  2026/05/11 is the first to meet.
- **Writes.** `pieeprom.upd`, `pieeprom.sig`, `pieeprom.bin` and
  `recovery.bin` let the firmware write the boot EEPROM (`eeprom`). The
  refused properties program one-time-programmable memory, lock the boot
  EEPROM against writes or let the bootloader accept an image older than the
  board: `program_pubkey`, `revoke_devkey`, `program_rpiboot_gpio`,
  `program_jtag_lock`, `eeprom_write_protect`, `program_arb`,
  `bootloader_allow_mfg_downgrade`, `disable_sd_emmc_boot`, and
  `program_usb_boot_mode` and `program_usb_boot_timeout`, which are
  documented for the Raspberry Pi 3. The `include` directive of a
  `config.txt` can name a file of any name, so every payload file is read.
- **Sensitive lines.** The board's serial number in the `BOOTMODE` line; the
  board's MAC address and the TFTP server in the line that waits for the
  network link; the client, gateway and server addresses in the `NET` line;
  the address and MAC address in `ARP` lines; the MAC address and the server
  in `TFTP_GET` lines; the SD card's identifier in the `CID:` line and its
  card-specific data in the `CSD:` line; and, in the `root=PARTUUID=`
  argument of a kernel command line, such as the one that the firmware shows
  after it reads `cmdline.txt` from an SD card, the disk signature of an MBR
  disk, without the partition number, so that it is found with the number of
  any other partition too, or the whole partition UUID of a GPT disk. These
  forms cover static addressing, and each starts at the word that names its
  line or argument, such as `BOOTMODE:` or `root=PARTUUID=`. `0.0.0.0` is
  never a value to hide.
- **Example values.** The examples hold no value of a real board: the serial
  number `fedc9876`, the SD card's identifier and card-specific data and the
  partition UUID `0a1b2c3d-02` are made up, the MAC addresses
  `00:00:5e:00:53:a1` and `00:00:5e:00:53:a2` and the IPv4 addresses of
  `192.0.2.0/24` are reserved for documentation, and `bench/` stands for the
  path prefix.

## Identity records

An identity record gives what is known about one board under test: the value
of each of the ten identity fields that its board description lists, each
with the way it was read. A value that cannot be read is `"unknown"`, in
lower case; a value is never estimated. The word in any other case, such as
`"Unknown"`, is refused, so that it is never taken for a known value. The
board's serial number is not part of the record. The record belongs to the
bench: it is the `[identity]` table of the bench's
[instance configuration](#instance-configurations).
[`tools/templates/identity.toml`](../../tools/templates/identity.toml) is its
blank form for the Raspberry Pi 5.

| Key | Content |
| --- | --- |
| `format`, `format_version` | `"kyto-bench board identity"`, `1` |
| `board` | The `id` of the board description |
| `revision_code`, `pcb_version`, `soc_stepping`, `ethernet_phy`, `eeprom_version`, `manufacturing_version`, `min_boot_version`, `boot_files` | `{ value = ..., read = ... }` |
| `memory.vendor`, `memory.part`, `spi_flash.jedec_id`, `spi_flash.part` | `{ value = ..., read = ... }` for each part of the fields with parts |

Every field and part is present, and the record has no other key. `read` is
one of the six [ways of reading](#identity-reads). `value` takes the form of
its field:

- the text fields, `revision_code`, `pcb_version`, `soc_stepping`,
  `memory.vendor`, `memory.part`, `ethernet_phy`, `spi_flash.jedec_id`,
  `spi_flash.part` and `eeprom_version`, take a string that is a line of
  text, such as `"4"`, or `"unknown"`;
- the number fields, `manufacturing_version` and `min_boot_version`, take an
  integer from 1 to 4294967295 written without quotes, or `"unknown"`. 0 is
  refused: it means that the value is not known, which is written
  `"unknown"`;
- `boot_files` takes a list of at least one payload name, or `"unknown"`.

A record is checked against its board description: its `board` is the `id`
of the description, the `read` of every value is a way that the description
lists for its field or part, a value read by `firmware_log_presence` is
the `value` of such a way, and every file of a value read by `tftp_reads` is
one of the `files` of such a way, ignoring ASCII case.
`manufacturing_version` and `min_boot_version` are the board's
manufacturing version, read in two ways, so when both are known they are
equal.

### The ten fields

| Field | Value | Ways of reading in the Raspberry Pi 5 description |
| --- | --- | --- |
| `revision_code` | Text | `firmware_log`: `boardrev` in the `BOOTMODE` line; `software`: the `Revision` line of `/proc/cpuinfo` |
| `pcb_version` | Text: the PCB revision number, such as `"7"` | `visual`: the identification in the PCB revision change notices; `software`: the revision field of the revision code, where revision 1.1 is PCB revision 4, while a board of PCB revision 7 reports `Rev 1.7`, which the cited revision code table does not list |
| `soc_stepping` | Text | `firmware_log_presence`: `D0` when the `bcm2712d0` overlay is loaded; its absence leaves the stepping unknown, never C1. `visual`: the final characters of the marking on the BCM2712 package |
| `memory.vendor`, `memory.part` | Text | `visual`: the manufacturer and part number printed on the memory package |
| `ethernet_phy` | Text | `visual`: the part number on the Ethernet PHY package |
| `spi_flash.jedec_id` | Text | `firmware_log`: the `EEPROM ID` line, which no official document describes. The identifier names a manufacturer and a device type, not a part |
| `spi_flash.part` | Text | `visual`: the marking on the package. The change notice of the alternative parts says they cannot be told apart by inspection, so the value is usually unknown |
| `eeprom_version` | Text, in the form that its way of reading gives; for the Raspberry Pi 5, `YYYY/MM/DD` | `firmware_version`: the `date` of the `bootloader` release line |
| `manufacturing_version` | Number, the board's manufacturing version | `firmware_log`: the `device` value of `MFG ver device N image M`. The bootloader prints this line only when it evaluates an update file, so in a plain network boot the value is usually unknown |
| `min_boot_version` | Number, the board's manufacturing version, equal to `manufacturing_version` when both are known | `software`: `/proc/device-tree/chosen/rpi-min-boot-ver` on a running Linux system, a big-endian 32-bit integer; unknown when the file is absent or holds 0 |
| `boot_files` | Payload names | `tftp_reads`: which of `bcm2712-rpi-5-b.dtb` and `overlays/bcm2712d0.dtbo` the board reads; the payload's own overlays are not part of the identity |

## Instance configurations

An instance configuration holds the settings of one bench: the board type,
the parameters of the bench that the tool reads (`[tftp]`, `[confirmation]`,
`[console]`), the identity record of the board in `[identity]`, payload
digests that the bench pins in `[[pins]]`, the devices and their connections
in `[devices]`, and in `[local]` a random salt and this machine's settings of
each device. A bench keeps its instance configuration outside this
repository; kyto holds a
[template](../../tools/templates/instance.toml) for one and examples, and no
value of any bench. This example uses documentation values only,
with an empty path prefix and a salt that no bench may use:

```toml
format = "kyto-bench instance"
format_version = 1
board = "raspberry-pi-5"

[tftp]
server_address = "192.0.2.10"
path_prefix = ""

[confirmation]
quantity = "supply_voltage"
on_at_least_micro = 4750000
off_at_most_micro = 500000
consecutive = 1
poll_ms = 100
on_timeout_ms = 3000
off_timeout_ms = 3000

[console]
ready_timeout_ms = 2000

[identity]
format = "kyto-bench board identity"
format_version = 1
board = "raspberry-pi-5"
revision_code = { value = "d04171", read = "firmware_log" }
pcb_version = { value = "4", read = "visual" }
soc_stepping = { value = "D0", read = "firmware_log_presence" }
memory.vendor = { value = "unknown", read = "visual" }
memory.part = { value = "unknown", read = "visual" }
ethernet_phy = { value = "unknown", read = "visual" }
spi_flash.jedec_id = { value = "ef4015", read = "firmware_log" }
spi_flash.part = { value = "unknown", read = "visual" }
eeprom_version = { value = "2026/09/25", read = "firmware_version" }
manufacturing_version = { value = "unknown", read = "firmware_log" }
min_boot_version = { value = "unknown", read = "software" }
boot_files = { value = ["bcm2712-rpi-5-b.dtb", "overlays/bcm2712d0.dtbo"], read = "tftp_reads" }

# The SHA-256 of an empty file.
[[pins]]
name = "empty-config"
files = [{ name = "config.txt", sha256 = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855" }]

[devices]
power = { kind = "simulated", model = "simulated" }
power_confirmation = { kind = "simulated", model = "simulated" }
console = { kind = "simulated", model = "simulated" }
delivery = { kind = "simulated", model = "simulated" }

[[devices.connections]]
from = "console"
to = "board debug UART"

[local]
salt = "9c1f5e0a7b3d48e2a6c0f4b8d2e71a35"
```

| Key or table | Required | Content |
| --- | --- | --- |
| `format`, `format_version` | yes | `"kyto-bench instance"`, `1` |
| `board` | yes | The `id` of the board description the bench is for |
| `[tftp]` | yes | `server_address`, the address of the TFTP server as the board's firmware prints it, and `path_prefix`, the prefix of every path that the board reads. The address, and the prefix unless it is empty, are 4 to 255 printable ASCII characters without spaces |
| `[confirmation]` | yes | How readings of the supply confirm that it is on or off, in micro-units of `quantity`, `"supply_voltage"` (microvolts) or `"supply_current"` (microamperes): `on_at_least_micro`, a reading at or above which the supply is on; `off_at_most_micro`, below the on threshold, a reading at or below which it is off; `consecutive`, the number of readings in a row that confirm a state, 1 to 1000; `poll_ms`, the interval between readings, 1 ms to one minute; `on_timeout_ms` and `off_timeout_ms`, the longest waits for each confirmation, 1 ms to one hour. The thresholds are integers and can be negative |
| `[console]` | yes | `ready_timeout_ms`, how long the console may take to be ready, 1 ms to one hour |
| `[identity]` | yes | The [identity record](#identity-records) of the board on the bench; its `board` is the `board` of the configuration |
| `[[pins]]` | no | Sets of payload digests that the bench pins, each with `name`, a name, and `files`, at least one `{ name, sha256 }` of a payload name and its SHA-256; the names of one set keep the rule for the names in one list of [payload names](#common-rules). A run plan entry takes its payload from a set by its name |
| `[devices]` | yes | The [devices of the bench and their connections](#devices) |
| `[local]` | yes | The [salt and this machine's settings of each device](#local-settings) |

### Devices

`[devices]` gives the device of each of the four roles of a bench, each as
`{ kind, model }`, and the connections of the bench:

- `power` switches the board's supply;
- `power_confirmation` confirms the supply state with a reading of its own;
- `console` is the board's serial console;
- `delivery` publishes payloads where the board reads them over TFTP.

`kind`, a name, is the kind of driver that runs the device, and `model`, a
line of text, is the model of the device. `connections` lists the
connections of the bench, each `{ from, to }` with two lines of text: those
between devices, between a device and the board or its supply, and those on
the board itself, such as a jumper between two pins of its header that a
test needs. Each end names a device by its role, or the board, the supply or
the host, and then its terminal or pin, such as `power relay NO` or
`board header pin 11, GPIO17`; the tool reads neither end. The key is
required, and the list can be empty. `[devices]` holds no address, relay
channel or local path. Reading a configuration checks only the form of
`kind`. A run opens the device of each role with the driver of its kind, and
a kind that the tool has no driver for is an input error. The tool has the
kind `simulated` for every role, and for each of these four one kind of real
device: `lcus-1`, `ina228-mcp2221`, `serial` and `tftp-directory`, which the
[local settings](#local-settings) describe. A bench's devices are all
simulated or all real, and a mix is an input error.

The bench hardware revision is the SHA-256 of the canonical JSON of the
`[devices]` table as written. The canonical JSON of a TOML value is UTF-8
without insignificant white space:

- a table is an object whose keys are in increasing order of their UTF-8
  bytes, and an array keeps its order;
- a string is written with `"` and `\` escaped by a backslash; backspace,
  form feed, line feed, carriage return and tab as `\b`, `\f`, `\n`, `\r` and
  `\t`; other characters below U+0020 as `\u00` followed by two lowercase
  hexadecimal digits; and every other character as itself;
- an integer is written in decimal, and a boolean as `true` or `false`;
- floats, dates and times have no canonical form and are refused.

For the example above the canonical JSON is this one line:

```json
{"connections":[{"from":"console","to":"board debug UART"}],"console":{"kind":"simulated","model":"simulated"},"delivery":{"kind":"simulated","model":"simulated"},"power":{"kind":"simulated","model":"simulated"},"power_confirmation":{"kind":"simulated","model":"simulated"}}
```

and the bench hardware revision is
`1c765f95dfd9d93d5ea7e41ad8936e847f378cb2a16c815c84f2bb4f4aebed38`. Since
`[devices]` holds no address, relay channel or path, the revision reveals
none. A comment, the order of keys and any change outside `[devices]`, such
as in `[local]` or in the identity record, leave it unchanged; another
device, model or connection changes it.

### Local settings

`[local]` holds `salt` and this machine's settings of each device in the
tables `[local.power]`, `[local.power_confirmation]`, `[local.console]` and
`[local.delivery]`, each optional, and nothing else. Addresses, relay
channels, port paths, directories and credentials go there, never into
`[devices]`. The keys of each table belong to the driver of the role's kind,
which reads them when a run opens the bench; reading a configuration reads
them only for the [values to hide](#values-to-hide).

`salt` is required: 32 lowercase hexadecimal digits, 128 random bits that a
bench generates once for its configuration, for example with:

```sh
openssl rand -hex 16
```

A missing salt, or one of another length or form, is an error, and so is a
salt that kyto publishes, such as those of the example above and of the
example configuration under `tools/examples/`, unless every device of the
configuration is of the kind `simulated`. A [receipt](#receipts) records the
SHA-256 of the whole configuration file, and its
[public version](#public-versions) shows every digest. The other values of a
configuration are few and could be guessed from a template and tried one by
one against that digest; with 128 random bits in the file, they cannot. The
salt itself never enters a receipt. The
[instance configuration template](../../tools/templates/instance.toml) and
the [example of a bench of real devices](../../tools/examples/bench-instance.toml)
hold no salt, only a text in its place that reading refuses, so each bench
generates its own.

The devices of the kind `simulated` share a simulated clock, which is the
bench clock of a run on them, so a run waits for nothing in real time and
its times are the same in every run. The power device switches a simulated
supply, which the confirmation device reads as 5100000 µV while it is on
and 0 µV while it is off. The delivery device keeps the staged payloads in
memory. The console replays recorded console output: `[local.console]` has
one key, `replay`, a list of files given as paths relative to the instance
configuration, and the n-th power-on of a run replays the n-th file, its
k-th line k ms after the supply comes on; after the last file, the board
writes nothing. The console answers nothing that it is sent, so the
response of a step must already be in the file. The other roles take no
settings, so their tables are absent or empty.

The devices of the real kinds take the settings below. Each table refuses
a key that its kind does not read, and opening the bench checks only their
form: no port, bridge or directory is opened then, so `power-off` works
while the console adapter or the TFTP directory is missing.

| Role | Kind | `[local.<role>]` | What the driver does |
| --- | --- | --- | --- |
| `power` | `lcus-1` | `port`, the absolute path of the callout device of the relay module's USB serial port, and `relay`, `"1"`, the one relay of the module | An LCUS-1 USB relay module (CH340). For each power command it opens the port exclusively and locks it, sets 9600 baud, 8 data bits, no parity and 1 stop bit, discards what the port holds, waits 250 ms, writes `A0 01 01 A2` to switch the supply on or `A0 01 00 A1` to switch it off, waits until the port has sent the frame, which is the time of the command, waits 150 ms more, restores the port and closes it. It never reads a reply and never sends a command again |
| `power_confirmation` | `ina228-mcp2221` | none: the table is absent or empty | A TI INA228 at the I2C address 0x40, read at 100 kHz through the Microchip MCP2221 or MCP2221A USB bridge (USB `04D8:00DD`) of the host. Its model is one of the two that the driver knows, each with a 15 mΩ shunt: `Adafruit 5832 INA228 board (15 mOhm shunt) with Adafruit 4471 MCP2221A bridge` and `Adafruit 5832 INA228 board (15 mOhm shunt) with Microchip ADM00559 MCP2221 bridge`. At its first reading it opens the one bridge of the host, exclusively on macOS, the host of a bench; on Linux it opens the bridge without exclusivity, so another process can use it at the same time. A host with no bridge or more than one, or a bridge that another program holds, makes that reading a failure of the device, and the next reading tries again. `supply_voltage` is the INA228's bus voltage and `supply_current` the current through the shunt; a current below −20 mA, from the board towards the relay, is a failure of the device, as the shunt would be wired the wrong way round. A reading is of a conversion that began after it was asked for |
| `console` | `serial` | `port`, the absolute path of the callout device of the USB serial adapter, another device than the power's | A USB serial adapter, opened exclusively for each cold boot at the line settings of the board description, which must be 115200 baud, 8N1. It discards what arrives in the first 50 ms after it opened, and stamps each chunk with the bench clock when it arrives on the host |
| `delivery` | `tftp-directory` | `dir`, the absolute path of the directory from which the TFTP server serves the board | As below |

The bench clock of real devices is the monotonic clock of the host,
started when the bench opens, which does not run while the host sleeps.
Its times are in nanoseconds, but a chunk's stamp is the time at which the
host received the chunk from the adapter, after the adapter's own buffering,
so it can be later than the board wrote its bytes, and every byte of a chunk
has the same stamp. Output that is still on its way to the host when a run
sends a step is recorded after the send.

The delivery device of the kind `tftp-directory` publishes into a directory
of the bench host from which a TFTP server serves the board. The path prefix
of `[tftp]` must be one directory name and `/`, such as `example/`, whose
name is not `releases` in any letter case: the board is served through a
symbolic link of that name in `dir`. Each staged generation is a new
directory `releases/<generation>` below `dir`, with files of the mode `0644`
and directories of `0755`; a name that `releases` holds already, in any
letter case, or that the link names, is never used again, and nothing in
`releases` is changed or removed. A link that names the new directory all
the same, through a path of its own, makes the staging fail before it writes
into that directory, which stays empty. Switching makes a new link whose
target is the relative path `releases/<generation>`, so that a server that
serves from a changed root resolves it as the tool does, and renames it over
the old link, so that the link's name stays present and names the old
generation or the new one. On macOS a lookup through the link that meets the
rename can fail with `EINVAL`, which is why the tool switches only while
readings confirm the supply off. A link to anything else, such as one that
another publisher left, is replaced the same way; a file or directory of
that name is refused. The tool switches only to a generation that the same
run or publication staged whole. From its first staging until it ends, a run
or a publication holds a lock on `dir`, so that no other one stages or
switches there meanwhile; `kyto-bench power-off` takes no lock. The tool
never deletes a generation, so whoever runs the bench removes old ones from
`releases/` by hand, never the one that the link names.

### Values to hide

The tool lists the instance values that a record of a run published from the
bench must not show, each with the name of its rule:

- the TFTP server address, `instance.tftp.server_address`;
- the path prefix when it is not empty, `instance.tftp.path_prefix`;
- the salt, `instance.local.salt`;
- every string of at least 4 bytes in the tables of `[local]`, in arrays and
  nested tables too, `instance.local.<role>.<key>`, with the keys of nested
  tables joined by `.`.

Shorter strings would be found in unrelated bytes, and numbers are not
listed.

### Checks against the board description

A configuration is checked with the board description that its `board`
names: the `id` of the description equals `board`; no
[value to hide](#values-to-hide) of the configuration occurs in the text of
the description, ignoring ASCII case; and the identity record passes the
[checks of an identity record](#identity-records) against the description.
A receipt records the description as it is, and a
[public version](#public-versions) never rewrites it, so a value of the bench
that the description holds, such as the path prefix `bench/` that the
Raspberry Pi 5 description uses as a stand-in, would leave no run of the
bench with a public version.

## Run plans

A run plan says what a run boots and what each cold boot must show: the
payload of each entry, with the SHA-256 of every file; how many times it is
booted and when a cold boot ends; the lines that must and must not appear;
the bytes sent to the board and the lines that must answer them; the
firmware versions, values and segments of the transcript; and the writes
that the entry enables. Whoever writes a plan keeps it with the record it is
for. A plan holds no value of a bench, such as an address, a path prefix or
a relay channel, not even in a comment: a receipt records the plan's text as
it is, and a [public version](#public-versions) never rewrites it.
`kyto-bench run` refuses a plan that holds a
[value to hide](#values-to-hide) of the instance configuration, ignoring
ASCII case, as an input error before it runs anything, and the leak check
refuses the public version of a receipt whose plan holds a value to hide of
at least 4 bytes, such as an address or a path prefix; a relay number
shorter than that is not searched for, so nothing finds one in a plan, and
it is for whoever writes the plan to keep it out. Payload files hold no
value of a bench either: a public version shows the SHA-256 of every payload
file, and that of a file made from a template with a value of the bench,
such as a server address on a kernel command line, would let the value be
found by trying candidates against it. Nothing checks the contents of
payload files for such values. The library reads and checks plans and reads
cold boots as their entries say, and `kyto-bench run` runs them.

A plan is UTF-8 text; bytes that are not UTF-8 are not read as a plan. The
library keeps the text that it reads a plan from without changing a byte:
line endings stay as written, a byte order mark at the start stays, and a
final newline is part of the text. A receipt records that text with the
SHA-256 of its bytes, and reading a receipt checks the digest against the
recorded text and reads the plan again from that same text, so the digest,
the text and the plan of a receipt cannot differ.

[`tools/examples/run-plan.toml`](../../tools/examples/run-plan.toml) is an
example for the Raspberry Pi 5 with two entries. Their payloads are the small
stand-in files under `tools/examples/payload/`, from which no board boots,
and the payload digests of the plan are theirs. The digest of the segment
`banner` is that of the two lines `Example echo payload` and
`BUILD id=0f1e2d3c4b5a69788796a5b4c3d2e1f00f1e2d3c`, each ended by CR LF,
which come between the start of the operating system and `READY` in
[`tools/examples/captures/echo.bin`](../../tools/examples/captures/echo.bin),
the example console output of this entry. Its second entry, with the digests
shortened here:

```toml
[[entries]]
name = "echo"
payload_dir = "echo"
payload = [
  { name = "config.txt", sha256 = "950cbaa5..." },
  { name = "bcm2712-rpi-5-b.dtb", sha256 = "ac448652..." },
  { name = "overlays/bcm2712d0.dtbo", sha256 = "f7fbb469..." },
  { name = "kernel.img", sha256 = "854a0536..." },
]
cold_boots = 1
boot_timeout_ms = 60000
end = { marker = "ready" }
markers = [{ name = "ready", line = '^READY$' }]
expect = [{ marker = "ready", count = 1 }]
forbid = [{ line = '^PANIC' }]
before_first_send = ["board.network_boot", "ready"]
steps = [{ after = "ready", send = "?\r", expect = '^STATS seq=1', timeout_ms = 1000 }]
values = [{ field = "build", line = '^BUILD id=(?P<value>[0-9a-f]{40})$' }]
segments = [{ name = "banner", from = "board.os_start", to = "ready", sha256 = "498b39e6..." }]
```

| Key | Required | Content |
| --- | --- | --- |
| `format`, `format_version` | yes | `"kyto-bench run plan"`, `1` |
| `board` | yes | The `id` of the board description |
| `reference` | no | A [reference](#references) for the plan |
| `[[entries]]` | yes | 1 to 100 entries, run in order, each with a name that no other entry has |

Each entry has these keys:

| Key | Required | Content |
| --- | --- | --- |
| `name` | yes | A name |
| `reference` | no | A [reference](#references) for the entry |
| `payload_dir` | yes | The directory that holds the source files of the payload, below the payload root that a run is given: a relative path in the form of a payload name |
| `payload` or `payload_pin` | exactly one of the two | `payload`, the payload files, at least one `{ name, sha256 }` of a payload name and its SHA-256, whose names keep the rule for the names in one list; or `payload_pin`, the name of a pinned set of the [instance configuration](#instance-configurations), whose files are the payload. An empty `payload` is an error, beside `payload_pin` too |
| `cold_boots` | yes | 1 to 100 |
| `boot_timeout_ms` | yes | The longest cold boot, counted from the power-on command, 1 ms to one hour. The steps begin once readings confirmed the power on, so it has to be longer than that takes |
| `end` | yes | When a cold boot [ends](#steps-and-the-end-of-a-cold-boot): `{ marker = "<marker>" }` or `"timeout"` |
| `max_capture_bytes` | no | The most bytes a cold boot captures, 1 to 16777216; 4194304 when not given |
| `[entries.firmware.<name>]` | no | The expected values of groups of the board's firmware version line `name`, as `<group> = "<value>"`, each value a line of text |
| `markers` | no | The entry's [markers](#markers-of-an-entry), each `{ name, line }` |
| `expect` | no | How often a marker appears: `{ marker, count }`, or `{ marker, min, max }` with `min`, `max` or both, `min` not above `max` |
| `order` | no | Each `{ markers = [...] }`, at least two distinct markers whose first occurrences appear in this order |
| `forbid` | no | Each `{ line, from, to }`: a line pattern that no line may match strictly between the first occurrences of the optional markers `from` and `to`; an end left out is the start or the end of the capture |
| `before_first_send` | no | Markers whose lines end before the first byte sent; only in an entry with steps |
| `steps` or `sends = false` | exactly one of the two | `steps`, at least one of the [steps](#steps-and-the-end-of-a-cold-boot), each `{ after, send, expect, timeout_ms }`; or `sends = false`, for an entry that sends nothing; `sends` is never `true`, and an empty `steps` is an error, beside `sends = false` too |
| `values` | no | Named values, each `{ field, line }`: `field`, a name that no other value of the entry has, and `line`, a line pattern with the group `value` |
| `segments` | no | Each `{ name, from, to, sha256 }`: a name that no other segment of the entry has, two markers and the SHA-256 of the bytes between their lines |
| `[entries.writes]` | no | `firmware`, `eeprom` and `storage`, each `false` unless written `true`: the [classes of writes](#write-triggers-and-refused-properties) that the entry enables |

Every list of an entry has at most 100 items, the markers of each `order`
included, and a plan has at most 1000 line patterns in all, the `line` and
`expect` of every entry; both bounds are checked before any pattern is
compiled. `line` and `expect` are [line patterns](#line-patterns); they need
no example.

### References

The `reference` of a plan or an entry is text supplied by whoever wrote the
plan, such as the record the plan is for. The tool does not interpret it and
keeps it as written, and a receipt records it unchanged. It is at most 1024
bytes and, like a line of text, has no control character: none of C0
(U+0000 to U+001F), DEL (U+007F) or C1 (U+0080 to U+009F).

### Markers of an entry

An entry's markers have distinct names. An entry refers to one of its own
markers by its name and to a marker of the board description as
`board.<name>`, such as `board.network_boot`. Every marker that `end`,
`expect`, `order`, `forbid`, `before_first_send`, `steps` and `segments`
name exists. One line can be a line of several markers.

### Steps and the end of a cold boot

A step sends `send`, a TOML string of 1 to 4096 bytes, as its UTF-8 bytes,
and expects a line that matches `expect` within `timeout_ms`, 1 ms to one
hour, of the send. Steps run in order:

- the first step is armed by the first line of its `after` marker, and each
  later step by the first line of its `after` marker that is read after the
  response of the step before it, which can be that response itself;
- an armed step is sent once the chunk that holds its trigger line has been
  read, and every chunk that the console held when the run looked last, at
  most 4 ms before it begins to send ([work bounds](contract.md#work-bounds)),
  which can end the cold boot first, at its capture limit or once its boot
  timeout has passed;
- its response is the first line that starts after the last byte received
  before the send and matches `expect`; it must be complete, ended by its
  LF, within `timeout_ms` of the send.

Only complete lines arm and answer steps and end a cold boot at its marker:
the unterminated last line of a capture does none of these. A send lies
between two chunks, before the first or after the last, never inside one.
Output that is still on its way to the host when a step is sent is recorded
after the send, and can be read as its response, so a step's `expect` should
match only output that the send causes.

`end = { marker = "<marker>" }` ends a cold boot once a complete line of the
marker has appeared and every step has its response. `end = "timeout"`
captures until the boot timeout. A run ends a cold boot at the boot timeout,
or when the `timeout_ms` of the step that waits for its response has passed,
once its bench clock reaches that time, whatever the console reports: a
console that reports nothing by then does not keep the cold boot going, and
one that reports a deadline earlier does not end it. Once that time has
passed, the run still takes a chunk that the console stamped before it and
holds already, and goes on; a chunk stamped at that time or later ends the
cold boot as the time does. A chunk stamped exactly at a deadline is
therefore kept, and a response that it completes passes, only when the run
was already waiting for it before its bench clock reached that deadline.

### Checks of a run plan

A plan is checked on its own when it is read. It is then checked with the
board description that its `board` names and with the pinned sets of the
instance configuration:

- `board` is the `id` of the description;
- every `board.<name>` marker is a marker of the description;
- every `[entries.firmware.<name>]` names a firmware version line of the
  description, and gives values only of groups that its line has;
- every `payload_pin` names a pinned set of the instance configuration.

### Payload checks

These checks of an entry's payload come before the board is powered. They
are made in a fixed order, and the first that fails refuses the run, as
[refused runs](#refused-runs) describe, under the name of its rule and with
its entry and file, so a run is refused under one rule only:

1. for each entry, in the order of the plan, and for each file of its
   payload, in increasing order of the bytes of the payload names (so
   `B.txt` comes before `a.txt`): `payload.source_digest`,
   `write.not_enabled` and `write.refused_property`; then, for the entry,
   `payload.variant_missing`;
2. once these pass for every entry, for each entry in the order of the plan,
   its payload is staged and, for each file in the same order of names,
   `payload.staged_digest`.

The checks of the first step need no device: `kyto-bench run` makes them
before it opens the bench, from the source files as it read them, and stages
a payload, through the write gate of its entry, only once they have passed.
A source file that cannot be read has no digest and fails
`payload.source_digest`, and a file that cannot be staged or read back fails
`payload.staged_digest`.

The rules are:

- `payload.source_digest`: the SHA-256 of every source file equals that of
  the payload;
- `payload.staged_digest`: the SHA-256 of every file of the staged copy, read
  back from where the board will read it, equals that of the payload;
- `write.not_enabled`: no payload file is a
  [write trigger](#write-triggers-and-refused-properties) of a class that the
  entry does not enable;
- `write.refused_property`: no payload file sets a refused property, whatever
  the entry enables;
- `payload.variant_missing`: the payload has every file of the
  [variant](#variants) whose value the identity record gives for the
  variant's field, ignoring ASCII case, and every file of every variant of a
  field whose value is unknown; names are compared ignoring ASCII case. The
  file of a refusal is the first missing file of the first variant, in the
  order of the board description, that misses one.

Once the board is served the entry's payload, `payload.served_digest`
compares the SHA-256 of every file of the copy that the board is served, read
through the served generation, with that of the payload, one check for each
file; a file that differs is a fault of the bench.

### How a cold boot is read

The library reads the transcript of a cold boot in [lines](#lines), with the
line patterns of the board description and of the entry. It reads a
transcript the same way while it is received and when a record of it is read
back, with each send placed after the bytes received before it, which a run
records only between two chunks, before the first or after the last, and
which [reading a receipt](#reading-a-receipt) therefore requires; the
unterminated last line of a capture is read when the capture ends, but not
for [steps or the end](#steps-and-the-end-of-a-cold-boot). A line is
named by its offset. From the lines, in order, it takes:

- **Boot modes.** A line of the `[boot_mode]` form gives the mode that the
  firmware tries. A network span runs from a boot mode line of the network
  mode to the next boot mode line or the end of the capture.
- **Markers.** Every line of a marker is an occurrence of it, with the time
  of the line.
- **TFTP transfers**, inside network spans only. A line of a server form
  names a server, which is compared with the server address of the instance
  configuration. A line of the `read` form is a file read in full; its path
  gives its payload name after the path prefix, as
  [firmware lines](#firmware-lines) describe. A path outside the prefix, and
  one whose rest after the prefix is not a payload name, name no payload
  file; a read records which of the two it is. Failed reads are not reads.
- **Firmware versions.** Every line of a firmware version gives the values of
  its named groups.
- **Identity values.** Every line that a `firmware_log`,
  `firmware_log_presence` or `firmware_version` way of reading matches gives
  a value of its field or part. When several lines give values of one field
  or part, they agree only when they give the same value; every distinct
  value is kept, so a disagreement shows.
- **Boot files.** The `tftp_reads` ways of reading give the boot files: each
  file of their `files` that the board read in full, compared ignoring ASCII
  case, once, under the payload name of its first read and in the order of
  first reads, with the SHA-256 that the entry's payload gives for the file
  of that name, ignoring ASCII case, or none when the payload has no such
  file.
- **Named values.** Every line of a `values` pattern gives the group `value`;
  several lines agree as identity values do.
- **Segments.** The SHA-256 of the bytes after the LF of the first line of
  `from` up to the first byte of the first line of `to` that starts after
  it, CR and LF bytes included; none when either line is missing.
- **Steps.** The line that armed each step, the send and the response, as
  [steps](#steps-and-the-end-of-a-cold-boot) describe.

## Receipts

A receipt is the record of one run: the inputs of judgement verbatim, every
event with its time on the bench clock, the raw console output of every cold
boot, and what each cold boot showed, with checks and verdicts. Receipts are
written by the tool and never edited by hand: reading a receipt refuses any
text that is not exactly the tool's rendering of what it holds. This section
describes version 1; the tool writes [version 2](#receipts-of-version-2),
which has the same keys and more. A receipt
holds no time of day and no date. Every time in it is a time of the bench
clock, in nanoseconds from the clock's origin, and the nonce, 128 random
bits, makes every receipt distinct.

A receipt is one JSON file in UTF-8, in the pretty form of the Rust
`serde_json` crate: two spaces of indentation, each member of an object and
each item of an array on a line of its own, `": "` after each key, `[]` for
an empty array, and a final newline. The keys of each object are in the
order in which this section lists them. Strings are escaped as in the
[canonical JSON](#devices) of the devices table, integers are written in
decimal, and a value that is absent is `null`. A receipt of a run on
simulated devices, with the example instance configuration above, starts
like this:

```json
{
  "format": "kyto-bench receipt",
  "format_version": 1,
  "nonce": "f0e1d2c3b4a5968778695a4b3c2d1e0f",
  "tool": {
    "commit": "0123456789abcdef0123456789abcdef01234567",
    "clean": true
  },
  "evidence": {
    "eligible": false,
    "reasons": [
      {
        "rule": "evidence.simulated",
        "detail": "the run used simulated devices"
      }
    ]
  },
  "bench": {
    "hardware_revision": {
      "kind": "devices-sha256",
      "value": "1c765f95dfd9d93d5ea7e41ad8936e847f378cb2a16c815c84f2bb4f4aebed38"
    },
    "simulated": true
  },
```

| Key | Content |
| --- | --- |
| `format`, `format_version` | `"kyto-bench receipt"`, `1` |
| `nonce` | 128 random bits, as 32 lowercase hexadecimal digits |
| `tool` | `commit`, the commit of the tool as 40 lowercase hexadecimal digits, or `null` when it is unknown; and `clean`, whether the tool's working tree had no changes, or `null` when it is unknown |
| `evidence` | Whether the receipt is [eligible as evidence](#evidence) |
| `bench` | `hardware_revision`, with `kind`, `"devices-sha256"`, and `value`, the [bench hardware revision](#devices); and `simulated`, whether any device of the bench is of the kind `simulated` |
| `inputs` | The [inputs of judgement](#inputs-of-judgement) |
| `reference` | The [reference](#references) of the run plan, or `null` when it has none |
| `refusal` | `null`, or why the run was [refused](#refused-runs) |
| `start` | `events`, the [events](#events) before the first entry |
| `entries` | The [record of each entry](#entries-and-cold-boots) of the plan, in order |
| `verdict` | The verdict of the run, `"PASS"`, `"FAIL"` or `"BENCH FAULT"`, or `null` when the run was refused |

### Evidence

`evidence` has `eligible` and `reasons`, a list of `{ rule, detail }`.
`reasons` holds exactly the rules of this closed set that apply to the
receipt, each once and in this order, with `detail` saying what was found:

- `evidence.commit_unknown`: `tool.commit` is `null`;
- `evidence.tree_changed`: `tool.clean` is not `true`, since the tree had
  changes or whether it had is unknown;
- `evidence.simulated`: `bench.simulated` is `true`.

`eligible` is `true` exactly when `reasons` is empty: only a receipt of a run
whose every device is real, made by a tool of a known commit without
changes, is eligible as evidence.

`tool.commit` and `tool.clean` describe the tree as it was when the tool was
built. Every build of the tool asks Git for them again, so a change made
after an earlier build, an untracked file included, makes the next build's
`clean` `false`. `clean` is `true` only when `git status` shows no change and
no untracked file, no tracked file is marked assume-unchanged or
skip-worktree, and no untracked file is hidden by anything but the
`.gitignore` files of the tree, such as `.git/info/exclude` or the excludes
file of the Git configuration. A build from a source tree that is not a Git
checkout of its own records both as `null`; neither comes from the
environment of the build.

### Inputs of judgement

`inputs` holds what the checks and verdicts of a run read, so that a receipt
can be read without the files of the bench:

- `run_plan`: `sha256`, the SHA-256 of the bytes of the run plan, and
  `text`, its text [as read](#run-plans);
- `board_description`: `id`, `sha256` and `text`, the id of the board
  description, the SHA-256 of its bytes and its text;
- `instance`: `sha256`, the SHA-256 of the instance configuration file, and
  `parameters`, the tables `tftp`, `confirmation`, `console`, `identity` and
  `pins` of the configuration, each with its keys; `pins` is a list, empty
  when the configuration pins no set.

Apart from the digest of the whole file, the devices of an instance
configuration enter a receipt only as the bench hardware revision, and its
`[local]` table only as the relay of each power event: the salt and the other
values of `[local]` never do.

`parameters.identity` records the identity record as an object of `format`,
`format_version`, `board` and `fields`. `fields` lists each field and part of
the record once, in the order of [the ten fields](#the-ten-fields), as
`{ field, part, value, read }`: `part` is the name of the part, or `"value"`
for a field without parts; `value` is a string, `"unknown"` included, an
integer or a list of payload names; and `read` is the way of reading.

### Events

Every event is an object of `at_ns`, its time on the bench clock in
nanoseconds; `received`, the number of bytes of the cold boot's console
output received before it; `event`, its kind; and the keys of its kind:

| `event` | Keys | What happened |
| --- | --- | --- |
| `power` | `command`, `"on"` or `"off"`, and `relay` | The power device reported that it sent the command. `relay` is the relay it switched, as a string, from this machine's settings of the power device, or `null` for a simulated device |
| `reading` | `quantity`, `"supply_voltage"` or `"supply_current"`, and `micro` | A reading of the device that confirms the supply state, in micro-units of `quantity` |
| `console_ready` | none | The console is open and keeps every byte from now on |
| `console_closed` | none | The console is closed |
| `send` | `step`, the index of the step in the entry, and `bytes_base64` | The bytes of the step were sent to the console |
| `end` | `reason`: `"end_condition"`, `"boot_timeout"`, `"step_timeout"`, `"byte_limit"`, `"chunk_limit"` or `"device_error"` | The cold boot ended |
| `switch` | `generation`, `g` followed by six decimal digits | The board is served the staged generation of that name |
| `device_error` | `role`, a [device role](#devices), and `detail` | A device of that role failed |

### Entries and cold boots

The record of an entry has these keys:

| Key | Content |
| --- | --- |
| `index` | The position of the entry in the plan, from 0 |
| `name`, `reference` | The `name` and `reference` of the plan's entry; `reference` is `null` when it has none |
| `payload` | `pin`, the `payload_pin` of the entry, or `null`; `generation`, the generation that holds its staged payload, or `null`; and `files` |
| `events` | The events of the entry outside its cold boots: the switch to its generation and the failures of devices then, and, when a fault ended the run before readings confirmed the last power off, the power off that the run sent once more and its readings |
| `checks` | The [checks](#checks) of the entry |
| `cold_boots` | The record of each cold boot that was run, at most the `cold_boots` of the plan's entry |
| `verdict` | `"PASS"`, `"FAIL"`, `"BENCH FAULT"` or `"NOT RUN"`; only an entry is ever `"NOT RUN"`, and an entry that was not run has no cold boot |

`payload.files` lists the files of the entry's payload, those of its
`payload` in the plan or those of the set of `inputs.instance.parameters.pins`
that its `payload_pin` names, by name and in the same order, each as
`{ name, bytes, source_sha256, staged_sha256, served_sha256 }`: its size in
bytes and the SHA-256 of its source file, of its staged copy and of the copy
that the board is served, which the [payload checks](#payload-checks)
compare, each `null` when that file was not read.

The record of a cold boot has `index`, its number from 0; `events`;
`serial`; `observations`; `checks`; and `verdict`, `"PASS"`, `"FAIL"` or
`"BENCH FAULT"`. `serial` holds the bytes received from the console in the
cold boot exactly as they arrived, with no line ending changed and nothing
decoded:

- `length`, the number of bytes, at most the `max_capture_bytes` of the
  plan's entry;
- `bytes_base64`, the bytes in base64, in the standard alphabet with `=`
  padding and without line breaks. The bytes of a `send` event are written
  the same way, and only this canonical encoding is read;
- `index`, the chunks in which the bytes arrived, each `[offset, at_ns]`:
  the offset of its first byte and the time it was received, as
  [lines](#lines) use them. Offsets start at 0, increase and stay below
  `length`, and times do not decrease; a cold boot without bytes has an
  empty index. The index has at most 65536 chunks.

`observations` are what the cold boot shows, as
[a cold boot is read](#how-a-cold-boot-is-read), each line named by its
offset. A value taken from the console output is its bytes read as UTF-8,
with each sequence that is not UTF-8 written as U+FFFD. TFTP server addresses
and paths are not copied: a server line is recorded with whether it names the
server of the instance, and a read with its payload name.

| Key | Content |
| --- | --- |
| `markers` | Each line of a marker as `{ name, line, at_ns }`: a marker of the entry by its name or of the board as `board.<name>`, and the time of the line |
| `boot_modes` | Each boot mode line as `{ mode, line }` |
| `firmware` | Each line of a firmware version as `{ name, line, groups }`, with `groups` the `[group, value]` pairs of the named groups that took part in the match, in the order of the pattern |
| `identity` | Each identity field or part that lines give, as `{ field, values, lines }`: the field written `field` or `field.part`, every distinct value in the order it first appeared, and every line that gave one. The lines agree when `values` has one item |
| `tftp` | `servers`, each line that names the TFTP server as `{ line, instance }`, with whether it names the server of `inputs.instance.parameters.tftp`; and `reads`, each file read in full as `{ line, name, inside_prefix, bytes }`, with its payload name, or `null` when its path is outside the path prefix or its rest after the prefix is not a payload name; whether its path is inside the prefix; and the size that the line gives, or `null` |
| `boot_files` | Each boot file as `{ name, sha256 }`, with the SHA-256 that the entry's payload gives for it, or `null` |
| `values` | Each named value of the entry that lines give, as `{ field, values, lines }`, like `identity` |
| `segments` | Each segment whose two lines appeared, as `{ name, from_line, to_line, sha256 }` |
| `steps` | Each step that was armed, as `{ step, trigger_line, send_event, response_line }`: the line that armed it, the index of its `send` event among the events of the cold boot, and the line of its response, each of the last two `null` when there is none |

A cold boot of an entry with the marker `ready`, `'^READY$'`, and the step
`{ after = "ready", send = "?\r", expect = '^STATS seq=1', timeout_ms = 1000 }`
received the lines `  4.94 Boot mode: NETWORK (02) order f1`, `READY` and
`STATS seq=1`, each ended by CR LF, in three chunks. Its record starts like
this, shown with less indentation:

```json
{
  "index": 0,
  "events": [
    {
      "at_ns": 5100000000,
      "received": 0,
      "event": "console_ready"
    },
    {
      "at_ns": 5100000000,
      "received": 0,
      "event": "power",
      "command": "on",
      "relay": null
    },
    {
      "at_ns": 5200000000,
      "received": 0,
      "event": "reading",
      "quantity": "supply_voltage",
      "micro": 5100000
    },
    {
      "at_ns": 7600000000,
      "received": 48,
      "event": "send",
      "step": 0,
      "bytes_base64": "Pw0="
    },
    {
      "at_ns": 7700000000,
      "received": 61,
      "event": "end",
      "reason": "end_condition"
    },
    {
      "at_ns": 7700000000,
      "received": 61,
      "event": "power",
      "command": "off",
      "relay": null
    },
    {
      "at_ns": 7800000000,
      "received": 61,
      "event": "reading",
      "quantity": "supply_voltage",
      "micro": 0
    },
    {
      "at_ns": 7800000000,
      "received": 61,
      "event": "console_closed"
    }
  ],
  "serial": {
    "length": 61,
    "bytes_base64": "ICA0Ljk0IEJvb3QgbW9kZTogTkVUV09SSyAoMDIpIG9yZGVyIGYxDQpSRUFEWQ0KU1RBVFMgc2VxPTENCg==",
    "index": [
      [
        0,
        6100000000
      ],
      [
        41,
        7600000000
      ],
      [
        48,
        7700000000
      ]
    ]
  },
  "observations": {
    "markers": [
      {
        "name": "board.network_boot",
        "line": 0,
        "at_ns": 6100000000
      },
      {
        "name": "ready",
        "line": 41,
        "at_ns": 7600000000
      }
    ],
    "boot_modes": [
      {
        "mode": "NETWORK",
        "line": 0
      }
    ],
    "firmware": [],
    "identity": [],
    "tftp": {
      "servers": [],
      "reads": []
    },
    "boot_files": [],
    "values": [],
    "segments": [],
    "steps": [
      {
        "step": 0,
        "trigger_line": 41,
        "send_event": 3,
        "response_line": 48
      }
    ]
  },
```

### Checks

`checks` list the rules evaluated on each subject, passing ones included, in
the order that this section gives, each as
`{ rule, subject, result, detail }`. `result` is `"pass"`, `"fail"` or
`"fault"`, and `detail`, which says what was found, is present exactly when
the result is not `"pass"`. A detail names lines by their offsets and copies
no value of the console output or of the bench. A fault is a fault of the
bench; a failure is one of the board or its payload.

The checks of an entry are, in this order:

- for the first entry, when `start.events` is not empty,
  `power.off_unconfirmed` on the subject `start`: a fault unless readings
  [confirm](#the-supply) the power off that `start.events` end with;
- `device.error` for each `device_error` event, first of `start.events` for
  the first entry, then of the entry's own events, each in the order of the
  events: a fault on the subject of the device's role, with the device's
  detail;
- once a `switch` event shows that the board is served the entry's
  generation, `payload.served_digest` for each file of its payload, in the
  order of the payload, with the payload name as `subject`: a fault when the
  copy that the board is served has another SHA-256 than the payload gives,
  or was not read, as in `the served copy of config.txt was not read`.

The checks of a cold boot are, in this order, each rule once unless the
table says otherwise:

| Rule | Subject | Result | It does not pass when |
| --- | --- | --- | --- |
| `console.not_ready` | `console` | fault | the cold boot has no `console_ready` event |
| `power.on_unconfirmed` | `on` | fault | the cold boot has no power on, or readings do not [confirm](#the-supply) it |
| `power.off_interval` | `on` | fault | only for a cold boot with a power on: the supply was not confirmed off before the cold boot, or an event of a step that follows `wait_off_interval` in the board's `cold_boot.order`, the console ready or the power on, came less than `off_interval_ms` after that confirmation |
| `power.off_unconfirmed` | `off` | fault | the last power command of the cold boot is not a power off that readings confirm |
| `power.order` | `events` | fault | an event is [out of order](#the-supply) |
| `console.before_power_on` | `console` | fault | a chunk of the console output was received before the power on, or the cold boot has console output but no power on: output while the supply was confirmed off contradicts that confirmation |
| `device.error` | the role of the device | fault | one check for each `device_error` event, which it reports |
| `boot.network` | `board.` and the board's `network_marker` | fail | no boot mode line is of the board's network mode |
| `boot.fallback` | the same | fail | the last boot mode line is of another mode |
| `boot.end` | the marker of `end`, or `timeout` | fail | with an end marker, no complete line of it, ended by its LF, appeared by the boot timeout, `boot_timeout_ms` after the power on; with `end = "timeout"`, the cold boot ended before the boot timeout |
| `console.byte_limit` | `console` | fail | the cold boot ended at the capture limit, its `end` reason `byte_limit` or `chunk_limit` |
| `marker.count` | the marker | fail | for each `expect`, in order: the marker appeared another number of times |
| `marker.order` | the markers of the `order`, separated by spaces | fail | for each `order`: one of the markers did not appear, or the first line of one does not start after the first line of the one before |
| `marker.forbidden` | the index of the item in `forbid`, from `0` | fail | for each `forbid`: a line strictly between the first lines of `from` and `to` matches `line`; an end left out, or a `to` that did not appear, is the start or the end of the capture, and a `from` that did not appear leaves no line between |
| `marker.before_first_send` | the marker | fail | for each of `before_first_send`: a byte was sent and the first line of the marker, its line ending included, did not end before the first byte sent |
| `step.response` | the index of the step, from `0` | fail | for each step: it was not armed or not sent, or no response was complete within its `timeout_ms` of its send |
| `step.declared_none` | `sends` | fail | instead of `step.response`, for an entry with `sends = false`: a byte was sent |
| `firmware.version` | the name of the firmware version line | fail | for each `[entries.firmware.<name>]`, in the order of the names: no line of it appeared, or a line of it does not give one of the expected values |
| `segment.digest` | the name of the segment | fail | for each segment: its two lines did not both appear, or the bytes between them have another SHA-256 |
| `tftp.server` | `servers` | fail | a line names another TFTP server than the instance's |
| `tftp.prefix` | `reads` | fail | the path of a file read in full is outside the path prefix |
| `tftp.unplanned_file` | `reads` | fail | a file read in full inside the path prefix is not a file of the entry's payload, compared ignoring ASCII case |
| `identity.disagree` | `identity` | fail | the lines of an identity field or part give different values |

### The supply

The readings that follow a power command, up to the next power command,
confirm it when `consecutive` of them in a row are of the `quantity` of the
confirmation parameters, each at or above `on_at_least_micro` for a power on
or at or below `off_at_most_micro` for a power off, and all taken at or
after the time of the command and within `on_timeout_ms` or `off_timeout_ms`
of it. A reading of another quantity, or on the other side of the threshold,
starts the count again.
The supply was last confirmed off at the time of the reading that confirms
the last power command of the events before, when that command is a power
off; for the first cold boot of a run, those are `start.events`, and for any
other, the events of the cold boot before it, in the same entry or the one
before.

The events of a cold boot are in order when neither their times nor the
bytes received before them ever decrease, and when they keep these phases,
in this order: the console ready; the power on and the readings after it;
the sends; the end; the power off and the readings after it; the console
closed. A device error can come in any phase.

### Verdicts

- A cold boot is `"BENCH FAULT"` when one of its checks is a fault, else
  `"FAIL"` when one failed, else `"PASS"`.
- An entry with no event, no check and no cold boot is `"NOT RUN"`. Any
  other entry is `"BENCH FAULT"` when one of its checks is a fault or one of
  its cold boots is `"BENCH FAULT"`, else `"FAIL"` when one of its cold boots
  is `"FAIL"`, else `"PASS"` when it ran every cold boot of its plan entry;
  an entry that stopped short of them without a failure or a fault is
  `"BENCH FAULT"`.
- A run is `"BENCH FAULT"` when one of its entries is `"BENCH FAULT"` or
  `"NOT RUN"`, which only a fault leaves; else `"FAIL"` when one is
  `"FAIL"`; else `"PASS"`. A refused run has no verdict.

A cold boot that does not pass is the last of its entry: an entry fails at
its first failed cold boot, and the next entry follows. A fault ends the
run, and every entry after the one that holds it is `"NOT RUN"`. When
readings did not confirm the last power off before the fault ended the run,
the run switches the supply off once more and records that command, its
readings and any failure of a device in the `events` of the entry that holds
the fault, and its error output says whether readings confirmed that power
off.

### Refused runs

A run whose payload the [payload checks](#payload-checks) refuse is refused
before any power command, and its receipt shows it:

- `refusal` is `{ rule, entry, subject, detail }`: the rule, the index of
  the entry that it concerns, the payload name of the file that it found,
  and what was found, as in `the staged copy of config.txt was not read`;
- `verdict` is `null`, since a refused run is not judged;
- `start.events` is empty, and every entry is `"NOT RUN"`, with no event, no
  check and no cold boot.

The rules that refuse a run are `payload.source_digest`,
`payload.staged_digest`, `write.not_enabled`, `write.refused_property` and
`payload.variant_missing`, and each names its entry and its file. Every
receipt has exactly one of `refusal` and `verdict`.

### Reading a receipt

The library reads a receipt strictly:

1. The text must be JSON in UTF-8. Its `format` and `format_version` are
   read first.
2. Every key is read. A key that the format does not have, a missing key, an
   event of another kind, a value of the wrong type or form, such as a
   digest that is not 64 lowercase hexadecimal digits, and base64 that is
   not canonical are errors; the `detail` of a check that passed is the only
   key that is left out.
3. The text must be exactly the rendering of what it holds, so any edit, of
   a value, of white space, of the order of keys, of an escape or of the
   final newline, is refused.
4. The parts must agree:
   - `nonce` is 32 lowercase hexadecimal digits, and `tool.commit` is 40 or
     `null`;
   - `evidence` keeps the [rules of evidence](#evidence);
   - each recorded text has its SHA-256; the recorded plan is a run plan of
     this version, and the recorded description a board description of this
     version whose `id` is `board_description.id`; the plan passes the
     [checks of a run plan](#checks-of-a-run-plan) against that description
     and the recorded pinned sets; and the recorded parameters keep the
     rules of an instance configuration, the identity record, read as an
     identity record is, its checks against the description included;
   - `reference` is that of the plan, and `entries` has one record for each
     entry of the plan, in order, with its index, `name`, `reference`,
     `payload_pin` as `payload.pin`, and the names of its payload files;
   - exactly one of `refusal` and `verdict` is not `null`, a refused run is
     recorded as [refused runs](#refused-runs) are, and `refusal.entry` is
     the index of an entry of the plan;
   - only an entry is `"NOT RUN"`, and it has no cold boot; an entry has at
     most the cold boots of the plan's entry, numbered from 0;
   - each `serial` has the `length` and an `index` of its bytes, of at most
     65536 chunks, and at most the `max_capture_bytes` of the plan's entry;
   - each `send` event of a cold boot has as `received` the offset of one of
     the chunks of its `serial`, or its `length`: a send comes between two
     chunks, before the first or after the last, never inside one. A cold
     boot that received nothing has an empty `index` and the `length` 0, so
     each of its sends has `received` 0. That the `received` of the events
     of a cold boot, its sends among them, never decreases is not checked
     here but by `power.order`, which finds such events
     [out of order](#the-supply) when the verdicts are re-derived;
   - each check has `detail` exactly when it did not pass.

Reading a receipt does not check the rule names of checks and refusals
against the lists above, so that the rules can be refined without a new
version of the format, nor the times of events or their order, beyond where
each send falls among the chunks, nor whether the observations, checks and
verdicts follow from the record:
[re-deriving verdicts](#re-deriving-verdicts) does. The time of a send is
not compared with the times of the chunks: a console stamps chunks as they
arrive, which can be while a send is under way, so the chunk after a send
can carry an earlier time than the send.

## Public versions

A public version holds a receipt with the values that identify the board, the
network or the bench, as its board description and instance configuration give
them, replaced by `#`, byte for byte, and lists what was replaced, so that the
record of a run can be published from a bench. The library makes it from the
receipt, with the sensitive lines of the board description that the receipt
records and of the description of the same `id` built into the tool, and the
[values to hide](#values-to-hide) of the instance configuration, and gives it
only when the [leak check](#the-leak-check) finds none of those values in it.
It is written in the form of a receipt and [read as
strictly](#reading-a-public-version). This section describes version 1; the
tool writes [version 2](#public-versions-of-version-2). A public version is
for reading: where bytes were replaced it no longer shows what the board sent,
and the receipt stays the record of the run.

The sensitive lines of [the Raspberry Pi 5](#the-raspberry-pi-5) are forms
of lines of its firmware. A value that only the software that the firmware
starts prints, such as the host name of an operating system, an address that
its DHCP client was given or an IPv6 address formed from the board's MAC
address, is replaced only where its bytes equal a value to hide: a later
line that prints the MAC address with colons has it replaced, but an IPv6
interface identifier formed from it stays. The leak check searches for the same values, so it does not refuse
such a public version. An entry whose cold boot can start an operating
system that prints such values, such as one on the board's SD card that a
network boot falls back to, can keep them out of its receipt by ending at
`board.os_start`, the line of the firmware that starts it.

When the cold boot of a receipt received these lines, each ended by CR LF,
on a bench whose TFTP server is `192.0.2.10` and whose path prefix is empty:

```text
  4.37 BOOTMODE: 0x06 partition 0 build-ts BUILD_TIMESTAMP=1700000000 serial 1234abcd boardrev d04171 stc 4371234
  5.51 NETWORK: 00:00:5e:00:53:01 wait for link TFTP: 192.0.2.10
READY
```

its public version, with the receipt digest shortened here, starts like this:

```json
{
  "format": "kyto-bench public receipt",
  "format_version": 1,
  "receipt_sha256": "395991dc...",
  "placeholder": "#",
  "withheld": [
    {
      "field": "/nonce",
      "length": 32,
      "rule": "nonce"
    },
    {
      "field": "/inputs/instance/parameters/tftp/server_address",
      "length": 10,
      "rule": "instance.tftp.server_address"
    }
  ],
  "replacements": [
    {
      "field": "/entries/0/cold_boots/0/serial/bytes_base64",
      "offset": 77,
      "length": 8,
      "rules": [
        "board.board-serial"
      ]
    },
    {
      "field": "/entries/0/cold_boots/0/serial/bytes_base64",
      "offset": 131,
      "length": 17,
      "rules": [
        "board.network-link"
      ]
    },
    {
      "field": "/entries/0/cold_boots/0/serial/bytes_base64",
      "offset": 169,
      "length": 10,
      "rules": [
        "board.network-link",
        "instance.tftp.server_address"
      ]
    }
  ],
  "receipt": {
    "format": "kyto-bench receipt",
    "format_version": 1,
    "nonce": "################################",
```

| Key | Content |
| --- | --- |
| `format`, `format_version` | `"kyto-bench public receipt"`, `1` |
| `receipt_sha256` | The SHA-256 of the receipt file, the bytes of its rendering |
| `placeholder` | `"#"`, the byte that replaces every byte of a value |
| `withheld` | The [fields always withheld](#withheld-fields), each as `{ field, length, rule }` |
| `replacements` | The [replacements](#replacements), each as `{ field, offset, length, rules }` |
| `receipt` | The receipt with every withheld field and every replacement made, its keys in the same order |

`field` is a JSON pointer into the receipt, such as
`/entries/0/cold_boots/0/serial/bytes_base64`, and offsets and lengths count
bytes. Neither list records a replaced value.

### Withheld fields

`withheld` lists the fields that a public version withholds whatever any rule
finds, in this order, each unless it is empty: `/nonce`, rule `nonce`;
`/inputs/instance/parameters/tftp/server_address`, rule
`instance.tftp.server_address`; and
`/inputs/instance/parameters/tftp/path_prefix`, rule
`instance.tftp.path_prefix`. Each becomes as many `#` as it has bytes. The
nonce is never empty, so it is always withheld.

### Values to hide in a receipt

A public version must not show these values, each found under its rule:

- every hit: each recorded stream, the console output of a cold boot or the
  bytes of a `send` event, is decoded and cut into pieces at every LF and
  every CR; each piece is searched for every match of each
  [sensitive line](#sensitive-lines) of the board description that the
  receipt records, and of the description of the same `id` built into the
  tool when it differs, wherever the match starts, each match after the end
  of the one before; and the bytes of each named group of each match are a
  hit of the rule `board.<name>`, unless they are empty or one of the
  `never` values of the description whose line matched. A CR left where an
  LF was lost, a stray byte before or after a line, and two lines run
  together thus keep no line from its form, and a recorded description that
  lacks a form of the built-in one hides no less;
- the TFTP server address and path prefix of
  `inputs.instance.parameters.tftp`;
- the `relay` of each `power` event, under the rule
  `instance.local.power.relay`;
- the [values to hide](#values-to-hide) of the instance configuration;
- the nonce, under the rule `nonce`.

Values shorter than 4 bytes are not searched for, since they would be found
in unrelated bytes; the span of a hit is replaced whatever its length. Values
are found ignoring ASCII case, so a MAC address that a later line prints in
upper case is found too. A
receipt with more than 1024 values to hide besides the nonce, a value
counted once for each rule that finds it, or with more than 64 KiB of them
in all, has no public version: the leak check fails under the rule
`public.values_limit`, with the whole receipt, the empty pointer, as its
field.

### Replacements

Each of these spans is replaced, every byte by `#`:

- in each recorded stream, the span of every hit;
- in each stream and in every other string of the receipt, every occurrence
  of a value to hide of at least 4 bytes other than the nonce;
- every `relay` of a `power` event, whole, under the rule
  `instance.local.power.relay`. A relay number shorter than 4 bytes is not
  searched for, since it would be found in unrelated bytes; it is replaced
  where the receipt records it. A longer one is also a value to hide, found
  wherever it occurs;
- the unterminated last line of the console output of each cold boot, whole,
  under the rule `console.unterminated_line`: a sensitive line cut short by
  the end of a capture may not match its form, though it holds a value.

Spans that overlap or are equal make one replacement, whose `rules` lists
every rule that found them, once each, sorted. `offset` counts the decoded
bytes of a stream or the UTF-8 bytes of a string; in a string, a span is
widened to whole characters, so that the string stays UTF-8. A stream is
encoded again from its replaced bytes, so its `length` and `index` stay the
same. `replacements` are in the order of their fields in the receipt, and
in the order of their offsets within a field.

The recorded texts of the run plan and the board description, every digest
(the `sha256` keys, the keys that end in `_sha256` and the value of the
hardware revision), the keys of objects and numbers are never rewritten, and
the withheld fields have no replacement. A value to hide in a recorded text
or a digest stays, and the leak check refuses the public version.

### The leak check

Before the library gives a public version, it checks that:

- the public version passes [its reading](#reading-a-public-version);
  otherwise the check fails under the rule `public.form`, with the JSON
  pointer, in the public version, of what reading refuses as its field;
- no value to hide of at least 4 bytes, the nonce included, occurs, ignoring
  ASCII case, in any string of its receipt or in the decoded bytes of its
  streams, the recorded texts and the digests included;
- the sensitive lines of the board description that it records, and of the
  description of the same `id` built into the tool, matched again in its
  streams, hold nothing but `#`;
- every `relay`, and the unterminated last line of the console output of
  each cold boot, hold nothing but `#`;
- no segment of `observations.segments` covers a replaced byte of its cold
  boot's console output, from the first byte of the line of `from` up to
  the first byte of the line of `to`; such a segment fails under the rule
  `segment.covers_hidden`, at its `sha256`.

When a check fails, the library gives no public version, only the rule and
the field of each value found, never the value. A hit inside a digest, such
as a board serial number that is part of a payload digest, and an instance
value in the text of the run plan, such as the TFTP server address in a
comment, both fail it: a run whose plan holds a value to hide has no public
version. A receipt whose recorded board description cannot be read has none
either: making it fails under `public.form`, with the field
`/inputs/board_description/text`.

### Reading a public version

The library reads a public version as strictly as a receipt: its `format`
and `format_version` first, every key with none missing or unknown, and a
text that is exactly the rendering of what it holds. Then the parts must
agree:

- `placeholder` is `"#"`;
- `withheld` lists exactly the [withheld fields](#withheld-fields) that
  `receipt` holds as strings that are not empty, in their order and with
  their lengths, `/nonce` among them, and each of those strings is all `#`;
- each replacement names a string of `receipt` that a public version
  rewrites, not a recorded text, a digest or a withheld field; its span is
  not empty and lies within the decoded bytes of the stream, or the UTF-8
  bytes of the string, and holds only `#`; it comes after the replacement
  before it, in the order of the fields in `receipt` and of the offsets
  within a field, without overlapping it; and its `rules` are not empty,
  sorted and distinct;
- `receipt`, read with `0` for each replaced byte of a string, such as a
  payload name of which a hit replaced a part, is a receipt of version 1 in
  the form of the format: every key, none missing or unknown, every value of
  its type and form, and its keys as a receipt renders them, in their order,
  with `null` for each absent value and no `detail` of a check that passed.
  The rules that tie the parts of a receipt
  together are not checked, since replaced values no longer show what the
  run recorded; its board description must be one that the library reads.

A replaced byte of a fixed word of the format, such as a check result,
leaves `receipt` out of form, so its public version fails reading and the
leak check: the library refuses such a public version rather than give one
that cannot be read.

### Why the receipt digest can be published

`receipt_sha256` ties a public version to its receipt. The receipt holds the
nonce, 128 random bits that the public version withholds, so the digest
cannot be checked against guesses of the replaced values, however few they
are, and reveals none of them. The digest of the instance configuration file
in `inputs.instance.sha256` is protected in the same way by the
[salt](#local-settings) of the configuration. The digest of a segment has no
such secret: it covers bytes that the public version shows, but for those it
replaced, which could be found by trying their values one by one against
it. That is why the leak check refuses a segment over a replaced byte.

The digests of payload files, in the run plan, the pinned sets and the
records of entries and boot files, are shown in full and have no secret
either. They reveal nothing as long as payload files hold no value of the
bench, as [run plans](#run-plans) require.

## Re-deriving verdicts

A receipt holds every input of the checks and verdicts of its run: the run
plan and the board description as read, the instance parameters, the
digests of every payload file, every event and the console output of every
cold boot. The library function `kyto_bench_core::rejudge::rejudge` takes a
receipt that has been [read](#reading-a-receipt) and makes its judgement
again from these alone, without a payload, an instance configuration, a
device or a clock:

1. It reads the recorded run plan and board description again.
2. It makes [`evidence`](#evidence) again from `tool` and `bench.simulated`.
3. It makes the [payload checks](#payload-checks) again, in their order,
   from the recorded digests: the source digests from `source_sha256`, the
   write triggers from the payload names and the entry's `writes`, the
   variants from the recorded identity record, and the staged digests from
   `staged_sha256`. Whether a file sets a refused property shows only in
   its bytes, which a receipt does not hold, so a refusal under
   `write.refused_property` is taken as the receipt records it, at its
   place in the order: a check that comes before it and fails gives its own
   refusal instead. The first check that fails gives the refusal, and a
   refused run has no verdict.
4. For a run that was not refused, for each entry in order, it makes the
   [checks of the entry](#checks); for each of its cold boots,
   [what the cold boot shows](#how-a-cold-boot-is-read), from its console
   output and the `send` events among its events, its checks, with the time
   at which [the supply](#the-supply) was last confirmed off before it, and
   its verdict; then the [verdicts](#verdicts) of the entry and of the run.

It fails, naming the place in the receipt, when a recorded text cannot be
read, when an index does not describe its bytes, when a cold boot follows
one of its entry that did not pass, and when an entry that is not
`"NOT RUN"` follows one that is `"BENCH FAULT"`. Otherwise it gives the
receipt with its evidence, refusal, observations, checks and verdicts made
again and everything else as recorded. `kyto-bench run` makes the checks and
verdicts of a receipt with the same functions, so a receipt that the tool
wrote is given back unchanged; one that is not was not made by the rules of
this version from what it records. In Rust, with the library as a
dependency:

```rust
use kyto_bench_core::receipt::Receipt;
use kyto_bench_core::rejudge::rejudge;

fn rederives_to_itself(path: &str) -> Result<bool, Box<dyn std::error::Error>> {
    let receipt = Receipt::parse(&std::fs::read(path)?)?;
    Ok(rejudge(&receipt)? == receipt)
}
```

For example, take the cold boot of the receipt in
[entries and cold boots](#entries-and-cold-boots), with its plan entry: the
marker `ready`, `end = { marker = "ready" }`, `boot_timeout_ms = 60000`, the
step `{ after = "ready", send = "?\r", expect = '^STATS seq=1', timeout_ms = 1000 }`
and the payload `config.txt`, `bcm2712-rpi-5-b.dtb` and
`overlays/bcm2712d0.dtbo`, the files that the D0 stepping of the board of
the [example configuration](#instance-configurations) needs. The run powered
the board off at 0 s and read 0 µV at 0.1 s, and the board is served the
generation that holds the payload, whose copies all have the digests of the
plan. Re-deriving gives:

- no refusal: every source and staged digest is that of the plan, no file is
  a write trigger, and the payload has the files of the variant;
- the checks of the entry: `power.off_unconfirmed` on `start` passes, since
  0 µV is at most 500000 µV and one reading in a row confirms the off within
  3000 ms, and `payload.served_digest` passes for each of the three files;
- the observations of the cold boot as its record shows them, and these
  checks, each passing: `console.not_ready`, since the console was ready at
  5.1 s; `power.on_unconfirmed`, since 5100000 µV at 5.2 s confirms the power
  on at 5.1 s; `power.off_interval`, since the console was ready and the
  supply switched on 5000 ms after the off was confirmed at 0.1 s;
  `power.off_unconfirmed`, since 0 µV at 7.8 s confirms the power off at
  7.7 s; `power.order`, since the console ready, the power on, the reading,
  the send, the end, the power off, the reading and the console closed come
  in this order, at times and after byte counts that never decrease;
  `console.before_power_on`, since the first chunk came at 6.1 s, after the
  power on at 5.1 s;
  `boot.network` and `boot.fallback` on `board.network_boot`, since line 0
  is the only boot mode line and is of the network mode; `boot.end` on
  `ready`, whose line 41 came at 7.6 s, within 60000 ms of the power on;
  `console.byte_limit`, since the cold boot ended at its end condition;
  `step.response` on `0`, since line 41 armed the step, event 3 sent it at
  7.6 s and the response, line 48, was complete at 7.7 s, within 1000 ms;
  and `tftp.server`, `tftp.prefix`, `tftp.unplanned_file` and
  `identity.disagree`, since no line names a server, reads a file or gives
  an identity value;
- the verdicts: the cold boot is `"PASS"`, the entry, which ran its one cold
  boot, `"PASS"`, and the run `"PASS"`.

## Version 2

This section describes version 2 of the six formats, which adds what a bench
needs to press keys, look at the board's display, choose how a board boots and
measure its supply. Everything that this page says of version 1 holds for
version 2 too, unless this section says otherwise. Version 2 takes no key of
version 1 away and changes the meaning of none.

The tool runs documents of version 2 on simulated devices of every role. It
has no driver yet for a real device of the roles `input`, `capture`,
`boot_control` and `usb_loader`, for a real instrument, for measuring the
supply with the real device of `power_confirmation`, or for finding a real
device by its `bind`: an instance configuration of real devices with one of
these is an input error. The simulated board of the command takes every key,
shows a black display, takes a payload over USB at once and draws the same
current whenever it is on; and a simulated device can have a `bind`, which
finds nothing.

### Versions together

- The tool reads versions 1 and 2 of every format and writes receipts and
  public versions of version 2 only. It checks each document against exactly
  the version that it declares: a document of version 1 with a key, or with a
  word of a closed list, that only version 2 has is refused, and so is a
  receipt of version 1 that holds a document of version 2.
- The documents of one run can differ in version. A run plan, a board
  description, an instance configuration and an identity record of version 1
  go on working as they are, together or beside documents of version 2, and
  their run writes a receipt of version 2, which records each of them in the
  version that it has. Only an instance configuration of version 1 is tied:
  it holds an identity record of version 1, and does not serve a board
  description that lists [signals](#signals-of-the-board).
- A receipt of version 1 is read, and its verdicts are
  [derived again](#re-deriving-verdicts), by the rules of version 1.
- **In TOML documents, each new table, and each new key of a table of version
  1, can be left out**, unless its description says what requires it. Leaving
  it out means what version 1 does, so a document of version 2 that uses no
  new key means what the same document of version 1 means. Inside a new table
  or a new item, a key is required unless its description says that it is
  optional or what leaving it out means.
- **In JSON documents, receipts and their public versions, every new key is
  written, always.** A value that is absent is `null` and a list without
  items is `[]`; a new key that is missing makes the receipt unreadable, as
  any missing key does.
- Every number is an integer. A float is refused, wherever it stands, but in
  the settings of a device under `[local]`, whose driver reads them.
- **Each format is fixed by itself.** A version of a format can change until a
  bench keeps the first record of a run made with a document of that version;
  any later change gives that format a new version, and no other format unless
  it copies what changed, as a receipt copies tables of the instance
  configuration. The first receipt of version 2 that a bench keeps thus fixes
  the receipt and its public version, and of the other formats only those
  whose documents of version 2 the run used. Capturing the screen of a product
  with a camera will most likely need version 3 of some: its calibration
  frames, its perspective and its exposure have no keys here.
- **Version 2 adds no rule that refuses a run.** A document that breaks a
  rule of this section, alone or together with the others, a picture that
  cannot be read or has another size or SHA-256 than the plan gives, and a
  name that nothing defines are input errors, found before anything is
  powered. A device that fails after that is a `device_error`.

Unless a key says otherwise, a new key that ends in `_ms` is 1 ms to one hour,
and one that ends in `_ns`, `_error_micro` or `_error_ppm` is 0 or more; `x`
and `y` are 0 or more, and a width, a height or a number of columns or rows is
1 to 65535; and the names of signals, boot methods, meters, pictures, regions
and labels are [names](#common-rules), distinct in their list.

### Capability names

A bench has capabilities, and an entry of a run plan needs some. Neither is
declared: both follow from other keys, as the table says. An entry that needs
a capability that the bench lacks is an input error. Whoever sorts entries by
the bench that they need can use the same names. This is version 1 of the
list. A later version adds names; no version takes a name away or changes
what one means, and a new version of the list is no new version of a format.

| Name | What a bench with it can do | A bench has it when | An entry needs it when |
| --- | --- | --- | --- |
| `power_cycle` | Switch the board's supply off and on, and confirm each with readings of a device of its own | always | always |
| `serial_console` | Record the board's serial console and send bytes to it | always | always |
| `network_boot` | Serve the board a payload over TFTP | the board description has a boot method with the delivery `"tftp"` whose signals can all have the levels that it names | its boot method delivers over TFTP |
| `usb_boot` | Hand a payload to a board that waits for one over USB | it has the role `usb_loader`, and the board description has a boot method with the delivery `"usb"` whose signals can all have the levels that it names | its boot method delivers over USB |
| `key_input` | Press and release keys on the board as a USB keyboard, and tell whether and when the board took each report | it has the role `input` | it has an `inject` step |
| `display_capture` | Capture the frames that the board shows on its display output | it has the role `capture` | it has an `expect_region` step |
| `display_exact` | Capture them so that every pixel is bit for bit the one that the board sent | `lossless` of `[capture]` is `true` | such a step has the method `"exact"` |
| `display_rgb` | Capture them as red, green and blue | `format` of `[capture]` is `"rgb24"` or `"rgb32"` | such a step has the method `"tolerance"` |
| `display_latency` | Bound the time from when the board took a key until it sent a frame | `[capture]` has the four latency keys | such a step has `max_latency_ns` |
| `supply_measurement` | Measure the board's supply over a stretch of a cold boot | `[[meters]]` has an item | it has `measure` |

A signal can have a level when the tool sets it or when the hand set it to
that level. Whether a bench gives a signal the level that an entry needs
beyond that is no capability; its [`board_state`](#levels-of-the-signals)
says so. Neither is the size of the captured frame, the name of a meter, or
which keys an injector can press. A receipt has the `latency` of a step only
on a bench with `display_latency`, also when no `max_latency_ns` makes the
entry need it: whoever wants those times asks for that name as well.

### Board descriptions of version 2

A compute module on a carrier is one type of board, with one description that
covers both; the same module on another type of carrier is another type of
board. The description of the Raspberry Pi 5 needs none of the new keys and
stays a document of version 1. A description of version 2 can have these keys
besides those of version 1:

| Key | Content |
| --- | --- |
| `[[signals]]` | The [signals of the board](#signals-of-the-board) that a bench sets or ties |
| `[[boot_methods]]` | The [ways in which the board boots](#boot-methods) |
| `set_signals` in `cold_boot.order` | A fifth step, once and anywhere before `power_on`: give every signal that the tool sets the level that the entry needs, in the order of `[[signals]]` |
| `[identity.<field>]` for the [new identity fields](#identity-records-of-version-2) | The ways of reading them, as for the ten fields. A description lists a field with a way of reading each of its parts, or leaves it out |
| `from = "record"` in an identity read | A new way, with `how`, a line of text: from a file that the bench keeps about the board, as `how` says. It reads text and number fields |

#### Signals of the board

`[[signals]]` lists signals of the board that change how it starts or what it
can do, each with `name`; `low` and `high`, a line of text each that says
what the pin does at that level, and no more than an official document
supports; `required`, optional, `"low"` or `"high"`, the level that every run
needs unless its entry states another; and optional `sources`. The four
signals of the Compute Module 5 IO Board, with sources left out:

```toml
[[signals]]
name = "nrpiboot"
low = "the module waits for a boot over USB"
high = "the module boots in the order that its EEPROM sets"

[[signals]]
name = "eeprom_nwp"
low = "the write-protect pin of the boot EEPROM is active; writes are refused only when its status register is set for it too"
high = "the write-protect pin of the boot EEPROM is not active"
required = "low"

[[signals]]
name = "wl_ndisable"
low = "Wi-Fi is off"
high = "Wi-Fi is on"
required = "low"

[[signals]]
name = "bt_ndisable"
low = "Bluetooth is off"
high = "Bluetooth is on"
required = "low"
```

The level that an entry needs of a signal is the one that its boot method
gives, else the one in its `board_state`, else `required`. A signal that one
boot method names is named by all of them, and an entry whose `board_state`
contradicts its boot method is an input error. A signal that the hand set and
for which none of the three says anything can have either level; one that the
tool sets needs a level for every entry, and a plan without one is an input
error. So a bench on which wireless is on runs only entries that say so.

#### Boot methods

`[[boot_methods]]` lists the ways in which a payload reaches the board, each
with these keys:

| Key | Required | Content |
| --- | --- | --- |
| `name` | yes | A name, which run plans give |
| `delivery` | yes | `"tftp"`, the board reads the payload from the TFTP server, or `"usb"`, the bench hands it over USB to a board that waits for it |
| `marker` | yes | The marker of the description whose line shows that the firmware takes this way |
| `mode` | no | The value of `mode` in the boot mode line, when the firmware prints one for this way; each example of the marker is then a boot mode line of this mode |
| `signals` | no | The levels that this way needs, such as `{ nrpiboot = "low" }` |
| `release` | no | Signals of `signals` that are set to their other level once the payload has been handed over, such as `["nrpiboot"]`: a signal held for the boot can mean something else to a running system. Only with the delivery `"usb"` and for a signal that the tool sets; one that the hand set stays as it is |
| `sources` | no | As elsewhere |

One of them is named `network`, with the delivery `"tftp"` and the mode and
the marker that `[boot_mode]` gives for a network boot. A description without
the table has that one way.

`boot.network` and `boot.fallback` judge a cold boot by the way that its
entry names. For a way with a `mode`, they judge as in version 1, by that
mode. For a way without one, `boot.network` fails when no line of its marker
appeared, and `boot.fallback` when a boot mode line follows the first line of
that marker. The subject of both is `board.` and the marker.

The payload of a way with the delivery `"usb"` is checked, staged and served
as any other, and the loader hands over the served generation, so
`payload.served_digest` means what it does for TFTP. `payload.variant_missing`
applies to the delivery `"tftp"` only, since a payload handed over USB can
hold its device tree inside an image. `observations.tftp` and `boot_files` are
read as in version 1, and are empty unless the firmware fell back to a network
boot; their checks stay. A way of booting writes nothing by itself: a payload
that lets the board write is caught by its files, as [write
triggers](#write-triggers-and-refused-properties) describe.

### Identity records of version 2

A record of version 2 has the ten fields of version 1 and, of these new ones,
exactly those that its board description lists. A record of version 1 serves
a description that lists none.

| Field | Value |
| --- | --- |
| `module.part` | The order number of the compute module as its label gives it, which stands for its memory, its eMMC and its wireless |
| `carrier.name`, `carrier.revision` | The board that the module sits on, and the revision printed on it. A module on another carrier is another board under test |
| `core.revision` | The revision of the kyto core circuits on the carrier, or `"none"` on a carrier without them |
| `antenna` | `"module"`, the antenna on the module; `"external"`, one on its connector; or `"none"`, for a module without wireless. Which one the board uses is a setting of its `config.txt`, a payload file |
| `storage.emmc`, `storage.sd` | `"present"` or `"absent"`: whether the module has eMMC, and whether a card is in the slot |
| `eeprom_config.hmac_sha256` | The HMAC-SHA-256, 64 lowercase hexadecimal digits, of the text of the board's EEPROM configuration, as the EEPROM holds it with its comments and empty lines, in UTF-8 with an LF at the end of each line. The key is the 16 bytes that the salt of the instance configuration encodes, since a plain digest of so few settings could be guessed |

Each of these values can also be `"unknown"`. All of them are text fields, so
variants, bounds and the ways of reading a text field can name them; for
`antenna`, `storage` and `eeprom_config.hmac_sha256`, each of these gives one
of the words or a digest as above, so `firmware_log` and `firmware_version` do
not read them. A variant or a bound names a new field only when its
description lists it. In a receipt, `fields` lists the new fields after the ten, in
the order of this table.

For a compute module on a carrier, the ten fields of version 1 describe the
module, except `boot_files`, which names the device tree of that module on
that carrier: `pcb_version` is the revision of the module's PCB, and the
versions of its EEPROM and its manufacture are in the fields that version 1
has for them. The levels of the board's signals, such as the write protection
of its EEPROM, are no part of its identity: a jumper changes them, so the
instance configuration [gives them](#levels-of-the-signals). A serial number
is never recorded.

### Instance configurations of version 2

| Key or table | Content |
| --- | --- |
| `[devices] input`, `capture`, `boot_control`, `usb_loader` | Four new roles, each optional: the injector that presses keys as a USB keyboard; the device that captures the board's display; the device that sets signals of the board; and the program that hands a payload over USB |
| `firmware` in a device of `[devices]` | Optional, `{ version, sha256 }`: the version of the device's own firmware, or of the program, as a line of text, and, when it is known, the SHA-256 of its image. For a `usb_loader` built from source, `version` names the public repository and the full commit |
| `[[devices.meters]]` | The instruments that only [measure the supply](#meters) |
| `inventory_sha256` in `[devices]` | Optional: the SHA-256 of the list of its hardware, the board under test included, that the bench keeps. Receipts and their public versions show it, so the list has a line with 128 random bits, as a configuration has its salt, or holds nothing that could be guessed and tried |
| `[[meters]]` | The [ways in which the bench measures its supply](#meters) |
| `[[board_state]]` | The [levels of the signals](#levels-of-the-signals); required for a board description with signals |
| `[capture]` | What the capture device [delivers](#capture-and-input-parameters); required with the role `capture`, refused without it |
| `[input]` | The [times of the injector](#capture-and-input-parameters); required with the role `input`, refused without it |
| `[local.input]`, `[local.capture]`, `[local.boot_control]`, `[local.usb_loader]`, `[local.meters.<name>]` | This machine's settings of the new devices, as for the four roles, each only for a device that `[devices]` has; `<name>` is that of an instrument, whose [values to hide](#values-to-hide) have the rules `instance.local.meters.<name>.<key>` |
| `bind` in a table of `[local]` | Which [device of the host](#binding-devices) it is |

The bench hardware revision is computed as before, over the whole `[devices]`
table, so a new device, another firmware or another inventory gives a new one.
A receipt and its public version show the kind, the model and the firmware of
every device as they are written: they hold no serial number, address, path or
name of a machine, and a [value to hide](#values-to-hide) that stands in
`[devices]` or `[[meters]]` is an input error, as in a run plan. So do they
show the digests of the records that a configuration names, such as
`check_record_sha256`: a record that holds a value of the bench has a line
with 128 random bits too. A driver whose device can tell its firmware checks
it, and another version than the one given is a failure of the device.

#### Meters

`[[devices.meters]]` lists instruments, each with `name`, other than
`power_confirmation`, `kind` and `model`, as for a role, and optional
`firmware`. `[[meters]]` lists the ways in which the bench uses them and the
device of `power_confirmation`:

| Key | Content |
| --- | --- |
| `name` | A name, which run plans give |
| `device` | `"power_confirmation"`, or the name of an instrument of `[[devices.meters]]` |
| `at` | A line of text: where in the supply it measures |
| `voltage_range_micro`, `current_range_micro` | One or both, for each quantity that it measures: the magnitude, at least 1, from which on a reading counts as saturated, no more than the largest that the meter gives in either direction at the setting used |
| `averaging_ns` | Optional: the time over which the meter averages each value of a sample |
| `voltage_error_micro` with `voltage_error_ppm`, `current_error_micro` with `current_error_ppm` | Optional, in pairs: the largest error of a reading is the first plus that many millionths of the reading. Only of a quantity that it measures |
| `check_record_sha256` | Optional: the SHA-256 of the record in which the meter was compared with another one |

Several items can name one device, as when it measures a running board and
one that is shut down, each at its own range. The device of
`power_confirmation` goes on confirming the supply by `[confirmation]` alone:
what it reads for a measurement is no `reading` event and confirms nothing,
and an instrument never confirms.

#### Levels of the signals

`[[board_state]]` has one item for each signal of the board description and
no other, `{ signal, set_by, stated }`. With `set_by = "hand"`, a jumper, a
wire or nothing at all sets the signal, and `stated`, `"low"` or `"high"`, is
what whoever wired the bench says of it: a statement, which no device reads
back. With `set_by = "tool"`, the device of the role `boot_control` sets it
in each cold boot, and `stated` is left out; that needs the role and a board
description whose order has `set_signals`. When the hand sets every signal,
the role can be left out, and the step does nothing. A plan whose entry needs
another level of a signal than the hand gave it is an input error.

#### Capture and input parameters

`[capture]` has these keys:

| Key | Content |
| --- | --- |
| `format` | `"rgb24"`, `"rgb32"`, `"yuy2"` or `"uyvy"`, the pixels that the device gives |
| `width`, `height`, `frame_period_ns` | The size of a frame in pixels, `width` an even number with `"yuy2"` and `"uyvy"`, and the time from one frame to the next, as the device states it and not as the frames arrive, rounded down to a nanosecond, at least 1 |
| `ready_timeout_ms` | How long the device may take to be ready and, when it cannot tell whether it has a signal, how long it may give no picture, which is many times `frame_period_ns`. When such a device stops for less than this after a picture of its own, nothing tells it from a board that sent no signal |
| `lossless`, `lossless_record_sha256` | Whether every pixel is bit for bit the one that the board sent, and the SHA-256 of the receipt or other record that shows it. `lossless` is `true` only with that digest and with `"rgb24"` or `"rgb32"`, and `false` when left out; the digest stands only beside `lossless = true`. A run shows it with `"tolerance"` steps whose two limits are 0, on regions that together cover a known frame |
| `no_signal` | A list of `{ x, y, width, height, sha256 }`, empty when left out: regions, each inside the frame, of the pictures that the device shows by itself while it has no signal, each a part that is bit for bit the same in every such picture. A device that cannot tell whether it has a signal needs at least one, and has failed without. A frame in which one of them has these [bytes](#comparing-a-region) counts as a lost signal, not as a frame of the board |
| `latency_min_ns`, `latency_max_ns`, `latency_samples`, `latency_record_sha256` | The bounds of the time from when the board sends a frame until that frame arrives on the host, their errors included, the first at most the second; the number of samples behind them, at least 1; and the SHA-256 of the record that measured them. All four or none; without them, no latency is worked out |

A device that states another format, size or frame period than `[capture]`
gives, when it is opened or later, or that states that it is lossy when
`lossless` is `true`, has failed. What a receipt records of `[capture]` is
thus what the device delivered. A device that cannot tell whether it has a
signal always gives pictures, those of the board or its own; when none came
for `ready_timeout_ms`, it has failed too.

`[input]` has `poll_interval_ns`, at least 1, the time between two polls of
the keyboard by the board; `taken_error_ns`, the most by which the time at
which a report is said to have been taken is late; and `link_timeout_ms`, the
longest wait for the injector to say that it has connected its keyboard to
the board or disconnected it.

#### Binding devices

`bind`, in the table of any device under `[local]`, is `{ by, value }`: `by`
is `"usb_serial"`, the serial number of the USB device, or `"usb_port"`, the
place where it is plugged in, and `value`, a line of text of 8 to 128
characters, is that number as the device gives it, or that place, on macOS the
location ID of the device as 8 lowercase hexadecimal digits. A device whose
serial number is shorter, is no line of text or is that of others of its kind
is bound by its place.
`value` is a [value to hide](#values-to-hide); `by`, a word of this format,
is not.

- `bind` is a key of this format, which every driver takes beside its own. A
  driver whose settings name a port opens it only when that port belongs to
  the bound device. No driver of a real device takes it yet: a configuration
  that gives one is refused as an input error before anything is powered.
- A device without `bind` is found as in version 1, so a driver that finds
  more than one of its kind opens none.
- Two tables have the same `bind` only when another setting tells their
  devices apart, such as the two relays of one module, one for `power` and
  one for `boot_control`, or the addresses of two instruments on one bridge.
- Before its first power command, a run looks for the bound devices of the
  four roles of version 1 and of the role `input`, whose keyboard it
  disconnects before every power off, and for those of the other roles that
  its plan uses. When one is not in its place, the run sends no power command
  and is a bench fault: `start.events` holds a `device_error` for each that is
  missing, and no entry has a cold boot. Nothing then confirms that the supply
  is off, which the check `power.off_unconfirmed` of the first entry says too.
  An instrument that is missing stops nothing: each measurement with it has a
  `failure` and no sample, since no measurement decides a verdict. Any other
  device can be away on another bench.
- `power-off` looks for the bound device of `input`, which it tells to
  disconnect, then for that of `power` before it sends the command and for
  that of `power_confirmation` before it takes a reading, and for no other; it
  sends nothing to another device. An `input` device that is missing, or that
  does not say in time that it disconnected, does not keep it from switching
  the supply off, and it then exits with 3. `publish` looks for that of
  `power_confirmation`.

### Run plans of version 2

A plan can have `[[pictures]]`, and an entry these keys:

| Key | Left out | Content |
| --- | --- | --- |
| `boot_method` | `"network"` | A [boot method](#boot-methods) of the board description |
| `board_state` | No statement | The levels that the entry needs of [signals](#signals-of-the-board), such as `{ wl_ndisable = "high" }` |
| `regions` | None | Parts of the display, each `{ name, x, y, width, height }` in pixels of the captured frame, from its top left corner. Only an entry with an `expect_region` step has them. One that is not wholly inside the frame of the instance configuration is an input error |
| `steps` | As in version 1 | [Three kinds of steps](#steps-of-version-2), up to 1000 of them. `sends = false` still stands for an entry without any step, of whichever kind. Every other list keeps its limit |
| `after_failed_step` | `"end"` | `"end"`, a step that failed ends the cold boot, or `"continue"`, the next step follows. The cold boot does not pass either way and is the last of its entry, as in version 1, so a plan that wants its samples from several cold boots gives each an entry of its own |
| `system_log` | None | How the system under test [prints the record](#the-record-of-the-system-under-test) that it keeps of itself |
| `measure` | None | [Stretches of the supply](#measuring-the-supply) to measure |

`[[pictures]]` lists the pictures that regions are compared with: `name`;
`file`, a payload name below the payload root; `sha256`; and `width` and
`height`. A picture has at most 262144 pixels, and those of a plan at most
16 MiB in all. The file holds the pixels alone, row by row from the top left,
3 bytes for each: red, green and blue. A picture is no part of a payload, and
the receipt records it whole, so it must hold no value of a bench.

The 1000 line patterns of a plan are counted as they are written: the `line`
of its markers, `forbid` and `values`, and the `expect` and the `trace` of its
steps.

#### Steps of version 2

A step is of the kind whose key it has: `send`, `inject` or `expect_region`.
Steps still run one after the other. In version 2, any step can have `after`,
a marker, and `wait_ms`, 0 to one hour and 0 when left out, and any but the
first can be without `after`.

```toml
regions = [{ name = "input", x = 40, y = 980, width = 400, height = 48 }]
steps = [
  { after = "ready", inject = "press", usage = 0x1E, label = "one", taken_within_ms = 100 },
  { expect_region = "input", method = "exact", sha256 = "0f3a...", timeout_ms = 1000 },
  { inject = "release", usage = 0x1E, taken_within_ms = 100 },
]
```

A step starts once the step before it is done, `wait_ms` have passed since
then, and the line of its `after` has been read; on the first step, `wait_ms`
counts from that line. The line is the first one of the marker

- as in version 1, on the first step and on one that follows a `send` step
  with a response;
- on any other, that starts after the last byte received before the previous
  step sent its bytes or its first report. When the previous step is an
  `expect_region` step, that is the last byte received before the previous step
  began to wait or, when all the steps from the one that pressed its key up to
  it are `inject` steps, before the report of that key was sent. So a line that
  the board prints before the word that it took the key reaches the host counts.

A step is done at a time that the receipt holds: a `send` step at the time of
its response line, an `inject` step when its last report was taken, and an
`expect_region` step when the frame that matched arrived, or as soon as it
starts when that was earlier. A step that failed under `"continue"` is done
when it started if it failed at once; like one that passed if it has a match;
and else when the time that it had was over, which for a `"hold"` is that of
its release, unless the board took that report before.
`end = { marker = "<marker>" }` ends a cold boot once the marker has appeared,
every step is done and the last copy of the
[record](#the-record-of-the-system-under-test) is complete.

A receipt can hold an event of a step that came before the step could start,
though no run makes one. A `send` then counts as not sent, as in version 1,
and an `inject` or `expect_region` step does not pass.

**`send`** is the step of version 1, `{ after, send, expect, timeout_ms }`. A
line that is complete only after its `timeout_ms` is not its response, also
when the cold boot goes on.

**`inject`** presses or releases keys: `"press"`, `"release"`, `"hold"`,
which presses a key and releases it `hold_ms` after the press was sent, or
`"release_all"`. It has

- `usage`, the usage of the key, and `page`, its usage page, 1 to 65535 each
  and the keyboard page `0x07` when left out; `"release_all"` has neither. A
  page or a usage that the injector cannot send is an input error;
- `taken_within_ms`, the longest wait for the board to take a report, at most
  `hold_ms` for a `"hold"`; the boot timeout ends it too. A report that is not
  taken in time fails the step. When that is the press of a `"hold"` and the
  cold boot goes on, its release is sent all the same, `hold_ms` after the
  press, so that the key does not stay held;
- `label`, optional, a name for the step other than `none`, distinct in the
  entry, that says what it is for, such as `cancel`;
- `trace`, optional, a line pattern with the group `value`, the number under
  which the system under test traced this key. The step takes the first line
  that matches, starts after the bytes received before its first report was
  sent, and starts within those received before the first report of the next
  step with `trace` was sent. The run does not wait for the line, and a step
  without one does not fail. A pattern should match the lines of its own key
  only, so that a late line is not taken for that of the next key.

A press of a key that is held, also by `"hold"`, a release of one that is not,
and more than six keys held besides modifiers, the usages 0xE0 to 0xE7 of the
keyboard page, are input errors. An injector never repeats a key: repeating is
the work of the software under test, and a plan shows it by holding a key for
some time. A modifier is a key like any other, by its usage. Keys that are
still held when a cold boot ends are released as the keyboard is disconnected,
which its `detach` event shows; no `inject` event records it.

The keyboard stays connected until the cold boot ends, and no step disconnects
it earlier. The pins of a Compute Module 5 that is off must have
[no external voltage](../safety.md#6-pins-of-a-module-that-is-off), also while
its 5 V supply is still on, so in an entry with `inject` steps the board must
not shut itself down. The run does not check this. A plan that needs such a
shutdown needs a change of this format first.

**`expect_region`** names a region and waits until it shows what the step
expects. It has `method` and its keys, as
[comparing a region](#comparing-a-region) describes, and

- `timeout_ms`, counted from when the step starts. A step without a key looks
  at no earlier frame, so a time shorter than two `frame_period_ns` can end
  between two frames, and the step fails though the display shows the picture.
  A device that stalls once it gave a frame shows it only by ten frame periods
  without one, so a step needs that much more time than its picture takes;
- `since`, optional: the label of an earlier `inject` step that presses a key,
  or `"none"`, which gives the step no key. When left out, the key is that of
  the last step before it that presses one, if there is one. The key of a
  `"hold"` is its press;
- `max_latency_ns`, optional, the longest time from the taking of that key to
  the picture. It is an input error without a key and on a bench without
  `display_latency`. The step meets it only when `max_ns` of
  its [`latency`](#steps-in-a-receipt) does, so that a pass shows the bound.
  A step that misses only this limit is done all the same, and the cold boot
  goes on and does not pass.

The **baseline** of a step with a key is the last frame that had arrived when
that key was sent. The step looks at the baseline and then at every frame
until the first that matches, also at those that arrive while the steps in
between run. When the region matches in the baseline already, it cannot show
what the key did, and the step fails at once. So does a step with a key before
which no frame arrived: it has no baseline to tell what the key did from what
was there. Neither step has a look after its baseline or a match. When the
signal was lost between the last frame that did not match and the first that
did, a step with a key fails too, since the picture may have come in between,
even before the key.

Frames can also be missing between those two while the signal stayed locked,
as their numbers show. The capture device or the host lost them, not the
board. When `min_ns` of the step's [`latency`](#steps-in-a-receipt) is 0 or
more, the step is judged like any other: the last frame that did not match
left the board after the board took the key, so the picture did too, and the
missing frames only make the range of the latency wider. When that alone can
be why `max_ns` is above the step's `max_latency_ns`, since `min_ns` is not,
nothing tells whether the picture came in time, and that is a fault of the
bench. When `min_ns` is negative, or the step has no `latency`, nothing tells
whether the picture came before the key. That is a fault of the bench too, and
the cold boot goes on or ends as after a step that failed. Missing frames are
no fault when the picture is known to have left the board before it took the
key, which is a failure with or without them: `max_ns` is negative, or without
a `latency` the frame arrived too early, as [below](#steps-in-a-receipt). They
are no fault either when the board did not take the key: `step.taken` judges
that. And missing frames change nothing for a step without a match, though one
of them could have been it: a plan waits for a picture that stays, which the
next frames show too, not for one that comes and goes.

Without a key, a step has no baseline and looks at the frames that arrive once
it has started, and missing frames change nothing for it. No step looks at a
frame that arrives after its `timeout_ms` is over, also when the cold boot goes
on, after the [boot timeout](#checks) or after the `end` event: such a frame is
not its match. A frame that never came is told apart from one that did not
match, and both from a key that the board did not take.

#### Comparing a region

| `method` | Further keys | The region matches when |
| --- | --- | --- |
| `"exact"` | `sha256` | the SHA-256 of its bytes is this one. Only on a bench with `display_exact` |
| `"pattern"` | `columns`, `rows`, `cells` | it shows this pattern of dark and light cells. The region is cut into `columns` by `rows` equal cells: `columns` divides its width and `rows` its height, and there are at most 1024 cells. `cells` gives one digit for each, row by row: `0` for dark and `1` for light |
| `"tolerance"` | `picture`, `max_channel_difference`, 0 to 255, and `max_outliers_ppm`, 0 to 1000000 | its outliers, the pixels that differ from the picture by more than `max_channel_difference` in red, green or blue, times 1000000 are at most `max_outliers_ppm` times the number of its pixels. The picture has the size of the region. Only on a bench with `display_rgb` |

The bytes of a region are those of its pixels, row by row from the top left:
red, green and blue in `"rgb24"` and `"rgb32"`, and the Y byte alone in
`"yuy2"` and `"uyvy"`. The last two formats serve `"pattern"` only; with
them, the other two methods are input errors.

The brightness of a pixel is `(77 * red + 150 * green + 29 * blue) / 256`,
rounded down, or its Y byte. That of a cell is the mean, rounded down, over
its middle: a quarter of its width, rounded down, is left out on the left and
on the right, and a quarter of its height, rounded down, at the top and at
the bottom. A cell of at most 85 is dark and one of at least 170 light; one in
between is unreadable and matches neither. The limits of a comparison stand
in the plan, whose digest is fixed before the run, so none can be moved
afterwards.

#### The record of the system under test

A system under test can keep a record of its own, such as the times at which
it handled each key, and print it on the console when it is asked to.
`system_log`, only in an entry with `inject` steps, says how to get it:

| Key | Content |
| --- | --- |
| `send` | The text that asks for it, as in a `send` step |
| `from`, `to` | The markers of its first and its last line |
| `timeout_ms` | The longest wait for the last line |
| `every_presses` | 20 when left out, 1 to 1000: after so many steps that press a key, a modifier or not and taken or not, the run asks once the steps so far leave no key held, whether or not their reports were taken, and before the next step starts. After a `"hold"`, the run therefore asks before the `expect_region` step that looks for what the key shows, and the board may print while it draws. A plan that measures latencies presses, waits for the picture and only then releases |

A run asks once more after the last step when keys were pressed since, whether
or not one is still held. The first line is the first complete one of `from`
that starts after the bytes received before it asked, and the last line the
first complete one of `to` after that. When the last line does not come in
time, the cold boot ends and fails. The text is no step: `before_first_send`
counts `send` steps only. The lines themselves are in the console output that
the receipt holds anyway; the receipt adds where each copy starts and ends.

#### Measuring the supply

`measure` is a list of `{ meter, from, to, period_ms, max_lost }`: the name of
an item of `[[meters]]`; optional markers that bound the stretch; the time
between samples, 10 ms to one minute; and the most samples that may be missing,
0 when left out. A measurement never decides a verdict: an entry with one that
failed, or without any, can pass. A device that serves two stretches at once,
or that confirms the supply during one, may not get to every sample; a period
in which it took none is lost. The run reads the console once readings
confirmed the power on, so a stretch whose first marker came before then has
lost the periods until then. One that starts at the power on has lost those
that ended before the power switch returned from its command, which is 150 ms
with `lcus-1`: give it a longer period or a `max_lost`. What a failure costs is
its numbers, as [the receipt](#measurements-in-a-receipt) says.

### Receipts of version 2

A receipt of version 2 has every key of version 1 and these, always. Where
the first column gives no place, they come after the keys of version 1 of
their object, in the order of this table; the keys inside a new object are in
the order in which this section writes them.

| Where | Key | Content |
| --- | --- | --- |
| The receipt, after `bench` | `series` | `null`, or, for a run that is [one part of a longer one](#parts-of-a-series), `{ id, index, count, previous_sha256, unrecorded }` |
| `bench` | `capabilities` | `{ version, names }`: the version of the [list](#capability-names) and the capabilities of the bench, in the order of the list |
| `bench` | `inventory_sha256` | That of the instance configuration, or `null` |
| `bench` | `devices` | The [devices](#devices-in-a-receipt) of the bench |
| `inputs`, after `instance` | `pictures` | Each picture that the plan lists, as `{ name, sha256, width, height, pixels_base64 }`, or `[]` |
| `inputs.instance`, before `sha256` | `format_version` | The version of the instance configuration, `1` or `2` |
| `inputs.instance.parameters` | `board_state`, `meters`, `capture`, `input` | These tables of the instance configuration, with `null` for each key left out, `lossless` and `no_signal` among them; `[]` for the first two and `null` for the last two when it has none |
| A cold boot, after `index` | `boot_method` | The name of the boot method |
| A cold boot, after `serial` | `display` | What the capture device [showed](#the-display-in-a-receipt), or `null` for an entry without `expect_region` steps |
| A cold boot, after `display` | `measurements` | The [measurements](#measurements-in-a-receipt), or `[]` for an entry without `measure` |
| `observations`, each step | `inject_events`, `trace`, `region` | What an [`inject` or an `expect_region` step](#steps-in-a-receipt) showed |
| `observations` | `system_logs` | `null` for an entry without `system_log`; else each time that the run asked, as `{ request_event, from_line, to_line }`: the index of its `log_request` event, and the offsets of the first and the last line, each `null` when that line did not come |

`inputs.instance.parameters.identity` has the fields that the record has, so
a record without new fields looks as it does in version 1.

#### Parts of a series

The parts of a series are runs of one run plan. `id` is a name; `index`, the
number of this part, from 0; `count`, how many parts the whole is to have, or
`null`, so that a chain that stops early shows; `previous_sha256`, the SHA-256
of the receipt of the part before, `null` exactly for part 0; and
`unrecorded`, how many runs were started as this part and left no receipt
before this one, since a run that was stopped leaves nothing that a later one
could find. No document holds these values: they come from the options of
`run`, which reads the receipt of the part before and takes its digest, its
`id` and its `count` from it, and as `index` the one after its own. A part
whose verdict is `"BENCH FAULT"`, or that a check of its payload refused, is a
part like any other.

| Option of `run` | What it does |
| --- | --- |
| `--series <id>` | Makes the run part 0 of the series `id` |
| `--count <n>` | With `--series`: how many parts the whole is to have, 1 or more; `null` when left out |
| `--after <receipt>` | Makes the run the part after the one whose receipt this file is. That receipt has a `series`, its run plan is the same file as that of this run, byte for byte, and it is not the last part of its `count` |
| `--unrecorded <n>` | With either of the two: how many runs were started as this part and left no receipt; 0 when left out |

#### Devices in a receipt

`bench.devices` lists the devices of the roles that the configuration has, in
the order `power`, `power_confirmation`, `console`, `delivery`, `input`,
`capture`, `boot_control`, `usb_loader`, and then the instruments of
`[[devices.meters]]`, each as
`{ role, name, kind, model, firmware, bound_by }`: `role` is `"meter"` for an
instrument and `name` its name, `null` for a role; `firmware` is
`{ version, sha256 }` or `null`; and `bound_by` is `"usb_serial"`,
`"usb_port"`, or `null` for a device without `bind`. A bound device that the
plan uses was found, unless `start.events` or, for an instrument, the
`failure` of its measurements says otherwise. No serial number or place is
recorded. `bench.simulated` counts every one of these devices.

#### New events

| `event` | Keys | What happened |
| --- | --- | --- |
| `set_signal` | `signal`, `level` | The device of the role `boot_control` reported that it sent the command that sets the signal to this level. No device reads the level back: that the board took it shows in the way it boots |
| `capture_ready` | none | The capture device is open. It need not have a signal yet, since a board that is off sends none |
| `display_signal` | `state`: `"locked"`, `"lost"` or `"unknown"` | The state of the signal from the board, once after `capture_ready` and then at each change. A device that cannot tell gives `"unknown"` until its first picture, then `"lost"` from a picture of `no_signal` on and `"locked"` from the next frame that is none |
| `delivery_ready` | none | The run asked whether the TFTP server answers, and it does. A server that does not is a `device_error` of the role `delivery`. Either is among the events of the cold boot: before its power on or, when the run asks once more, after its power off. A run asks only for a boot method that delivers over TFTP, and without either it did not ask |
| `usb_load` | `result`: `"complete"` or `"no_board"` | The loader sent every file that the board asked for by the boot timeout, or found no board that waited for one until the boot timeout, at which the cold boot ends. A loader that failed is a `device_error` of its role |
| `attach`, `detach` | `confirmed`, `starts`, `injector_ns` | The run told the injector to connect its keyboard to the board, or to disconnect it: whether the injector said within `link_timeout_ms`, and for `attach` by the boot timeout, that it did; how often it has started since it was powered; and the time on its own clock when it got the command, so that one that started again in between shows by another `starts` or, when it lost its power too, by a clock that fell behind. An injector serves the role `input` only when its own clock, with the time that a command takes to reach it, loses less than a second against that of the bench in the longest cold boot. The last two are `null` when it did not say. An injector whose link to the host broke is a `device_error` |
| `inject` | `step`, `action`, `page`, `usage`, `taken`, `taken_at_ns`, `usb`, `injector_ns` | A [report was sent](#key-reports-in-a-receipt), at `at_ns` |
| `await_region` | `step` | The `expect_region` step started; its `timeout_ms` counts from `at_ns` |
| `log_request` | `after_step`, `bytes_base64` | The text of `system_log` was sent to the console after this step, the last one that was done; its `timeout_ms` counts from `at_ns` |

The `role` of a `device_error` can be any of the eight roles; a meter has
none. Two end reasons are new. `"step_failed"` ends a cold boot whose step
failed before its time was up, such as one whose region matched in the
baseline already. `"look_limit"` ends one whose
[`display`](#the-display-in-a-receipt) is full. A report that was not taken, a
region that did not match and a record whose last line did not come in time
end it with `"step_timeout"`, or with `"boot_timeout"` when that came first.

On a bench with the role `input`, the run tells the injector to disconnect
before every power off, connected or not: also before the first one, in
`start.events`, and before one that is sent once more after a fault, as
`power-off` does too. When the injector fails or does not say so in time, the
supply is switched off all the same, also when the failure is a panic in its
driver, which is a `device_error` here. The run connects it only for an entry
with `inject` steps, once readings confirmed the supply on. It opens the
capture device only for an entry with `expect_region` steps.

When a step before the power on fails, the supply is not switched on. An
`attach` that was not confirmed ends the cold boot with `"device_error"`
before its first step.

The phases of a cold boot are now, in this order:

1. in any order among themselves, the signals set, the capture ready and the
   console ready. `power.off_interval` holds for the signals too when
   `set_signals` follows `wait_off_interval`;
2. the power on and the readings after it;
3. the injector connected; then the payload handed over USB, and the signals
   of `release` set after it to their other levels. No other `set_signal`
   event has a place after the power on;
4. the sends, the reports, the starts of `expect_region` steps and the
   requests for the record;
5. the end; the injector disconnected; the power off and the readings after
   it; the console closed.

`display_signal`, `delivery_ready` and `device_error` can come in any phase.
Events stand in the order of their times, so an `inject` event comes before
whatever happened while the run waited for its report to be taken. The
`received` of `inject`, `await_region` and `log_request` keeps the rule of
`send` events.

#### Key reports in a receipt

`action` is `"press"`, `"release"` or `"release_all"`, for which `page` and
`usage` are `null`; a step `"hold"` gives two events. `taken` is `"yes"`, when
the word that the board took the report came within `taken_within_ms`; `"no"`,
when none had come by then, or by the boot timeout when that came first; or
`"unknown"`, only when nothing tells whether that is the board's doing: the
injector failed before it said, could not tell whether the board took it, or
said what cannot be so, such as that the board took it before it was sent or
while the keyboard was not connected; or no report went out in time though the
injector is sound, because an answer that was lost or late used up its time or
the board recognized the keyboard with too little of it left. A `device_error`
of the role `input` then follows, whose `detail` says why. `taken_at_ns` is
when that word reached the host, else `null`. `usb` is how far the board had
got with the keyboard by then: `"detached"`, the injector had not connected it;
`"attached"`, it had, and the board did nothing; `"reset"`, the board reset it;
`"configured"`, the board recognized it; or `null` when that is not known. When
the injector cannot tell because the board reset the bus meanwhile, `usb` is
`"reset"` or the later state that the board has got to since, never `null`, and
the `detail` of the `device_error` says that a bus reset came: a board that
recognized the keyboard again does not show it in `usb`. `injector_ns` is the
time of the taking on the injector's own clock, or `null`. An injector that can
never tell whether a report was taken does not serve the role `input`.

A report that was not taken is a failure of the board only when the injector
had its keyboard connected, has not started again since and reported no fault
of its own; else it is a fault of the bench. It is no sample of a latency. A
report that the injector calls taken at a time outside its `taken_within_ms`
was not taken in time. One that it calls taken while its `usb` is `"detached"`
was not taken either, and is a fault of the bench, since both cannot be so.

#### The display in a receipt

`display` is `{ frames, lost, looks }`: how many frames of the board arrived,
pictures of `no_signal` not among them; how many numbers are missing between
two that arrived while the signal stayed locked; and what the steps looked
at. A receipt holds no whole frame. Each item of `looks` is a stretch of
frames in which the region of one step read the same:

| Key | Content |
| --- | --- |
| `step` | The index of the step |
| `baseline` | Whether this is the baseline of the step, a stretch of its own of one frame |
| `first`, `last` | Its first and its last frame, each `{ sequence, at_ns }`: its number, 1 higher than that of the frame before it, or higher than that when frames are missing between them, as after a stall of the device; and when it arrived on the host |
| `frames` | How many frames it has. A frame that is missing does not end a stretch; it shows here |
| `sha256` | The SHA-256 of the region's bytes in one frame of it: the last one for the last look of a step without a match, the first one elsewhere |
| `brightness` | For `"pattern"`, the brightness of each cell in that frame, two lowercase hexadecimal digits each, row by row, else `null` |
| `outliers` | For `"tolerance"`, the outliers in that frame, else `null` |
| `pixels_base64` | The region's bytes in that frame, for the look that matched with `"tolerance"`, unless they are those of the picture, and for the last look of a step whose `step.region` does not pass; `null` elsewhere and for a region of more than 262144 pixels |

Two frames read the same when, for `"exact"`, the digests are equal; for
`"pattern"`, every cell reads the same, dark, light or unreadable; and for
`"tolerance"`, both match or neither does. A lost signal ends a stretch, also
when the region reads the same after it. The items are in the order of their
steps, and for each step in that of their frames; those of a step can be
earlier than its `await_region` event. A step with a key has looks once the
report of the key was sent, also when the cold boot ended before the step
started. A look with a frame that its step [does not look
at](#steps-of-version-2), such as one after its time is over, is given back as
recorded and counts for nothing. `looks` has at most 65536 items, and their
pixels at most 16 MiB, in a cold boot. As its last look may have to hold them,
a step counts all the bytes of its region toward the 16 MiB, unless the region
has more than 262144 pixels, from the time it begins to look until it is done,
and then those that it holds. A look, or a step that begins to look, that does
not fit ends the cold boot: it is not recorded, and its step has no match in
it.

#### Steps in a receipt

`steps` of `observations` lists each step with a `send`, an `inject` or an
`await_region` event and, as in version 1, a `send` step whose bytes were not
sent though the step before it was done and its trigger line was read, whether
or not its `wait_ms` had passed. For the checks, a step that is not listed did
not start. In version 2, `trigger_line` is `null` for a step without `after`,
and `send_event` and `response_line` are `null` for any kind but `send`. The
new keys are:

- `inject_events`, the indexes of its `inject` events, or `[]`;
- `trace`, `{ line, value }`, the line that its `trace` took and the value in
  it, or `null`;
- `region`, `null` for `send` and `inject`, else
  `{ method, key_step, expected, found, outliers, before, match, latency }`.

`key_step` is the index of the step that pressed its key, `null` without a
key. `expected` and `found` are, for `"exact"`, two digests; for `"pattern"`,
the cells expected and read, with `?` for one that is unreadable; and for
`"tolerance"`, the digests of the picture and of the region, with `outliers`,
`null` elsewhere. `match` is the first frame after the baseline that matched,
and `before` the last frame before it that the step looked at, the baseline
included, each `{ sequence, at_ns }`; both are `null` without a match, and
`before` when there is no frame before it. `found` and `outliers` are those of
the match or, when none matched, those that the last look after the baseline
gives, which are of its last frame, or `null` when there is no such look. So a
receipt gives, for every key, when it was sent, when the board took it, the
last old picture and the first new one.

`latency` is `{ min_ns, max_ns }`, between which the time from the taking of
the key to the picture lies. With `taken` the `taken_at_ns` of the key, and
the other names from the instance configuration:

- `min_ns` is `before.at_ns - latency_max_ns - taken`;
- `max_ns` is `match.at_ns - latency_min_ns - (taken - taken_error_ns)`.

`min_ns` can be negative. When `max_ns` is, the picture left the board before
the board took the key, and the step fails. `latency` is `null` without
`match`, `before`, a key that was taken or the four latency keys. Without the
four latency keys, the step fails when `match.at_ns` is less than
`taken - taken_error_ns`, since no frame arrives before it left the board. The
width of this range is one frame, or more where frames are missing, and the
errors of the two devices. All times are of the one bench clock, so no clock
is converted to another; `injector_ns` is kept as the injector gave it.

#### Measurements in a receipt

`measurements` has one item for each item of `measure`, in the same order, in
every cold boot, a failed one included:

| Key | Content |
| --- | --- |
| `meter` | The name of the meter |
| `from_ns`, `to_ns` | The stretch: from the power on, or the first line of `from`, to the `end` event, or the first line of `to` that starts after that. As for steps, only a complete line counts. Each `null` when the cold boot has no such event or line, and `to_ns` when `from_ns` is |
| `samples`, `lost`, `saturated` | How many periods have a sample, how many have none, and how many samples hold a value whose magnitude is at or above its range |
| `failure` | `null`, or a line of text that says why the meter stopped, or that the bench did not find it, whether or not the stretch started, and names no value of the instance configuration. The failure of a meter gives no `device_error` event |
| `voltage`, `current` | Each `{ mean_micro, min_micro, max_micro }`, or `null` |
| `energy_micro` | The energy of the samples in microjoules, or `null` |
| `file`, `file_sha256` | The name of the file of the samples and its SHA-256, or `null` without a sample |

The stretch is cut into periods of `period_ms` from its start, each with its
first instant and without its last, and a last one that is not whole is left
out. The first sample that arrives in a period is its sample, any other is not
kept, and a period without one is lost. A stretch that started and did not end
is cut up to the `end` event or, without one, the last power off or, without
that too, the last event of the cold boot; one that did not start has no
period. Each mean is the sum of the values divided by their number; the energy
is the sum over the samples of voltage times current, times the period in
nanoseconds, divided by 10^15. Each division is made once, at the end, from
the exact sum, and rounds toward zero. The samples are what the meter gave: no
zero is taken off them, and the smallest and the largest are averages over
`averaging_ns`, not of the supply itself.

`voltage`, `current` and `energy_micro` are `null` when the stretch did not
start or did not end, without a sample, when one was saturated, when more are
missing than `max_lost` and after a `failure`; and each is `null` when the
meter does not measure what it needs. The receipt then says what went wrong
and gives no mean.

The file is `supply-<entry>-<cold boot>-<item>.txt`, with the three indexes in
decimal, beside the receipt. It is ASCII with one line for each sample,
saturated ones included, each ended by LF: the time at which its last value
arrived, the voltage and the current, separated by one space, with `-` for a
quantity that the meter does not measure. A public version keeps its name and
its digest and does not hold it.

#### New checks

As in version 1, [reading a receipt](#reading-a-receipt) does not depend on
the names of the rules, so these can be refined without a new version of the
format. A `detail` copies nothing that comes from the pixels of a display,
either. The checks of a cold boot are those of version 1 with these among
them, each only for an entry whose plan or bench uses what it judges, so an
entry that uses no new key has the checks of version 1 on a bench without the
role `input` and without a signal that the tool sets:

| Rule | Its place | Subject | Result | It does not pass when |
| --- | --- | --- | --- | --- |
| `capture.not_ready` | after `console.not_ready` | `capture` | fault | the cold boot has no `capture_ready` event |
| `signal.not_set` | after the place of `power.off_interval` | the signal | fault | for each signal that the tool sets, in the order of `[[signals]]`: the last `set_signal` event of it before the power on, or of all in a cold boot without one, does not give the level that the entry needs, or there is none; or no such event after a `usb_load` with `"complete"` gives a signal of `release` its other level |
| `input.link` | after `device.error` | `attach`, for an entry with `inject` steps, then `detach`, for every entry on a bench with the role `input` | fault | the injector did not confirm it, or was not told to do it, or, for `detach`, has started again since `attach`: `starts` is another, or from one to the other its own clock went back, or on by over a second less than the clock of the bench |
| `display.no_signal` | after `input.link` | `capture` | fault, or fail | an `expect_region` step with an `await_region` event has no match, and either the signal was never locked in the cold boot, or its state was still `"unknown"` when the step's wait ended, or the device stalled: no frame arrived in the ten frame periods before the end of the step's wait, though the signal was locked all through them. A step without a key that waited less than ten periods is looked at over all of its wait instead, and only when its `timeout_ms` ended the wait after two periods or more: a shorter wait can pass between two frames. The device stalled too when no frame arrived from the time the key of the step was sent until its `timeout_ms` ended its wait, two periods or more later, though the signal was locked all through that time. A step's wait ends when its `timeout_ms` or the boot timeout is over or the `end` event comes; a step that failed at once did not wait, and the state when its key was sent counts for it. The device stalled too when a step with a key failed at once, without a baseline or with one that matched, and no frame arrived in the ten frame periods before its key was sent though the signal was locked all through them. It is a failure when the signal was never locked in this cold boot and was locked in an earlier one of the run: the cable and the device carried it then, so this time the board sent none. It stays a fault without any `display_signal` event, and when the state was still `"unknown"` at the end of such a wait, whatever came later: until then the device gave no picture at all, not even one of its own |
| `display.look_limit` | after `console.byte_limit` | `capture` | fail | the cold boot ended with the reason `look_limit` |
| `boot.usb_load` | before `boot.network` | `usb_loader` | fail, or fault | it is a failure when the cold boot has no `usb_load` event; it is a fault when the result is `"no_board"`, since a cable or a signal that did not reach the board looks the same as a board that does not wait |
| `step.taken` | in the place of `step.response` | the index of the step | fail, or fault | for an `inject` step: it did not start, or did before it [could](#steps-of-version-2), or a report of it was not sent or not taken within `taken_within_ms`; a `"hold"` has two reports, and its release does not come before `hold_ms` have passed since its press was sent. It is a fault when a report has the `taken` `"unknown"` or the `usb` `"detached"`: the injector failed, could not tell, as after a bus reset, or did not have its keyboard connected |
| `step.region` | in the place of `step.response` | the index of the step | fail, or fault | for an `expect_region` step: it did not start, or did before it [could](#steps-of-version-2), it has a key and no baseline, its region matched in the baseline or did not match within `timeout_ms` and by the boot timeout, it has a key and a `display_signal` event with `"lost"` is between `before` and `match`, where one at the time of `before` counts when it is the last of that time and one at the time of `match` does not, or the match [left the board](#steps-in-a-receipt) before the key was taken. It is a fault when none of these is so, but the board took its key, the numbers of `before` and `match` do not follow each other, and it has no `latency` or one with a negative `min_ns` |
| `step.latency` | after the `step.region` of the step | the index of the step | fail, or fault | for a step with `max_latency_ns`: it has no `latency`, or `max_ns` is above the limit; the detail says when `min_ns` is not. It is a fault when `max_ns` is above the limit and `min_ns` is not, the numbers of `before` and `match` do not follow each other, and no `display_signal` event with `"lost"` is between them, as `step.region` counts it |
| `system_log.incomplete` | after the checks of the steps | `system_log` | fail | the last line of a copy did not come within `timeout_ms`, or a step pressed a key after the last request |

On a bench with the role `input`, the checks of the first entry have
`input.link` on the subject `detach` too, after `power.off_unconfirmed`, when
`start.events` has a `power` event: a fault when no `detach` event comes
before it or the injector did not confirm it. No cold boot follows then, as
when readings did not confirm that power off.

#### Reading and judging a receipt of version 2

Beyond the rules of version 1, reading a receipt of version 2 checks that

- each of its documents keeps the rules of the version that it declares, and
  the plan those that tie it to the recorded parameters and capabilities;
- `capabilities` are those that `devices`, the recorded parameters and the
  board description give by the version of the list that it names, and
  `simulated` and every `role` agree with `devices`;
- `pictures` are those of the plan, each with its digest and its size;
- `series` keeps the rules of its keys: `index` is less than a `count` that is
  not `null`, and `previous_sha256` is `null` exactly for part 0;
- `boot_method` is that of the entry, and `display`, `measurements` and
  `system_logs` are there exactly when the entry asks for them;
- `measurements` has the items of `measure` in order, with `null` exactly
  where [this section](#measurements-in-a-receipt) says so. It opens no file
  of samples;
- every index names a step or an event of the kind that it must. The events of
  the steps are in cold boots only, stand in the order of the steps, each once
  and the press of a `"hold"` before its release, and their `received` never
  goes back. A `log_request` stands among them, after those of its
  `after_step`, once, and before those of the next step. It comes only after a
  step after which a run [asks for the
  record](#the-record-of-the-system-under-test), and is missing after none of
  them that a later step followed. A `send` and a `log_request` have the text
  of the plan, and the `key_step` of a `region` is the one that the plan gives;
- a cold boot has at most one event of each of the kinds `capture_ready`,
  `usb_load`, `attach` and `detach`, and a `set_signal` names a signal that the
  tool sets;
- an `attach` or a `detach` has `starts` and `injector_ns` exactly when it is
  `confirmed`; a `device_error` of the role `input` follows a report whose
  `taken` is `"unknown"`; and no `taken_at_ns` is after the `end` event;
- each look keeps the rules of [its keys](#the-display-in-a-receipt): only a
  step with a key has a baseline, a look of one frame has that frame as its
  first and its last, pixels that it holds read as it says, and it has no more
  outliers than its region has pixels. Only the last look of a step holds
  pixels, and none of a region of more than 262144. The `frames` of `display`
  are at least as many as the looks of any one step have together, and as the
  different numbers in `first` and `last` of all looks; steps can look at the
  same frames, so those of all steps can add up to more. They are 0 in a cold
  boot without a `display_signal` event with `"locked"`.

What a receipt gives back as it was recorded can still be wrong in ways that
reading does not find. It does not check

- that the last look holds pixels where it must, or that a stretch of frames
  ends where the signal was lost;
- that a report that was not taken has no `injector_ns`, or that a
  `log_request` was sent only once the step before it was done;
- that no output came after the `end` event, or the `reason` of that event, of
  which the checks read the three limits alone;
- that `lost` of `display` agrees with the numbers of the frames in `looks`;
- how many periods a measurement without an end has, that its values agree
  with `saturated`, or that a mean lies between the smallest and the largest.

[Re-deriving](#re-deriving-verdicts) makes `observations`, the checks and the
verdicts again, those of the new keys from the events, the console output,
the plan, the recorded parameters and `display`. It gives `series`, `bench`,
`display` and `measurements` back as recorded: the frames and the samples
that they come from are not in a receipt.

### Public versions of version 2

A public version of version 2, the only one that the tool writes, holds a
receipt of version 1 or 2. One of version 1 stays as it is and follows the
rules of version 1, so an old receipt can be published again when its board
description has a new sensitive line. For a receipt of version 2, beyond the
rules of version 1:

- what comes from the pixels of a display is withheld, since a screen can show
  an address, and what is worked out from its pixels could be found by trying
  pictures against it: the `sha256`, `brightness`, `outliers` and
  `pixels_base64` of every look, and the `found` and `outliers` of every
  `region`, become `null`. `withheld` says so once for each cold boot whose
  `display` is not `null`, after the fields of version 1, with the pointer to
  that `display` as `field`, the number of its looks, which can be 0, as
  `length` and the rule `display.pixels`. Reading a public version checks that
  list and that all of these keys are `null`, also the digests, which no
  receipt has as `null`. Whether a step matched still shows in its `match` and
  its check;
- the `pixels_base64` of a picture of the plan stays, and neither the
  replacements nor the leak check search it, as text or decoded, so no
  replacement names it: a short value can stand in an encoding of pixels by
  chance. Like the rest of a plan, a picture holds no value of a bench, and
  whoever writes the plan sees to that;
- the bytes of a `log_request` are a recorded stream, as those of a `send`
  are;
- the `expected` of a `region` and the value of `eeprom_config.hmac_sha256`
  are never rewritten, as no digest is.

A public version of either version is not judged again. Its verdicts are those
of the receipt that `receipt_sha256` names, and judged again it would show
other things than that run did: a line with a replaced byte can lose its form,
as one that names the TFTP server does; the server address and the path prefix
that such lines are compared with are withheld themselves; and so is what the
display showed. To judge a run again takes its receipt.

### What version 2 leaves out

- **Settings of `config.txt`**, such as `force_eeprom_read` or the choice of
  the antenna: the plan fixes every payload file by its SHA-256, and a second
  place for a setting could contradict the first. What the firmware prints
  about an add-on board is read with `markers` or `values`.
- **A variant of the payload** as a key of an entry: the identity record gives
  it, as in version 1.
- **The digests of the device tree and the overlays that a board was given** as
  keys of their own: `payload.files` and `boot_files` have them.
- **A name for one module among others of the same order number**: another
  module changes the list of the bench's hardware, and so its
  `inventory_sha256`, when the bench gives one.
- **Repeated key reports**, since an injector never repeats a key.
- **An event for an edge of a signal**, such as the one that marks a change of
  the picture when the latency of the capture device is measured: the bench
  keeps the record of that measurement, and `latency_record_sha256` names it.
- **A step that passes on any change of a region**: a blinking cursor passes
  it, and a step that expects a picture fails when nothing changes.
- **A measure of likeness between pictures** that needs floating point, since
  two machines may not round it alike.
- **The time of day, serial numbers and USB places**, which would identify a
  bench.
- **The time from the power on to a marker** as a key of its own: the power
  event and each marker already have their times.
- **Temperatures, a condition that a stretch is steady, and limits on a
  measurement**: `measurements` holds the voltage, the current and the energy
  of the supply only, and nothing in it is judged.
