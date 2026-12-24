# Revisions, configurations and releases

This page states how a revision of kyto's hardware is named, when the name
changes, how a board shows its revision to a person and to software, and what
the list of a released revision contains. It applies from the first design
file. No design file, configuration or release exists yet; every revision
number in the examples is invented.

Four names are kept apart:

- **Revision.** The state of one module's design: a board, the enclosure, a
  keycap set, a bench adapter. It is a letter, `rev A`, `rev B` and so on.
- **BOM variant.** The same design fitted with a different part. It is a
  number after the letter, `rev A.1`.
- **Device configuration.** The set of revisions that makes one whole device.
  It is a number in each form's own series, `landscape configuration 2`.
- **Unit.** One physical board or device. Its records name the unit, because
  two units of one revision can differ after repairs.

The repository's own history is not a revision: a commit says which files were
used, and a revision says which design they are.

## Revisions of modules

### The shared core and the form boards

Both carrier boards contain the same circuits that power, boot and debug the
compute module. These circuits, the core, have a revision of their own. The
rest of a carrier board, the form board, has its own letter. The two letters
move independently, and both are always written:

> landscape board rev B (core rev A)

A change of the core also changes the copper of every board that contains it,
so each of those boards gets a new letter when it takes the new core. A change
of the form board alone leaves the core's letter as it is.

A core revision is a *candidate* until it is frozen for both forms. The word
is part of its status, not of its name: `core rev A, candidate`.

### What each module is called

| Module | In documents and on the part | Tag of a public revision |
| --- | --- | --- |
| Shared core | core rev A | `core-rev-a` |
| Form board | landscape board rev B (core rev B) | `landscape-board-rev-b`, `clamshell-board-rev-a` |
| Starter carrier, a board with the core only | starter carrier rev A (core rev A) | `starter-carrier-rev-a`, not made by default |
| Another module or the enclosure | landscape keyboard rev A | `landscape-keyboard-rev-a`, `landscape-enclosure-rev-a` |
| BOM variant | landscape board rev A.1 | `landscape-board-rev-a.1` |
| Acquisition box | acquisition box rev A | `acquisition-box-rev-a` |
| Bench hardware | matrix injector rev B | `bench-matrix-injector-rev-b`, not made by default |
| Bench tool | the full commit SHA | none |

### When the name changes

| Change | New name |
| --- | --- |
| A connection, a net, a connector or its pin order | next letter |
| Copper, drilling, the layer stack, the board outline or a mounting hole | next letter |
| A dimension of a model that touches another part, or a mating height | next letter |
| A fitted part changes and the bare board does not | next number after the letter |
| A part listed in the bill of materials as an approved alternative is fitted | none; the unit's record names the part that was fitted |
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
  fix that is meant to last goes into the next letter.

The name has one source: the revision field of the design source, which is the
title block of a KiCad project and a constant in the program of a model. A
board that contains the core has a second field for the core's letter. The
bill of materials, the manufacturing outputs, the exports and the legend on
the board take the name from these fields; it is never typed in twice.

## Device configurations

Each form numbers its configurations from 1. An entry lists:

- the form board, with its core;
- the compute module's order number and the version of its boot EEPROM;
- the enclosure and the keyboard;
- the model numbers of the screen, the battery, the charger and the fuel
  gauge;
- the BOM variants that the entry covers;
- the revisions of the acquisition box that the configuration works with.

The number goes up when any item of the entry changes, with two exceptions: a
new BOM variant that keeps every rating and every part named above is added to
the entry, and so is a further revision of the acquisition box.

A new core therefore raises the number of both forms, even when nothing else
in one of them has changed.

Each form keeps two configurations in use, the current one and the one before
it, so there are at most four. Registering a third configuration of a form
retires its oldest one in the same change. Development boards, including the
starter carrier, and the acquisition box are not configurations.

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

The letters are printed from the revision fields. The boxes are filled in by
hand after assembly: the number of the BOM variant, `0` for the first set of
parts, and the unit number, counted from 1 for each revision. A model has the
module's name and letter engraved where the assembled device hides them.

### Readable by software

Software reads four values: the module, the board's letter with its variant,
the core's letter, and the unit number. Letters are coded as numbers, with
`A` as 1, and the unmodified bill of materials is variant 0.

- **A board stacked on the 40-pin header** has the ID EEPROM of the Raspberry
  Pi HAT+ specification. The product string is the module's name, for example
  `kyto screen adapter`. The 16-bit product version holds the letter in its
  high byte and the variant in its low byte: rev A is `0x0100` and rev B.1 is
  `0x0201`. The product UUID identifies the unit.
- **A carrier board** makes the same four values readable by the compute
  module. The part that holds them and its address are fixed in the design
  input of the core.
- **A board with its own microcontroller** reports the values over its data
  connection. They come from the board, such as strap resistors or a stored
  record, and not from a constant in the firmware, because the same firmware
  can run on several revisions.

The signals that these values are read from have test points, so that a board
that does not start can still be identified.

## Maturity

Each revision and each configuration has one of these words. They are the
same in the documentation, in the release list and in the tag's message.

| Word | Meaning | Meant to be built by others |
| --- | --- | --- |
| `prototype` | Made to answer a question about one module | no |
| `first device` | Part of the first whole device of a form | no |
| `design verification` | Corrected after the first device and tested for wear and reliability | no |
| `freeze candidate` | Complete; only errors found in tests on the real parts still change it | no |
| `release` | Checked against its records, with nothing new in the design | yes |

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

### Tags

A tag names one public revision or one device configuration, as in the table
above; configurations are `landscape-c2` and `clamshell-c1`. Tags are annotated
and are put only on a commit of `main` whose hosted checks passed. A tag is
never moved or deleted: a different commit gets a new revision and a new tag.
Making a tag, a release or a registration needs authorization each time. There
are no tags yet, and a revision without a tag is named by its revision and the
full commit SHA.

The message of a tag states five things:

1. the modules and their revisions;
2. the configuration that contains them, or that they make up;
3. the maturity;
4. what was tested and what was not;
5. the known errata, and whether building from it is recommended.

### Release list

A release has one list, a TOML file named after the tag. It contains every
file of the release and nothing that is not in the release.

| Field | Content |
| --- | --- |
| `name`, `tag` | The name as written in documents, and the tag |
| `source_commit` | The full SHA of the commit that everything was generated from |
| `modules` | Each module with its revision, and the core's |
| `configuration` | The device configuration, or `none` |
| `maturity` | One of the words above |
| `build_recommended` | `true` only for `release` |
| `verified`, `not_verified` | What was tested, with the record, and what was not |
| `errata` | The numbers of the open errata of each module |
| `[[tool]]` | Each tool that generated a file, with its exact version and the digest it is pinned by |
| `[[file]]` | One entry for each file, with the seven fields below |

| Field of a file | Content |
| --- | --- |
| `path` | Path in the repository, or the file name of a file attached to the release |
| `sha256` | SHA-256 of the file |
| `size` | Size in bytes |
| `type` | `source` or `generated` |
| `stored` | `repository` or `release` |
| `license` | SPDX identifier |
| `tool` | For a generated file, the name of its `[[tool]]` entry |

A release without its editable sources, or with a generated file whose tool is
not in the list, is not complete. Anyone can check it by generating the files
again from `source_commit` with the listed tools and comparing the digests; a
kind of file that cannot come out byte for byte identical says how it is
compared instead, in the field `compared_by`.

## Examples

The examples follow one invented state. Both forms start from core rev A.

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

This is the list of an invented revision, with every field in use. The
digests are those of short placeholder texts.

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
