# Revisions, configurations and releases

This page states how a revision of kyto's hardware is named, when the name
changes, how a board shows its revision to a person and to software, and what
the list of a released revision contains. It applies from the first design
file. No design file, configuration or release exists yet; every revision
number in the examples is invented.

Four names are kept apart:

- **Revision.** The state of one module's design: a board, the enclosure, a
  keycap set, a bench adapter. It is a letter, `rev A`, `rev B` and so on.
- **Variant.** The same design with a difference that changes no connection
  and no fit, most often another part in the bill of materials. It is a number
  after the letter, `rev A.1`.
- **Device configuration.** The set of revisions that makes one whole device.
  It is a number in each form's own series, `landscape configuration 2`.
- **Unit.** One physical board or device. Its records name the unit, because
  two units of one revision can differ after repairs.

The repository's own history is not a revision: a commit says which files were
used, and a revision says which design they are. The *bench hardware revision*
in a receipt of the bench tool is not one either: it is a digest of the bench's
[list of devices](bench/formats.md#devices).

## Revisions of modules

### The shared core and the form boards

Both carrier boards contain the same circuits that power, boot and debug the
compute module. These circuits, the core, have a revision of their own. The
rest of a carrier board, the form board, has its own letter. Both letters are
always written:

> landscape board rev B (core rev A)

- **The core gets a new letter.** This changes the copper of every board that
  contains it, so both form boards take the new core in the same change and
  each gets a new letter too. The starter carrier takes it only when it is
  made again.
- **Only the form board changes.** The core keeps its letter.
- **A part of the core is replaced and the copper stays.** The core has no
  variants of its own: every board that contains it gets the next variant
  number, and the core keeps its letter.

Until it is frozen for both forms, a core revision is a *candidate* and is
written `core rev A, candidate`. The core is never made on its own, so the
letter and variant of the board that contains it say exactly what was made. A
candidate can therefore still change under the same letter, while each board
made from it follows the rules below; once the core is frozen, a change of it
gives the next letter. A result measured on one board stands for the candidate
on another board only where the circuits are the same.

### What each module is called

| Module | In documents and on the part | Tag of a public revision |
| --- | --- | --- |
| Shared core | core rev A | `core-rev-a` |
| Form board | landscape board rev B (core rev B) | `landscape-board-rev-b`, `clamshell-board-rev-a` |
| Starter carrier, a board with the core only | starter carrier rev A (core rev A) | `starter-carrier-rev-a`, not made by default |
| Another module or the enclosure | landscape keyboard rev A | `landscape-keyboard-rev-a`, `landscape-enclosure-rev-a` |
| Variant | landscape board rev A.1 | `landscape-board-rev-a.1` |
| Acquisition box | acquisition box rev A | `acquisition-box-rev-a` |
| Bench hardware | matrix injector rev B | `bench-matrix-injector-rev-b`, not made by default |
| Bench tool | the full commit SHA | none |

### When the name changes

A name is used up when something is made from it. Until the first order, 3D
print or tag of a revision or a variant, its files can change under the same
name. After that, each change gives a new one:

| Change | New name |
| --- | --- |
| A connection, a net, a connector or its pin order | next letter |
| Copper, drilling, the layer stack, the board outline or a mounting hole | next letter |
| A dimension of a model that touches another part, or a mating height | next letter |
| A fitted part changes, or an approved alternative is added to the bill of materials | next number after the letter |
| Solder mask, paste, legend or surface finish | next number after the letter |
| A shape or dimension of a model that touches no other part | next number after the letter |
| Files generated again with another version of a tool, when they differ after the normalization that [Contributing](../CONTRIBUTING.md#design-files) describes | next number after the letter |
| An approved alternative that is already in the bill of materials is fitted | none; the unit's record names the part that was fitted |
| A wire, a cut or a replaced part on one unit | none; the unit's record describes the rework |
| Print settings of an unchanged model | none; the print record states them |
| Text of the documentation | none |

Three rules follow:

- **One name, one set of outputs, one bill of materials.** Two boards made
  from different files, or with parts that the bill of materials does not
  list, never share a name.
- **Every order gets a name first.** Files are sent to a manufacturer only
  from a committed revision or variant that has not been ordered with other
  contents before.
- **Rework is not a revision.** A result measured on a reworked unit is
  recorded with the rework and does not stand for the unmodified revision. A
  fix that is meant to last goes into the next letter or variant.

The name has one source, the design source of the module: fields in the title
block of a KiCad project, or constants in the program of a model. The letter,
the variant number and, on a board that contains the core, the core's letter
each have a field. The bill of materials, the manufacturing outputs and the
exports take the whole name from these fields, and the legend takes the
letters; the name is never typed in twice.

## Device configurations

Each form numbers its configurations from 1. An entry lists:

- the form board, with its core;
- the compute module's order number and the version of its boot EEPROM;
- the enclosure, the keyboard, the keycaps and every other module of the
  device;
- the model numbers of the screen, the battery, the charger and the fuel
  gauge;
- the variants that the entry covers;
- the revisions of the acquisition box that the configuration works with.

The number goes up when any item of the entry changes, with two exceptions: a
new variant that keeps every rating and every part named above is added to the
entry, and so is a further revision of the acquisition box.

A new letter of the core therefore raises the number of both forms, even when
nothing else in one of them has changed.

Each form keeps two configurations in use, the current one and the one before
it, so there are at most four. A configuration is in use once a device built
to it is registered on a bench; a number that exists only on paper takes no
place. Registering a third configuration of a form retires its oldest one in
the same change. Development boards, including the starter carrier, and the
acquisition box are not configurations. The list of configurations will be
added with the first whole device.

## Marks on the board

Every board carries its name twice, for a person and for software. The two
must agree, and the unit's first record states both readings.

### Printed

The legend is on a side that stays visible when the board is mounted, and has
the module, the letters and two empty boxes:

```text
kyto landscape board
rev B   core rev B
var [  ]   unit [  ]
```

The boxes are filled in by hand after assembly: the number of the variant, `0`
for the first set of parts and files, and the unit number, counted from 1 for
each letter, whatever the variant. A model has the module's name and letter
engraved where the assembled device hides them.

### Readable by software

Software reads four values:

1. the module's name;
2. its revision, a 16-bit number with the letter in the high byte, `A` being
   1, and the variant in the low byte: rev A is `0x0100` and rev B.1 is
   `0x0201`;
3. the core's letter as a number, or 0 on a board without the core;
4. the unit number.

Where they are kept depends on the board:

- **A board stacked on the 40-pin header** has the ID EEPROM of the Raspberry
  Pi HAT+ specification. The product string is the module's name, for example
  `kyto screen adapter`, and the product version is the revision. The core's
  letter and the unit number are in a manufacturer custom data atom. The
  product UUID, which the specification requires, is different on every unit.
- **A carrier board** makes the values readable by the compute module. The
  part that holds them and its address will be fixed with the requirements of
  the core.
- **A board with its own microcontroller** reports the values over its data
  connection. They come from the board, such as strap resistors or a stored
  record, and not from a constant in the firmware, because the same firmware
  can run on several revisions.
- **Any other board** has a small memory with the values on the connector to
  the board that it plugs into. When no board could read it, as on a test
  board of bare contacts, a label with a QR code of the values is attached
  after assembly, and the record of a measurement states what was scanned.

The signals that the values are read from have test points, so that a board
that does not start can still be identified.

## Maturity

Each revision and each configuration has one of these words. They are the
same in the documentation, in the release list and in the tag's message. The
word *candidate* of a core is written beside them, not instead of them.

| Word | Meaning | Meant to be built by others |
| --- | --- | --- |
| `prototype` | Made to answer a question about one module | no |
| `first device` | Part of the first whole device of a form | no |
| `design verification` | Corrected after the first device and tested for wear and reliability | no |
| `freeze candidate` | Complete; only errors found in tests on the real parts still change it | no |
| `release` | The freeze candidate, checked against its records, with no change to the design | yes |

A public revision before `release` says in its first paragraph that building a
device from it is not recommended.

## Errata

An error found in a revision that has been made is written into the errata
table of its module, next to the design sources. An entry is never deleted;
when a later revision corrects it, the entry says so.

| Field | Content |
| --- | --- |
| Number | Counted from 1 for each module, never used again |
| Applies to | The revisions and variants that have the error |
| Problem | What is wrong and how it shows |
| Effect | What does not work, or which limit is lower |
| Workaround | The rework or the condition of use, or `none` |
| Corrected in | The revision that corrects it, or `open` |
| Record | The measurement or fit-test record that shows it |

## Releases

A *public revision* is one that is published with a tag and a release list. It
can have any maturity; the word `release` is only the last of them.

### Tags

A tag names one public revision or one device configuration, as in the
[table of modules](#what-each-module-is-called); configurations are
`landscape-c2` and `clamshell-c1`. Tags are annotated and are put only on a
commit of `main` whose hosted checks passed. A tag is never moved or deleted:
a different commit gets a new revision and a new tag. There are no tags yet; a
revision without a tag is named by its name and the full commit SHA.

The message of a tag states five things:

1. the modules and their revisions;
2. the configuration that contains them, or that they make up;
3. the maturity;
4. what was tested and what was not;
5. the known errata, and whether building from it is recommended.

### Release list

Each tag has one list, a TOML file with the tag's name. It names every other
file of the public revision and nothing else. The list is committed together
with the generated files that the repository keeps, and the tag is put on that
commit, which comes after `source_commit`.

| Field | Content |
| --- | --- |
| `name`, `tag` | The name as written in documents, and the tag |
| `source_commit` | The full SHA of the commit that everything was generated from |
| `modules` | Each module with its revision, and the core's |
| `configuration` | The device configuration, or `none` |
| `maturity` | One of the [words above](#maturity) |
| `build_recommended` | `true` only for `release` |
| `verified`, `not_verified` | What was tested, with the record, and what was not |
| `errata` | The numbers of the open errata of each module |
| `[[tool]]` | Each tool that generated a file, with its exact version and the digest of the build that was used |
| `[[file]]` | One entry for each file, with the fields below |

| Field of a file | Content |
| --- | --- |
| `path` | Path in the repository, or the file name of a file attached to the release |
| `sha256` | SHA-256 of the file as published |
| `size` | Size in bytes |
| `type` | `source` or `generated` |
| `stored` | `repository`, or `release` for a file attached to the release |
| `license` | SPDX identifier |
| `tool` | For a generated file, the name of its `[[tool]]` entry |
| `compared_by` | Only for a file that does not come out the same after normalization: how it is compared |

A list without the editable sources, or with a generated file whose tool is
not in it, is not complete. Anyone can check a public revision by generating
the files again from `source_commit` with the listed tools and comparing them
with the published ones, after normalizing in both the date and version fields
that [Contributing](../CONTRIBUTING.md#design-files) names.

## Examples

The examples follow one invented state. Both forms start from core rev A,
which is frozen.

| | Core | Landscape board | Clamshell board | Landscape configuration | Clamshell configuration |
| --- | --- | --- | --- | --- | --- |
| Start | rev A | rev A (core rev A) | rev A (core rev A) | 1 | 1 |
| 1. The core changes | **rev B** | **rev B** (core **rev B**) | **rev B** (core **rev B**) | **2** | **2** |
| 2. Only the landscape board changes | rev B | **rev C** (core rev B) | rev B (core rev B) | **3** | 2 |
| 3. One part is replaced | rev B | **rev C.1** (core rev B) | rev B (core rev B) | 3 | 2 |
| 4. One unit is reworked by hand | rev B | rev C.1 (core rev B) | rev B (core rev B) | 3 | 2 |

1. **The core changes.** The order in which the core switches off two supply
   rails is corrected. The clamshell's own circuits stay as they were, but its
   board contains the core, so it gets a new letter and its configuration
   number goes up as well.
2. **Only the landscape board changes.** The connector of the screen cable
   moves by 2 mm. The core and the clamshell are not touched.
3. **One part is replaced.** A capacitor on the landscape board is no longer
   made, and one of another maker with the same ratings takes its place. The
   bare board is the same, so its printed letter stays `C`, `1` is written in
   the variant box, and the stored value changes from `0x0300` to `0x0301`.
   Configuration 3 now covers rev C and rev C.1.
4. **One unit is reworked by hand.** On unit 2 of rev C.1 a wire bridges a
   track that was drawn wrong. The unit stays rev C.1, and its record describes
   the wire. Results measured on it name the unit and the rework. An entry
   goes into the errata table, and the correction is made in rev D.

### A release list filled in

This is the list of an invented revision, with every field in use. It is
shortened to a few files; a real list also has the project file, the other
layers, the drill and placement files and the sources of the core. The digests
are those of short placeholder texts.

```toml
name = "landscape board rev C.1 (core rev B)"
tag = "landscape-board-rev-c.1"
source_commit = "aed4e223e6c3b94322280fef57aa739cd233ca2d"
modules = [
  { module = "landscape board", revision = "C.1" },
  { module = "core", revision = "B" },
]
configuration = "landscape configuration 3"
maturity = "design verification"
build_recommended = false
verified = [
  { what = "supply rails at power-on and power-off", record = "docs/measurements/landscape-board-rev-c-power.md" },
  { what = "fit in the enclosure", record = "docs/measurements/landscape-enclosure-rev-b-fit.md" },
]
not_verified = ["signal integrity of the display lanes", "drop"]
errata = [{ module = "landscape board", numbers = [4] }]

[[tool]]
name = "kicad"
version = "10.0.9"
digest = "sha256:5feca4ab4b6cb128b27172fab6c416674c7bb4dcba8624685f8e06ad113beb86"

[[file]]
path = "electrical/landscape-board/landscape-board.kicad_sch"
sha256 = "e26d3589379681230408c079de0a60b470f6b9480132e21f53b7e8e456e6a126"
size = 184322
type = "source"
stored = "repository"
license = "CERN-OHL-P-2.0"

[[file]]
path = "electrical/landscape-board/landscape-board.kicad_pcb"
sha256 = "c832b9c11af2861afebb21b8b51708f9007598046e8064ae0a278461dac928af"
size = 902114
type = "source"
stored = "repository"
license = "CERN-OHL-P-2.0"

[[file]]
path = "electrical/landscape-board/bom.csv"
sha256 = "977b6022314738893f9014ee92db9397f5abcc76da56595f993e3addbbe05b35"
size = 9120
type = "generated"
stored = "repository"
license = "CERN-OHL-P-2.0"
tool = "kicad"

[[file]]
path = "electrical/landscape-board/gerber/landscape-board-F_Cu.gtl"
sha256 = "230057b8495b0936dde3a4c8dcdbba598ef3a6dc4d2cdabcc6f5307b91794541"
size = 411870
type = "generated"
stored = "repository"
license = "CERN-OHL-P-2.0"
tool = "kicad"

[[file]]
path = "landscape-board-rev-c.1.step"
sha256 = "8cd7f758ce6ed870143d0c3cfcebcadfff4f1a8fab2708341a458de9ef602d06"
size = 5820416
type = "generated"
stored = "release"
license = "CERN-OHL-P-2.0"
tool = "kicad"
compared_by = "bounding box, volume and number of solids"
```
