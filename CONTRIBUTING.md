# Contributing

kyto is newly initialized. It has no design files or models of the device
yet. Its Cargo workspaces are the repository tasks in `xtask/`, the bench
tool in `tools/`, which runs [run plans](docs/bench/formats.md#run-plans) on a
bench of the devices that it has drivers for and on simulated devices, and
writes their receipts, and the [firmware](#firmware) of the microcontrollers
in `firmware/`. Before proposing a change, enable the commit message hook once
and run these commands from the repository root:

```sh
git config --local core.hooksPath .githooks
git diff --check
git diff --cached --check
```

The first command enables the commit message hook in `.githooks/commit-msg`.
The last two report whitespace errors in unstaged and staged changes. The
required checks, which the next section describes, run in CI on every pull
request to `main`, so there is no need to run them locally first. When CI
fails, its log names the step. If the log does not show the cause, reproduce
that step locally: the log prints each `fmt`, `clippy` and `test` command
after a `$`, and `cargo xtask check` runs all the steps.

## Building and checking

The Rust toolchain is pinned in `rust-toolchain.toml`, with the two targets
of the firmware, and rustup installs it on first use. The repository tasks in
`xtask/`, run as `cargo xtask`, the bench tool in `tools/` and the firmware in
`firmware/` are Cargo workspaces of their own, each with its own `Cargo.lock`.
`cargo xtask check` runs these steps in order and stops at the first one that
fails:

1. `fmt`, in the `xtask`, `tools` and `firmware` workspaces in this order;
2. `crates`: the packages that Cargo resolves for the firmware are those of
   `firmware/allowed-crates.toml`, which also lists the parts of Rust's own
   library; the texts of their licenses are there; and no text file of the
   firmware that the compiler could read as code holds a word that leads to the
   one-time programmable memory of the RP2350, as [Firmware](#firmware)
   describes;
3. `clippy` with warnings as errors in the three workspaces and once more on
   each image for its chip, because on the host its program is empty; then
   `test` in the three workspaces;
4. `docs`: relative links and anchors in the Markdown files;
5. `files`: every file lies in a directory that the repository uses, is of a
   kind that belongs there and holds at most 10 MiB; the paths in KiCad files
   and the third-party models keep to the rules of the
   [design files](#design-files);
6. `design-tools`: a workflow obtains a design tool, and `README.md`,
   `AGENTS.md`, `docs/scope.md` and this page state its version, only as
   `xtask/design-tools.toml` registers it; they name another release by its
   series, such as `KiCad 9`. The locked Python packages in
   `xtask/design/requirements.txt` hold the same version of build123d;
7. `commits`: every commit message in `<base>..HEAD` keeps to the rules of
   the commit message hook. The base is the commit that the environment
   variable `CHECK_BASE` names; when it is unset, empty or all zeros, the base
   is the merge base of `origin/main` and `HEAD`;
8. `workflows`: `.github/workflows/` holds only regular files, and every
   `.yml` or `.yaml` file there, in any subdirectory, is UTF-8 and one YAML
   document with scalar keys, without anchors, aliases, merge keys, repeated
   keys or characters that YAML parsers read differently. No workflow
   mentions `pull_request_target` in any letter case, not even in a comment
   or through an escape; every job sets its own `permissions`; and in a
   workflow that runs on `pull_request`, no job requests write access and
   nothing outside `on`, neither the workflow `env` nor any job, names
   `secrets` in an expression, an `if` condition or a key, even inside a
   string literal;
9. `firmware`: two builds of every image of the firmware, in two directories,
   give the same files, byte for byte, and no image holds a trace of code that
   writes the one-time programmable memory. The step writes the files with a
   manifest of their digests and the texts of the licenses to
   `artifacts/firmware/`, which Git ignores.

The `docs`, `files`, `design-tools` and `workflows` steps read only files that
Git tracks, so build output and ignored files do not change the result. So does
the `crates` step for the list of the packages, the license texts in `firmware/`
and the words, and the `firmware` step for its second build. Add a new file to
the index with `git add` before running the check. The `docs` step reads
Markdown files only; design files and models are not part of it.

`cargo xtask check --receipt <path>` also writes a JSON receipt of the run to
`<path>`, whether the check passes or fails. It records, in this order, the
receipt format version, the command (`cargo xtask check`), the commit checked
out when the run started, whether the working tree was clean before and after
the run, the result, each step with its name, status, duration in
milliseconds, the reason it failed if it did, and the values it observed, the
first line of `rustc --version`, the runner image (`ImageOS`, `ImageVersion`,
read from `/etc/environment` when the process environment lacks them) and the
GitHub Actions run (`GITHUB_RUN_ID`, `GITHUB_RUN_ATTEMPT`,
`GITHUB_EVENT_NAME`, `GITHUB_REF`, `GITHUB_SHA`). A value that cannot be
read, or an environment variable that is not set or is empty, is `null`. The
receipt is the pretty form of `serde_json`, with two-space indentation, and
ends in a newline.

CI runs the check as the job `cargo xtask check` of
`.github/workflows/check.yml` on a GitHub-hosted `ubuntu-24.04-arm` runner,
for the head commit of every pull request to `main` and for every push to
`main`. It sets `CHECK_BASE` to the base commit of the pull request or to the
commit before the push, and `CHECK_HEAD_REPOSITORY` to the repository that the
branch of the pull request is in, for the manifest of the firmware. It installs
the toolchain of `rust-toolchain.toml` with rustup, and uploads the receipt as
the artifact `check-receipt-<commit>-<attempt>`. When every step passed, it also
uploads `artifacts/firmware/` as the artifact `firmware-<commit>-<attempt>`.

In the `tools` workspace, Clippy reads `tools/clippy.toml`, which bans
sleeping and reading the system clock, since every time and wait of a run
comes from the bench clock, and running an external program; only the build
script of `kyto-bench`, which asks Git for the commit and whether the working
tree is clean, the tests that run the `kyto-bench` binary, the tests of
`kyto-bench-os` that catch signals in a child process of their own test
binary, a test of the TFTP directory that runs its own test binary again
through `sh` under the umask `077`, and the tests of the reference environment
that have `bash` read or run its scripts and that run its check program, run
one. `kyto-bench-os` is the
one member that may use unsafe code, read the system clock and call the C
library through `libc`: every other member forbids unsafe code, and within
`kyto-bench-os` the bans are lifted only by `allow` attributes on the
module declarations of `tools/kyto-bench-os/src/lib.rs`, each of which a
test of the workspace pins. `kyto-bench` reaches the meter's USB bridge
through the safe interface of the `hidapi` crate. On macOS its build
compiles the crate's bundled C library with the system C compiler, which
needs the Xcode Command Line Tools, and links IOKit, CoreFoundation and
AppKit; on Linux it uses the crate's Rust backend over hidraw and compiles
no C.
`tools/kyto-bench-core/clippy.toml` repeats these bans, which a test of the
workspace checks, and also bans the entry points of the standard library to
files and links, the network, environment variables, process and system
state, threads, standard input and output and the clock, so that the crate,
in which unsafe code is forbidden, has no input or output. The tests of the
bench tool alone run with:

```sh
cargo test --locked --manifest-path tools/Cargo.toml --workspace
```

Among them, the fuzz tests in `tools/kyto-bench/tests/fuzz.rs` read
changed console transcripts, run plans and receipts. Each makes a fixed
number of cases, written as a constant, from a fixed seed with a generator
written in that file, so every run makes the same cases, and a case that
fails is named on standard error by the seed and its index. The cases start
from the examples in `tools/examples/`, the recordings in
`tools/kyto-bench/tests/data/recorded/` and the corpus in
`tools/kyto-bench/tests/data/corpus/`. A test fails when the corpus, the
recordings or the example console output holds a file, at any depth, that
is not a seed of the fuzz tests, a `.gitattributes` file or a `.DS_Store`
file, which it skips, or a file that holds an IPv4 address, an IPv6
address, a MAC address, a board serial number or a value of a sensitive
line of a board description that is not a documentation value.
The contract's [testing obligations](docs/bench/contract.md#testing-obligations)
give the seeds, the documentation values, the number of cases of each fuzz
test and what it checks. A deeper search, of a hundred times as many cases,
runs with:

```sh
cargo test --release --locked --manifest-path tools/Cargo.toml --test fuzz -- --ignored
```

### Checking design files

`cargo xtask design` runs the design tools on every KiCad project of the
repository and tries the export of a model. It needs Docker, Python 3.12 and a
network connection to get the tools. CI runs it as the job `design files` of
`.github/workflows/check.yml` on a hosted `ubuntu-24.04` (x86_64) runner,
because KiCad's container image is for x86_64 only, and uploads the reports,
the exports and a receipt in the format above as the artifact
`design-files-<commit>-<attempt>`. The job is a required check. Its steps run
in order and stop at the first one that fails:

1. `tools`: gets the container image of KiCad by its digest, installs the
   Python packages of
   [`xtask/design/requirements.txt`](xtask/design/requirements.txt) with
   `--require-hashes`, and compares the versions of KiCad and build123d
   with `xtask/design-tools.toml`;
2. `rules`: the electrical rule check and the design rule check of every
   project find no error and no warning, no missing connection and no
   difference between the board and its schematic. The design rule check fills
   the zones and saves the board first, and a second check of the saved board
   finds the same;
3. `negative-cases`: on changed copies of the check board, the design rule
   check finds a broken track, two vias too close to each other, an exclusion
   without a reason and a track that breaks a custom rule;
4. `exports`: two exports of the Gerber, drill, placement and bill of
   materials files of every project are byte for byte the same after their
   dates are normalized;
5. `board-models`: two STEP exports of every board describe the same shape,
   as the rule on [generated files](#design-files) below defines it, and KiCad
   finds every 3D model that a footprint names. The export of a changed copy
   of the check board, in which one is missing, is refused. A footprint that
   names no 3D model is not reported;
6. `part-models`: two exports of the check block as STEP and STL are byte for
   byte the same, and two exports of a block of random size are not. The
   models under `mechanical/` are not exported here yet.

The tools work on copies of the tracked files in `xtask/target/design/`.
KiCad's container has no network; the programs that use build123d run on the
machine itself. The reports and the exports are written to
`artifacts/design/`, which Git ignores.

The rule checks run with `--exit-code-violations` and are also judged by their
JSON reports, because KiCad exits with status 0 when it cannot read a file of
custom rules or cannot compare a board with its schematic. A project therefore
also keeps to these rules:

- A KiCad project has a schematic, a board, a project file and a file of
  custom rules (`.kicad_dru`), which may be empty, with one name in one
  directory. Its other sheets lie in that directory or below it.
- An exclusion in the project file has a reason. One of the design rule check
  also matches a violation that is still there.
- KiCad ignores nine checks unless a project turns them on. A project file
  turns on `missing_courtyard`, `footprint_type_mismatch` and
  `single_global_label`; the other six, and why they may stay off, are in
  `xtask/src/kicad.rs`. No project file and no custom rule turns off another
  check.

[`xtask/design/check-board/`](xtask/design/check-board) is a small KiCad
project that belongs to these checks: it holds one instance of what they judge.
It is not a design of the device, and its parts are placeholders that were not
selected for anything. The check block, which
[`xtask/design/block.py`](xtask/design/block.py) builds with build123d, is not
a part of the device either.

The checks do not use KiCad's SWIG or IPC scripting interfaces and never call
build123d's `export_to_pcbway`, which uploads a model to a manufacturer's
service.

## Design files

The electronic design tool is KiCad 10.0.9. The mechanical design tool is
build123d 0.13.0, a Python library that builds parametric solid models in
code on Open CASCADE. No design file or model of the device exists yet; the
directory layout and the rules below apply from the first one, as do the rules
in [Revisions](docs/revisions.md) on how a revision is named, marked and
released.

| Directory | What it holds |
| --- | --- |
| `electrical/<module>/` | The KiCad project of one electrical module and its bill of materials |
| `electrical/lib/` | The symbol and footprint libraries that the modules share |
| `electrical/trial-board/` | A board that only [tries the layout work](electrical/trial-board/README.md). It is not a module of the device and has no revision |
| `mechanical/dimensions/` | The nominal dimensions that board designs and models share, with their sources |
| `mechanical/shared/<part>/` | The model of a part that both forms use |
| `mechanical/landscape/<part>/`, `mechanical/clamshell/<part>/` | The model of a part of one form |
| `mockups/<form>/<layout>/` | The drawings and records of the mockups of one layout; a layout under comparison is marked as a candidate, and the ones that are not chosen are removed |
| `bench/<item>/` | The design files of one piece of bench hardware |
| `xtask/design/` | What the [checks of design files](#checking-design-files) use: the check board, the helper programs and the locked Python packages. Nothing in it is a design |

The `files` step of the check accepts only these kinds of file there: KiCad's
sources and library tables, Python programs, Markdown, SVG, CSV and TOML, and
the third-party models that `mechanical/third-party-models.toml` lists with a
checked license. It refuses submodules, images other than SVG, PDF files,
archives and exports in the whole repository, and every file outside `tools/`
that is not UTF-8 text.
A new directory at the root of the repository, or a new kind of design file,
is added to `xtask/src/files.rs` by the change that needs it.

- **Tool versions.** Each tool is pinned to one exact version, and
  [`xtask/design-tools.toml`](xtask/design-tools.toml) registers that version
  and how it is obtained, with its digest, both on macOS and on the hosted
  runner. KiCad is the versioned macOS disk image with its SHA-256 and, on the
  runner, the official `kicad/kicad` container image pinned by its manifest
  digest; the `full` variant of the image is used because the plain one lacks
  KiCad's 3D model library. build123d and every package it depends on are exact
  PyPI versions with file hashes in
  [`xtask/design/requirements.txt`](xtask/design/requirements.txt), installed
  with `pip install --require-hashes` on Python 3.12. The `design-tools` step
  of the check compares the workflows, the documentation and that list with the
  registered versions and digests. Sources that keep only the latest version,
  such as KiCad's Ubuntu PPA, and development snapshots are not used for
  pinning. Upgrading a tool is a change of its own that updates both digests;
  the outputs of released revisions are then generated again and kept as
  described under released outputs below. The symbol, footprint and 3D model
  libraries of KiCad come from the same container image, so its digest pins
  them too; a library made for kyto is a file of this repository.
- **Sources.** Each electrical module (for example the screen connection, the
  keyboard or the power circuit) keeps its editable schematic and board layout
  as KiCad files: `.kicad_sch`, `.kicad_pcb`, `.kicad_sym`, `.kicad_mod`,
  `.kicad_pro` and `.kicad_dru`, and `.kicad_jobset` when output jobs are
  used. `.kicad_prl`, `fp-info-cache`, the automatic saves `_autosave-*` and
  the `.history` directory are local files, not sources, and are not tracked. A
  library or a 3D model is named relative to the project, as
  `${KIPRJMOD}/../lib/...`, or through the variable of one of KiCad's own
  libraries, such as `${KICAD10_FOOTPRINT_DIR}/Resistor_SMD.pretty`. The
  directory of the plots is relative to the board, and no path in a project
  file leaves the repository. No KiCad file names a path on one machine or has
  another file or an image embedded in it.
- **Models.** Each part (for example the enclosure, the keycaps or a bracket)
  is a build123d model: a Python program (`.py`) that builds the part and its
  assembly. Sources and models are the only design files that are edited by
  hand. Models are design files under the CERN Open Hardware Licence Version
  2 – Permissive; the helper scripts that `xtask` runs and the hash-locked
  list of Python dependencies are kept under `xtask/` or `tools/` under the
  MIT License.
- **Bills of materials.** Every design revision has a bill of materials next
  to its sources, listing each part with its manufacturer, part number,
  quantity and reference designators. A part enters a bill of materials only
  after the decision that selects it is recorded in the project's
  coordination records. This does not apply to a board that only tries the
  checks or the layout work, whose documentation says so: its parts are not
  selected for the device. Prices, quotes, suppliers and lead times are not
  kept in this repository.
- **Generated files.** The files sent to a manufacturer, the STEP exports and
  the print models are generated from a committed revision with the pinned
  versions of the tools, through one entry point, an `xtask` subcommand used
  both locally and in CI, and are never edited by hand. KiCad's command-line
  interface exports the Gerber files, the Excellon drill files
  (`--excellon-min-header`, with the plated and the other holes in separate
  files), the bill of materials as CSV, the placement file
  (`--format csv`), PDF plots of the fabrication layers and the board's STEP
  export, and every time or version field that an option can leave out is
  left out; build123d writes STEP files with a fixed `timestamp=`. Two exports
  of the same revision are expected to be byte for byte identical once known
  date and version fields are normalized: in KiCad's outputs, the date in the
  Gerber `G04` comment and `TF.CreationDate`, the job file, the dates of
  IPC-2581 and ODB++ outputs, the PDF `/CreationDate` and the timestamp in the
  STEP header; in build123d's, the STEP header timestamp. No sheet, board or
  footprint uses KiCad's text variable `${CURRENT_DATE}`: it changes the
  exports every day, which two exports in a row do not show. KiCad's board STEP
  differs from one export to the next in more than its dates, so two exports
  are compared by what they describe: the number of solids is the same, the
  volumes differ by at most one part in a million, and the bounding boxes by
  at most 0.000001 mm. Print models are STEP and STL files; 3MF files are not
  made, because build123d writes new identifiers into them each time.
- **Released outputs and large files.** Of the outputs of a released
  revision, the text manufacturing outputs (Gerber, drill, bill of materials
  and placement files) are committed. STEP exports, print models and photos
  are attached to the release, and the repository keeps a list of them with
  their file names, sizes, SHA-256 digests and the commit and tool versions
  they were generated with. No large-file extension is used. Until the first
  revision is released, none of these outputs is committed; the change that
  releases it fixes where they are kept. The `files` step refuses the Gerber,
  drill, STEP and print files by their extensions; a bill of materials and a
  placement file are CSV files, which it cannot tell from other tables. Design
  sources and models are always committed. Creating a release, and ordering
  boards, parts or prints, are separate authorized actions.
- **Third-party models.** Reference models from other makers, such as the
  STEP model of the compute module, are listed in
  [`mechanical/third-party-models.toml`](mechanical/third-party-models.toml)
  with the address they were downloaded from, their SHA-256 and their license.
  Until a license is checked it is listed as `unchecked`, and the model is not
  committed.
- **Shared dimensions.** Board outlines, mounting holes, connector, button
  and port positions, the screen window and the key interface appear in both
  the board design and the models. Both are kept here and are checked against
  the same revision before either is released. The board design reaches the
  models as STEP or BREP exports from KiCad; outline changes go back to KiCad
  as DXF or SVG files imported in its editor.
- **Interfaces with the rest of casξ.** The pins, buses, voltage levels and
  timing that krepi's drivers use are stated in the design documentation of
  each module. The thermal design that krepi's temperature thresholds depend
  on is documented with the enclosure.

## Firmware

The firmware of the microcontrollers is a Cargo workspace under `firmware/`,
written in Rust on the [Embassy](https://embassy.dev) libraries. Its members
are the images, what they decide and the packets of their serial links:

| Directory | What it holds |
| --- | --- |
| [`firmware/injector/`](firmware/injector) | The image of the bench's key injector, for the RP2350 of a Raspberry Pi Pico 2: it connects the two packages below to the chip and to the libraries |
| [`firmware/injector-chip/`](firmware/injector-chip) | What the libraries leave out or get wrong on that chip: the watchdog, the reasons of a start, the pull-up, the report that waits, and the keyboard's descriptors. It reaches the registers through a trait, which the tests on the host replace |
| [`firmware/injector-logic/`](firmware/injector-logic) | What the key injector decides: sessions, reports, time limits and refusals |
| [`firmware/link/`](firmware/link) | The packets between the bench host and the key injector, for the firmware and the bench tool alike |

[The page of the key injector](docs/firmware/injector.md) describes the packets
and what the host has to do. The [requirements](docs/firmware/requirements.md)
state what the packets, the decisions and the code for the chip must keep to, and
the [contract](docs/firmware/contract.md) names the tests of each one.

**No image has run on a chip yet.** What the tests on the host cannot show is
listed in the contract. Before an image is written to a board, the rules under
[Images for boards](#images-for-boards) have to be met.

- **Code for the chip.** On the host, the program of an image is empty and its
  dependencies are left out, so the format, Clippy and test steps cover the
  workspace on any machine. Unsafe code is denied. Only the package of an image
  may lift that, for the modules of its board support that it names, with the
  reason beside it, and every place has a `SAFETY` comment. Code that writes
  registers names the section of the datasheet, or the line of the library,
  that it relies on. An image holds the start of the chip, its watchdog and the
  access to its peripherals. What the device does with them, in which order,
  within which time and what it refuses, is decided in a package without unsafe
  code that is tested on the host. Such a package has written requirements and a
  contract, contract tests with negative cases, and fuzz tests of what comes over
  a serial link. The fuzz tests make a fixed number of cases from a fixed seed
  with the other tests of the workspace.
- **Packages.** They come only from crates.io, in exact versions.
  [`firmware/allowed-crates.toml`](firmware/allowed-crates.toml) lists every
  package that Cargo resolves, with its version, its features, the license
  that kyto takes it under and whether its code can become part of an image;
  the `crates` step compares the list with Cargo's. A package in an image is
  under the MIT License, the Apache License 2.0 or the BSD 3-Clause License, and
  MIT is taken where it is offered; one that only runs during the build may
  also be under the Unicode License 3.0. A change of the list is reviewed like
  code.
- **Rust's own library.** Every image also links `core` and `compiler_builtins`,
  which Cargo does not name, so the list has them apart. `core` is under the MIT
  License, with tables of characters under the Unicode License 3.0;
  `compiler_builtins` is under the MIT License and the Apache License 2.0 with
  the LLVM exception. Their texts are in `firmware/licenses/`, for the version
  of Rust that the list names; a change of `rust-toolchain.toml` takes them
  again.
- **Other people's sources.** Before taking a file from another project, to
  copy or only to read, look up the license that its repository states. Do not
  read sources under a license of the GPL family, such as the AGPL, or without
  a stated license, and do not use existing keyboard firmware.
- **One-time programmable memory.** The firmware, the checks and the bench tool
  never write that of the RP2350, and no image turns on secure boot. The
  libraries hold functions and registers that could, so the `crates` step
  refuses a file of the firmware that holds one of their names, except in its
  documents, license texts, lock file and package list. The names were taken
  from the sources of the pinned versions; a change of version takes them again.
  The `firmware` step refuses an image whose header for the boot ROM says more
  than the kind of the program, since a version in it can make the boot ROM
  write this memory. It also reads the finished image and refuses one that holds
  the code by which the boot ROM finds its function for this memory, or the
  address of the registers that program it, and a program whose symbols name such
  a function. Two sample programs that do write
  it, in `xtask/otp-samples/`, are built each time, and the step fails unless
  both are refused. The step deletes what it built of them, and they must never be
  written to a board. All of this finds a slip. It cannot show that an image is
  unable to write the memory: an address can be put together while the program
  runs.
- **Two equal builds.** The `firmware` step builds every image in the working
  copy and in a copy of the tracked files in another directory. The ELF files,
  the UF2 files and the flat images, from the start of the flash to the end that
  the linker script gives, with zeros in the gaps, must be equal and must not
  name a directory of the machine.

### Images for boards

The manifest of a run says in `for_boards` whether its images may be written to
a board, and in `why_not` why they may not. They may when CI built them in this
repository from a commit on `main` or from a pull request whose branch is in this
repository. Those of a local build or of a fork may not. That is what the files
allow, not the authorization to do it.

- **Only images that CI built.** An image from a local build is never written to
  a board. Whoever writes one needs the authorization for it, which is given
  outside this repository. It names the version of the image, its digest and the
  label on the microcontroller. Another microcontroller needs another one, also for
  the same image.
  - What a run on a board is to prove needs the files of a run of the check on
    `main`.
  - To look for a fault, the files of a run on the head of a pull request will
    do, when its branch is one of this repository. What is seen with them is an
    observation, never evidence.
  - When the image on `main` after the merge has the same digest, the
    authorization still holds and the image counts as that of `main`. What was
    measured before the merge stays an observation, and is measured again when
    evidence is needed.
- **Two digests.** `manifest.json` gives several SHA-256 digests for each image.
  That of the UF2 file, `uf2.sha256`, is compared after the download and before
  anything is written. That of the flat image, `image.sha256`, is the one that
  the authorization names. The image works it out over the flash when it starts
  and gives it in its answer to `identify`, and that is compared with it after
  the writing.
- **Before writing.** Ask GitHub where the run comes from, and download its
  files by its number:

  ```sh
  gh api repos/casxi-lab/kyto/actions/runs/<run> --jq \
    '{event, head_branch, head_sha, conclusion, head: .head_repository.full_name}'
  gh run download <run> --repo casxi-lab/kyto \
    --name firmware-<commit>-<attempt> --dir <directory>
  cd <directory>
  shasum -a 256 injector.uf2
  ```

  GitHub has to name `casxi-lab/kyto` as `head`, the commit as `head_sha`, and
  `success`. The manifest alone does not show that, since a commit can change what
  is written into it. For evidence the `event` is `push` and the `head_branch` is
  `main`; with `pull_request` what is seen is an observation. Then check that
  `manifest.json` has `for_boards` and `clean` as `true` and the `commit` and
  `run` that were asked for, that its `image.sha256` is the one in the
  authorization, and that the digest printed is its `uf2.sha256`. The receipt of
  the same run, in the artifact `check-receipt-<commit>-<attempt>`, holds both
  digests too. The log does not: the digest that it shows is that of the archive
  that was uploaded. Where there is no `shasum`, `sha256sum` prints the same.

  Look at the label on the microcontroller: it is the one in the authorization.
  Ask the microcontroller for `identify` over the serial line as well, and note
  the version and the digest of the image that is on it, or that no answer came,
  as from a new one.
- **While writing.** Nothing but the computer that writes is plugged into the
  microcontroller: the boot ROM is a USB device of its own, and it turns the
  pull-up on without asking the firmware. Hold the BOOTSEL button while plugging
  it in, and copy the UF2 file to the drive that appears. The ELF file is for
  reading, since a tool that loads it can leave parts of the flash as they were.
- **After writing.** Before a board is connected, ask for `identify` over the
  serial line. The answer has to give the `version` of the image in the manifest,
  its `image.bytes` as the length and its `image.sha256`, and a state in which the
  pull-up is off and `faults` is zero. When it does not, or no answer comes, the
  writing counts as failed, and no board is connected.
- **`D+` of a key injector.** After each writing and before a board is connected,
  measure that `D+` is low from the power on, and stays so for at least ten
  seconds, while nobody gives `attach`: what the injector says of itself does not
  show a pin that is damaged. When `D+` is not low, no board is connected. For an
  image that this microcontroller has not had yet, measure all that
  [its page](docs/firmware/injector.md#what-to-measure-before-a-board-is-connected)
  says.
- **The record of a writing** holds the label on the microcontroller, the number of
  the run, the commit, the name of the file, both digests, what was on it before,
  what it answered afterwards, and where the measurement of `D+` is.
- **A copy of every image that was written.** GitHub deletes the files of a run
  after 90 days. Before that, copy all of them, with the manifest and the
  licenses, to a place outside this repository.
- **The first writing of all** ends the time in which version 1 of the serial link
  is still open to changes. The next change of this repository takes that sentence
  out of [LINK-R04](docs/firmware/requirements.md#link-r04) and what points to it.

The files of a run are:

| File | What it holds |
| --- | --- |
| `<image>.uf2` | What is copied to the drive that the boot ROM of the chip shows |
| `<image>.elf` | The linked program with its symbols |
| `manifest.json` | The commit, the run with its event and its repositories, the compiler, whether the images may be written to a board, and for each image its chip, its USB numbers with their limit, its size and the SHA-256 of the flat image, the UF2 file and the ELF file |
| `licenses.txt` | The license, with its text, of the parts of Rust's own library that every image links and of every package that an image can hold |

## Measurements and records

Measurements produce observations; they do not release a design.
[Measurements](docs/measurement.md) says how one is made by hand and gives the
form of its record: the object with its design revision and sample, the
software, the method with the instruments, the results with nominal and measured
values kept apart and what was not measured, and the sources.

Work on boards, batteries and supplies keeps to the
[safety page](docs/safety.md).

A successful boot does not show that a supply path carries full load. Until a
power circuit exists, the development boards run from a stable external
supply; battery capacity and runtime are fixed only after the consumption at
idle, under computation load, with the display and peripherals, and during
shutdown and wake has been measured. Consumption and temperatures measured on
the whole Raspberry Pi 5 do not stand for the Raspberry Pi Compute Module 5.
A measurement that needs a running Linux on a development board uses the
[reference environment](tools/reference-environment/README.md) and names its
version; its results do not stand for krepi's. Raw files of measurements taken
by hand, not by the bench tool, and photos are kept outside this repository:
each record names them by file name and SHA-256, and the repository holds the
summary tables.

## Mockups, prints and fit tests

The layout is verified with paper mockups and partial prints before any
enclosure is frozen; the three-dimensional fit is checked before the carrier
board is frozen; the enclosure is frozen only after fit tests with the actual
parts.

- **Mockup records** state the layout the mockup was made from, the nominal
  dimensions and their sources, and the dimensions measured on the mockup,
  kept apart from the nominal ones.
- **Print and fit-test records** state the model revision, the printed or
  bought parts used, the printer and material where a part is printed, the
  dimensions measured with their nominal values, and the result.

## Hardware-in-the-loop bench

The bench tool under `tools/` runs
[run plans](docs/bench/formats.md#run-plans) on a bench and writes their
[receipts](docs/bench/formats.md#receipts). It has drivers for the devices
of one bench, which [wiring a bench](#wiring-a-bench) describes, with a
Raspberry Pi 5 under test, and a simulated device for every role, on which
it runs its example; kyto has no bench hardware of its own yet, such as an
adapter board. From the repository root, this runs the example run plan on
the simulated devices of the example instance configuration and writes the
receipt and its public version into `tools/target/example-run`, a directory
that must not exist yet:

```sh
cargo run --locked --release --manifest-path tools/Cargo.toml -- run \
  --plan tools/examples/run-plan.toml \
  --instance tools/examples/instance.toml \
  --payload-root tools/examples/payload \
  --out tools/target/example-run
```

Its exit status is 0 for `PASS`, 1 for `FAIL`, 2 for a usage or input error
or a receipt that cannot be written, with no receipt left, 3 for
`BENCH FAULT`, 4 for a run refused before any power command, 5 when the
receipt was written but its public version was refused or cannot be written,
101 when the tool stopped on an error of its own, and 130 when SIGINT,
SIGTERM or SIGHUP stopped a run on a bench of real devices after the run
opened the bench, with no receipt left in either case; one that comes before
then ends the process as the signal does by default. A run acts on an
interrupt within 100 ms while it reads the console, and otherwise when the
step under way ends: the longest steps wait the off interval of the board
description, the `ready_timeout_ms` of the console or of the capture device, a
confirmation timeout or, before a power off, the injector's `link_timeout_ms`,
and a relay command whose port never sends its frame does not end, as
[wiring a bench](#wiring-a-bench) says. The cold boot under way is then
switched off and confirmed as usual, which takes up to `off_timeout_ms`, and
the supply is switched off once more, whose readings take up to another
`off_timeout_ms`; each power command adds about 400 ms of relay timing, a
wait of 250 ms before its frame and 150 ms after it.

The [bench self-test](tools/self-test/README.md) is a payload for the
Raspberry Pi 5 and a run plan that show that a bench works; its README lists
the files that a bench pins for it and the command that runs it.

Two more commands use a bench without a run, and write no receipt; with
the instance configuration, plan, payload root and entry of a bench in
place of the placeholders, they run as:

```sh
cargo run --locked --release --manifest-path tools/Cargo.toml -- power-off \
  --instance <file>
cargo run --locked --release --manifest-path tools/Cargo.toml -- publish \
  --plan <file> --instance <file> --payload-root <dir> --entry <name>
```

`power-off` switches the supply off once and waits for readings to confirm
it. Its exit status is 0 when they did, 2 for a usage or input error, 3 for
`BENCH FAULT`, when they did not or a device failed, and 101 for an error of
the tool; an interrupt does not stop it. It takes no lock, so it also cuts a
run or a publication that holds the bench, and says so first: that run's
receipt does not show the power off, is no evidence and is discarded. Such a
run or publication also holds the meter's USB bridge, exclusively on macOS,
so `power-off` then still sends its power off but cannot confirm it and
exits with 3; run `power-off` again once that run has ended to confirm the
supply off. `publish` checks the payload of one entry, stages it and checks
the staged copy as a run does, then, without a power command, makes it the
generation that the board is served, only while readings confirm the supply
off, and checks the copy that the board is served. Its exit status is 0 when
it published, 2 for a usage or input error, 3 for `BENCH FAULT`, when the
meter failed before the switch, the switch failed, or the served copy could
not be read or differs, 4 when a payload check failed, the TFTP directory
could not be staged, as when another run or publication holds it or a write
failed, or readings did not confirm the supply off, 101 for an error of the
tool and 130 for an interrupt before the switch; with 2, 4 and 130 the board
is served what it was served before. `publish` relies on readings alone to
tell that the board is off, so when its state is unknown, run `power-off`
first.
[The formats page](docs/bench/formats.md) describes the commands, the files
they read and write, and every rule of a verdict.

The tool drives a bench through nine device interfaces, each with a simulated
device. Four have a driver for one real device: power commands; a reading of
the supply from a device of its own, which confirms power-on and power-off; the
serial console, whose bytes are kept exactly as received; and payload delivery
to the directory that the board reads over TFTP. Every time, wait and timeout
of a run comes from a clock that the bench provides. The simulated devices
share a simulated clock, so a run on them waits
for nothing in real time and gives the same times in every run. On a bench,
the clock is the monotonic clock of the host, started when the bench opens,
which does not run while the host sleeps. Its times are in nanoseconds, but
the console stamps each chunk when it arrives on the host, after the
adapter's own buffering, so a stamp can be later than the board wrote the
bytes, and every byte of a chunk has the same stamp.

The other five have no driver yet: the signals that choose how the board boots;
the loader that hands it a payload over USB; the key presses that the bench
injects as a USB keyboard; the capture of the board's display; and the samples
of the supply during a cold boot.
[Run plans of version 2](docs/bench/formats.md#run-plans-of-version-2) use them
on simulated devices, and a bench of real devices that names one is refused
before anything is powered. They only report what happened, such as whether and
when the board took a key report, or a frame with its number and time; the
rules of a verdict judge it. What a driver has to keep to is in the
documentation of [the interfaces](tools/kyto-bench/src/device.rs).

### Wiring a bench

Wire a bench with its supply unplugged at the wall. Every device, model and
connection is listed in the bench's instance configuration, and a change of
any of them is a new bench hardware revision.

- **Supply and relay.** An LCUS-1 USB relay module, powered and commanded
  by the bench host over its USB serial port (a CH340 at 9600 baud, 8 data
  bits, no parity, 1 stop bit), switches the board's supply. Its COM and NO
  contacts are in series with the VBUS conductor between a USB-C supply and
  the board; ground, CC and every other conductor pass through unswitched,
  so USB-C negotiation and the ground stay connected. Never cut only one of
  several parallel conductors. The relay's state is never read back, and
  its reply confirms nothing. The tool waits without a bound for the port
  to send a command's frame, and a signal does not end that wait: a relay
  port that never sends it holds the command, and the run, until the
  process is killed.
- **Confirmation.** A TI INA228 power monitor on an Adafruit 5832 board
  reads the supply voltage on the board side of the relay. Its 15 mΩ shunt
  is in the VBUS conductor between the relay and the board, VIN+ to the
  relay's NO contact and VIN− to the board, through its screw terminals
  rather than its header pins; its VBUS pin is joined to VIN+, by its VBUS
  solder jumper or by a short wire, so that it reads the voltage at VIN+;
  and its GND is wired to the board's ground. A Microchip MCP2221A USB
  bridge, such as an Adafruit 4471, powers it and reads it from the bench
  host at its default address 0x40. Connect only that one bridge: the tool
  opens the one bridge of the host.
- **Console.** A USB serial adapter at 3.3 V TTL, such as one with an FTDI
  FT232R, is connected to the board's debug UART: its TX to the board's RX,
  its RX to the board's TX, and ground to ground. Its VCC is not connected.
  The line settings are those of the board description.
- **Delivery.** The bench host serves the payload over TFTP from a
  directory that holds a link named after the path prefix of the instance
  configuration. The board's bootloader boots from the network with that
  server and prefix, and writes its log to the debug UART.
- **Board.** Keep no bootable storage, such as an SD card, in the board
  unless a run plan needs it: when the network boot fails, the firmware
  boots from it, and whatever it holds then runs unattended. Jumpers and
  fixtures on the board are part of the bench, such as GPIO17 (header pin
  11) joined to GPIO27 (header pin 13) through 1 kΩ. Join two GPIO pins
  only through a series resistor, so that a payload that drives both as
  outputs at opposite levels cannot short them.

The console adapter is powered by the host and holds the board's RX line
high while the supply is off, which can feed a voltage back into the board
and keep the supply reading above zero after a power off. Measure it before
setting the off threshold.

A run takes every chunk that the console holds before it sends a step, but
output that is still on its way to the host at that moment is recorded
after the send and can be read as the step's response. A step's `expect`
should therefore match only output that its send causes.

### Instance configuration and thresholds

Start a bench's instance configuration from
[the template](tools/templates/instance.toml);
[the example of a bench](tools/examples/bench-instance.toml) shows the
connections of one with a GPIO loopback. Keep it, with the bench's receipts,
in the bench's private instance, outside this repository. Generate its salt
once with `openssl rand -hex 16`, and fill in this machine's settings of
each device, which
[the formats page](docs/bench/formats.md#local-settings) lists.

Set `[confirmation]` from readings of the supply voltage at the board side
of the relay taken with a multimeter, both with the supply off and the
console adapter connected, and with the supply on: the on threshold below
the lowest reading with the supply on, such as 4.5 V when every such
reading is at least 4.75 V, and the off threshold above the highest reading
with the supply off, by a margin such as 0.5 V. When the off threshold
would not stay at or below half of the on threshold, the supply voltage
cannot tell the two states apart on that bench, and the wiring must change,
for example by a series resistor in the adapter's TX line.

After any change to the meter's wiring or to its bridge, repeat the check
with a multimeter in both states before relying on `power-off` or
`publish`: a fault in the meter's wiring can read as off while the board is
on, and `publish` switches on readings alone.

### Rules of the tool and the bench

The rules below apply to the tool now and to the hardware from the first
change that adds it.

- **Tool.** The bench tool is written in Rust and kept under `tools/`, in a
  Cargo workspace with its own `Cargo.lock`: `kyto-bench-core`, a library
  without input or output that reads and writes the formats and holds every
  rule that decides a check or a verdict; `kyto-bench-os`, the serial ports,
  the interrupt signals and the system clock, the one member that may use
  unsafe code and `libc`, whose serial transport is copied from krepi as the
  [porting record](PORTING.md) lists; `kyto-bench`, the devices, the flow
  of a run and the three commands, which reaches the meter's USB bridge
  through the `hidapi` crate, whose bundled C library its build compiles on
  macOS; and `kyto-self-test`, in `tools/self-test/`, which writes the
  kernel of the bench self-test from its instruction words. The same workspace
  holds `kyto-reference-environment`, in `tools/reference-environment/`, which
  is not part of the tool: it checks the disks of the reference environment.
  External dependencies come only from crates.io and are pinned to exact
  versions. The tests of `kyto-bench` also use `firmware/link`, the packets of
  the key injector, from the workspace of the firmware.
  The tool does not depend on any one bench or on the system under test:
  what it knows of a board is in the board's
  [description](docs/bench/formats.md#board-descriptions), and what
  it knows of a bench is in the bench's instance configuration.
- **Instance configuration.** A bench's own configuration, such as addresses,
  relay channels, local paths and credentials, is kept outside this
  repository. The repository holds templates and examples only: the
  [instance configuration template](tools/templates/instance.toml) and the
  [example of a bench](tools/examples/bench-instance.toml) of real devices,
  which hold no salt and none of a machine's settings, and the
  [example instance configuration](tools/examples/instance.toml) of
  simulated devices, whose salt is published, so that no bench may use it.
- **Safety.** Power-on and power-off are each confirmed by readings of the
  supply, never by the relay's own reply. A run switches the supply off and
  waits for readings to confirm it before the first cold boot and after every
  cold boot that started, one that failed or faulted too, and its receipt
  records the commands and the readings; a run that a fault ends before
  readings confirmed the last power off, and a run that stops on an error of
  the tool or an interrupt, switch the supply off once more and say whether
  readings confirmed it. Operations that write firmware, EEPROM contents or
  storage media are off by default: a run refuses a payload file that the
  board description lists as letting the firmware make such a write, before
  anything is staged or powered, unless its run plan entry enables that class
  of write explicitly. An enable is needed for a write but does not authorize
  one; that is decided outside the tool.
- **Receipts.** A receipt records the tool revision, the bench hardware
  revision, the digest of every payload file, the commands sent, the console
  transcript and every observation, with checks and verdicts. The tool writes
  it with a [public version](docs/bench/formats.md#public-versions) that
  hides the values that identify the board, the network or the bench.
  Receipts are written by the tool and never edited by hand, and their
  verdicts can be [derived again](docs/bench/formats.md#re-deriving-verdicts)
  from what they record. A receipt of a run on simulated devices, or of a
  tool whose commit is unknown or whose working tree had changes, is not
  evidence. When the tool or the bench hardware changes, results that depend
  on it are taken again. A receipt of a run on a bench is kept with the
  bench's private instance, outside this repository, and a record names it
  by its commit and SHA-256. The tool never deletes a published generation
  of the TFTP directory, so whoever runs the bench removes old ones from
  `releases/` by hand, never the one that the link names.
- **Tests.** The rules that decide a verdict, check an image digest and power
  a board off after a failure need written requirements and a contract,
  contract tests with negative cases, and fuzz tests on untrusted input such
  as console transcripts. Their [requirements](docs/bench/requirements.md)
  and [contract](docs/bench/contract.md) are written: the contract names the
  rules, the functions that apply them and the tests of each requirement, a
  negative one among them, and a test of the `tools` workspace checks it
  against the code and the tests. Fuzz tests of the parsing of console
  transcripts, run plans and receipts run with the other tests of the
  workspace, and the contract lists the tests that remain as
  [open obligations](docs/bench/contract.md#open-obligations). The rest of
  the tool is tested on the host against simulated devices, on which the
  tests run the example run plan and the other commands through the command
  line, and its drivers: those of the relay and the console on
  pseudo-terminals, with a clock that the test moves, that of the meter on
  a simulated USB bridge and INA228, and that of the TFTP directory in
  temporary directories; no test opens a real device. A bench self-test
  shows only that a bench works.
- **Bench hardware.** Adapter boards, fixtures and other bench parts keep
  their design files under `bench/` and follow the rules for design files and
  records above.

Electrical results, design rule checks, power-flow results, dimension checks,
interference checks, print checks, fit tests and bench checks are recorded
separately; one never stands for another. A record never reports a physical
result that was not observed. Joint tests of the hardware with the real
system belong to krepi.

## Commit messages

Commit messages use English Conventional Commits with a header of at most 72
characters, for example `docs(scope): describe the fit tests`, and a blank
line between the header and the body, since Git reads the whole first
paragraph as the subject. Characters are counted, not bytes. The accepted
types are `feat`, `fix`, `docs`, `style`, `refactor`, `perf`, `test`,
`build`, `ci`, `chore` and `revert`. Headers that Git writes itself, which
start with `Merge `, `Revert `, `Reapply `, `fixup! `, `squash! ` or `amend! `,
are accepted as they are. The `commits` step of the check applies the same
rules to the commits of a branch. Do not bypass the hook or change global Git
configuration.

## Documentation

Documentation and comments are English and written for a person who builds,
checks or uses the device. A document states what a part does, its limits,
and commands that actually run. Nothing is described as existing or working
before it does.

Mathematics in Markdown is written in LaTeX. Inline formulas are written as
`$...$` on one line, without a backslash followed by ASCII punctuation and
without any of `* | < > & ~`; display formulas go in a fenced block with the
info string `math`, never inside a list item, and `$$` is not used. Commands,
program input and output, identifiers, file paths, pin and signal names and
option values keep code formatting.

[Scope](docs/scope.md) describes the complete target scope of kyto, one row
per part, with its status. When work on a part produces design files, models,
programs or records, the same change links them from the part's row and
updates its status.

Plans and their records belong to the project's coordination records, kept
outside this repository: milestone and task numbers, proposal and decision
numbers, capability and interface codes, stage codes, agent narratives, review
histories, evidence ledgers, supplier quotes, prices and lead times. No
document or comment here uses them. A document states the technical content:

- an item that does not exist yet is named by the part, module or file that
  will hold it and marked planned;
- a limit that waits for other work states the condition that lifts it;
- a decision is stated as the rule it made and where the rule applies.

Requirement ids such as `VERD-R01`, `PROV-R01` and `POWER-R01` are labels of
the requirements of the bench tool in
[its requirements](docs/bench/requirements.md), and `LINK-R01`, `INJ-R01` and
`CHIP-R01` of those of the firmware in [its own](docs/firmware/requirements.md).
They are not plan numbers, and documents, comments and tests may use them.

## License

kyto uses two licenses, chosen by path. Every file under `tools/`, `xtask/`,
`firmware/`, `.githooks/`, `.github/` and `.cargo/`, and
`rust-toolchain.toml`, is released under the [MIT License](LICENSE-MIT); the
bench tool is under `tools/`. The license texts of other projects in
`firmware/licenses/` are theirs. Every other file, including the design files,
models, bills of materials, manufacturing outputs, exports, print models, the
bench hardware under `bench/`, the measurement, mockup and fit-test records,
the README and the other documentation, is released under the CERN Open
Hardware Licence Version 2 – Permissive
([LICENSE-CERN-OHL-P-2.0](LICENSE-CERN-OHL-P-2.0)).

The copyright holders are the casξ Authors, listed in [AUTHORS](AUTHORS).
Contributions are accepted under the license of the path they are made in.
