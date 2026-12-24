//! The firmware step: builds every image of `firmware/` twice, in two
//! directories, and shows that both builds are the same, byte for byte.
//!
//! # Rules
//!
//! 1. One build takes the files in place, the other a copy of the tracked files
//!    in a directory with a longer name, each with its own target directory.
//!    The ELF files, the flat images and the UF2 files are equal.
//! 2. No file holds the path of a directory of the machine: of the repository,
//!    of the copy, of Cargo, of the toolchain or of the user.
//! 3. The flat image runs from the start of the flash to the symbol [`END`] of
//!    the linker script, with zeros where no segment lies ([`crate::elf`]). Its
//!    first 4 KiB hold the header that the boot ROM of the chip looks for, and
//!    no other header follows, so that the image is what the boot ROM starts.
//! 4. Taken apart again, the UF2 file gives the flat image.
//! 5. The flat image and the symbols of the program hold no trace of code that
//!    writes the one-time programmable memory of the RP2350 ([`crate::traces`]). Two programs that do write it,
//!    [`SAMPLES`], are built like the image, and both this rule and the words of
//!    the crates step refuse each of them; else the step fails.
//!
//! The files of a run stay in [`RESULTS`], with a manifest of their digests and
//! the texts of the licenses. The step shows that a build can be repeated on
//! this machine. It does not run the image, and it says nothing about another
//! kind of machine. Settings in Cargo's own directory count for both builds.

use std::ffi::{OsStr, OsString};
use std::fs;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Value as Json, json};
use sha2::{Digest, Sha256};

use crate::check::{Cmd, Facts, cargo};
use crate::crates;
use crate::elf::Elf;
use crate::receipt::{Environment, GitState, Tools};
use crate::repo::{Entry, Tree};
use crate::traces;
use crate::uf2;

/// The directory of the workspace.
pub const WORKSPACE: &str = "firmware";

/// The directory of the images and their manifest, which CI uploads.
pub const RESULTS: &str = "artifacts/firmware";

/// The directory of the copy and of the target directories.
const WORK: &str = "xtask/target/firmware";

/// Programs that write the one-time programmable memory, one for each way that
/// rule 5 knows. Each is built in place of the first image's `main.rs`, in the
/// copy of the workspace, and stays there.
const SAMPLES: [&str; 2] = ["xtask/otp-samples/registers.rs", "xtask/otp-samples/rom.rs"];

/// The version of the format of the manifest.
const FORMAT: u32 = 1;

/// The symbol at the end of an image.
const END: &str = "__flash_binary_end";

/// What the end of an image is a multiple of: the linker script of
/// `cortex-m-rt` rounds the flash up to it, for a section after the
/// initialized data that is empty here (`.gnu.sgstubs`).
const END_ALIGN: u32 = 32;

/// What distinguishes the chips.
pub struct Chip {
    pub name: &'static str,
    /// The flash of the board, at the address where the program runs.
    flash: Range<u32>,
    /// The family in a UF2 file.
    family: u32,
    /// The words of the header that the boot ROM looks for.
    header: [u32; 5],
}

/// The RP2350 on its Arm cores, with the 4 MiB of flash of a Raspberry Pi
/// Pico 2. The header says that the image is a program for the secure state of
/// these cores, and holds nothing else: no version for the protection against
/// older images, which the boot ROM of a chip with secure boot would write to
/// one-time programmable memory (sections 5.1.11 and 5.9.2.1 of the datasheet).
static RP2350: Chip = Chip {
    name: "RP2350",
    flash: 0x1000_0000..0x1040_0000,
    family: 0xe48b_ff59,
    header: [0xffff_ded3, 0x1021_0142, 0x0000_01ff, 0, 0xab12_3579],
};

/// An image: a program of the workspace for one chip.
pub struct Image {
    /// The name of its package and of the program.
    pub name: &'static str,
    pub target: &'static str,
    pub chip: &'static Chip,
}

/// Every image.
pub static IMAGES: [Image; 1] = [Image {
    name: "injector",
    target: "thumbv8m.main-none-eabihf",
    chip: &RP2350,
}];

/// Clippy on the code of each image that is compiled only for its chip.
pub fn clippy() -> Vec<Cmd> {
    IMAGES
        .iter()
        .map(|image| Cmd {
            program: cargo(),
            args: [
                "clippy",
                "--locked",
                "--manifest-path",
                "firmware/Cargo.toml",
                "--package",
                image.name,
                "--target",
                image.target,
                "--",
                "-D",
                "warnings",
            ]
            .map(str::to_string)
            .to_vec(),
        })
        .collect()
}

/// The files of one image.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Product {
    elf: Vec<u8>,
    image: Vec<u8>,
    uf2: Vec<u8>,
}

/// The directories whose paths a build could write into its files.
struct Machine {
    root: PathBuf,
    cargo_home: PathBuf,
    sysroot: PathBuf,
    home: Option<PathBuf>,
}

/// The firmware step. The digests become facts.
pub fn run(root: &Path, facts: &mut Facts) -> Result<(), String> {
    let results = root.join(RESULTS);
    remove(&results)?;
    let machine = Machine::read(root)?;
    let work = root.join(WORK);
    let copy = work
        .join("a-copy-in-a-directory-with-a-longer-name")
        .join(WORKSPACE);
    let tree = Tree::load(root)?;
    copy_workspace(&tree, &copy)?;
    let mut products = Vec::new();
    for image in &IMAGES {
        let product = |source: &Path, target: &str| {
            let target = work.join(target);
            // What an earlier run left could hide a difference.
            remove(&target)?;
            Product::of(build(image, source, &target, &machine)?, image.chip)
        };
        let named = |problem: String| format!("{}: {problem}", image.name);
        let first = product(&root.join(WORKSPACE), "first").map_err(named)?;
        let second = product(&copy, "second").map_err(named)?;
        same(&first, &second).map_err(named)?;
        machine.no_paths(&first, &copy).map_err(named)?;
        no_traces(&first, image.chip).map_err(named)?;
        for (kind, bytes) in first.files() {
            facts.push((format!("{} {kind} sha256", image.name), digest(bytes)));
        }
        facts.push((
            format!("{} bytes", image.name),
            first.image.len().to_string(),
        ));
        products.push((image, first));
    }
    for sample in SAMPLES {
        let text = tree
            .text(sample)
            .ok_or_else(|| format!("{sample}: is not a tracked text file"))?;
        let image = &IMAGES[0];
        let program = copy.join(image.name).join("src/main.rs");
        fs::write(&program, text)
            .map_err(|error| format!("cannot write {}: {error}", program.display()))?;
        let elf = build(image, &copy, &work.join("second"), &machine)?;
        refused(text, &Product::of(elf, image.chip)?, image.chip)
            .map_err(|problem| format!("{sample}: {problem}"))?;
    }
    fs::create_dir_all(&results).map_err(|error| format!("cannot create {RESULTS}: {error}"))?;
    let mut images = Vec::new();
    for (image, product) in products {
        images.push((image, version(&tree, image)?, product));
    }
    let write = |name: &str, bytes: &[u8]| {
        fs::write(results.join(name), bytes)
            .map_err(|error| format!("cannot write {RESULTS}/{name}: {error}"))
    };
    for (image, _, product) in &images {
        write(&format!("{}.elf", image.name), &product.elf)?;
        write(&format!("{}.uf2", image.name), &product.uf2)?;
    }
    let manifest = manifest(
        &GitState::read(root),
        &Environment::read(),
        &Tools::read(root),
        &images,
    );
    write("manifest.json", manifest.as_bytes())?;
    write("licenses.txt", licenses(root)?.as_bytes())?;
    println!("images written to {RESULTS}");
    Ok(())
}

impl Product {
    /// The files of the program `elf` for `chip`, checked by rules 3 and 4.
    fn of(elf: Vec<u8>, chip: &Chip) -> Result<Product, String> {
        let program = Elf::parse(&elf)?;
        let image = program.flat(chip.flash.clone(), program.symbol(END)?, END_ALIGN)?;
        check_header(&image, &chip.header)?;
        let uf2 = uf2::write(&image, chip.flash.start, chip.family);
        let (address, mut bytes) = uf2::read(&uf2, chip.family)?;
        let rest = bytes.split_off(image.len().min(bytes.len()));
        if address != chip.flash.start || bytes != image || rest.iter().any(|&byte| byte != 0) {
            return Err("the UF2 file does not give the flat image".to_string());
        }
        Ok(Product { elf, image, uf2 })
    }

    fn files(&self) -> [(&'static str, &[u8]); 3] {
        [
            ("image", &self.image),
            ("uf2", &self.uf2),
            ("elf", &self.elf),
        ]
    }
}

/// Rule 3 for the header: it is in the first 4 KiB, at a multiple of four
/// bytes, and its first word is nowhere else in the image.
fn check_header(image: &[u8], header: &[u32; 5]) -> Result<(), String> {
    let header: Vec<u8> = header.iter().flat_map(|word| word.to_le_bytes()).collect();
    let starts: Vec<usize> = (0..image.len())
        .step_by(4)
        .filter(|&at| image[at..].starts_with(&header[..4]))
        .collect();
    match starts[..] {
        [] => Err("has no header for the boot ROM".to_string()),
        [at] if at + header.len() > 4096 => Err(format!(
            "has its header for the boot ROM at byte {at}, after the first 4 KiB"
        )),
        [at] if !image[at..].starts_with(&header) => Err(format!(
            "has another header for the boot ROM than a plain program, at byte {at}"
        )),
        [_] => Ok(()),
        _ => Err(format!(
            "has several headers for the boot ROM, at the bytes {starts:?}"
        )),
    }
}

/// Rule 1: whether two builds gave the same files.
fn same(first: &Product, second: &Product) -> Result<(), String> {
    for ((kind, one), (_, other)) in first.files().into_iter().zip(second.files()) {
        if one != other {
            let at = one.iter().zip(other).position(|(a, b)| a != b);
            return Err(format!(
                "two builds gave different {kind} files: {} and {} bytes, first different at byte {}",
                one.len(),
                other.len(),
                at.unwrap_or(one.len().min(other.len()))
            ));
        }
    }
    Ok(())
}

impl Machine {
    fn read(root: &Path) -> Result<Machine, String> {
        let home = std::env::home_dir().filter(|home| home.parent().is_some());
        let cargo_home = std::env::var_os("CARGO_HOME")
            .filter(|path| !path.is_empty())
            .map(PathBuf::from)
            .or_else(|| home.as_ref().map(|home| home.join(".cargo")))
            .ok_or("cannot find the directory of Cargo")?;
        let output = Command::new("rustc")
            .args(["--print", "sysroot"])
            .current_dir(root)
            .output()
            .map_err(|error| format!("cannot run rustc: {error}"))?;
        let sysroot = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if sysroot.is_empty() {
            return Err("rustc names no directory of the toolchain".to_string());
        }
        Ok(Machine {
            root: root.to_path_buf(),
            cargo_home,
            sysroot: sysroot.into(),
            home,
        })
    }

    /// The flags that put fixed names in the place of the paths that the
    /// compiler writes, for a build of `source` in `target`. Of several that
    /// fit, the compiler takes the last one.
    fn flags(&self, source: &Path, target: &Path) -> OsString {
        let names = [
            (self.cargo_home.as_path(), "/cargo"),
            (self.sysroot.as_path(), "/rust"),
            (target, "/kyto/target"),
            (source, "/kyto/firmware"),
        ];
        let mut flags = OsString::new();
        for (path, name) in names {
            if !flags.is_empty() {
                // What Cargo takes between two flags.
                flags.push("\u{1f}");
            }
            flags.push("--remap-path-prefix=");
            flags.push(path);
            flags.push("=");
            flags.push(name);
        }
        flags
    }

    /// Rule 2 on the files of a build.
    fn no_paths(&self, product: &Product, copy: &Path) -> Result<(), String> {
        let paths = [&self.root, &self.cargo_home, &self.sysroot]
            .into_iter()
            .chain(&self.home)
            .map(PathBuf::as_path)
            .chain([copy]);
        for path in paths {
            for (kind, bytes) in [("elf", &product.elf), ("image", &product.image)] {
                if holds(bytes, path.as_os_str()) {
                    return Err(format!(
                        "the {kind} file names the directory {} of this machine",
                        path.display()
                    ));
                }
            }
        }
        Ok(())
    }
}

fn holds(bytes: &[u8], path: &OsStr) -> bool {
    let path = path.as_encoded_bytes();
    bytes.windows(path.len()).any(|window| window == path)
}

/// Whether a variable of the environment changes how Cargo builds. The build
/// starts without these.
fn changes_builds(name: &str) -> bool {
    const NAMES: [&str; 7] = [
        "CARGO_ENCODED_RUSTFLAGS",
        "CARGO_INCREMENTAL",
        "RUSTC",
        "RUSTC_BOOTSTRAP",
        "RUSTC_WORKSPACE_WRAPPER",
        "RUSTC_WRAPPER",
        "RUSTFLAGS",
    ];
    const STARTS: [&str; 4] = [
        "CARGO_BUILD_",
        "CARGO_PROFILE_",
        "CARGO_TARGET_",
        "CARGO_UNSTABLE_",
    ];
    NAMES.contains(&name) || STARTS.iter().any(|start| name.starts_with(start))
}

/// Rule 5 for an image.
fn no_traces(product: &Product, chip: &Chip) -> Result<(), String> {
    let mut traces = traces::find(&product.image, chip.flash.start);
    let symbols = Elf::parse(&product.elf)?.symbols;
    traces.extend(traces::names(symbols.iter().map(|(name, _)| name.as_str())));
    if traces.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "seems to write the one-time programmable memory:\n{}",
            traces.join("\n")
        ))
    }
}

/// Rule 5 for a sample with the source `text`: both checks refuse it.
fn refused(text: &str, product: &Product, chip: &Chip) -> Result<(), String> {
    if crates::one_time_words(text).is_empty() {
        return Err("the check of the sources does not refuse this program".to_string());
    }
    if no_traces(product, chip).is_ok() {
        return Err("the check of the images does not refuse this program".to_string());
    }
    Ok(())
}

/// Builds `image` from the workspace at `source` in the directory `target` and
/// gives the linked program.
fn build(
    image: &Image,
    source: &Path,
    target: &Path,
    machine: &Machine,
) -> Result<Vec<u8>, String> {
    let mut command = Command::new(cargo());
    for (name, _) in std::env::vars_os() {
        if name.to_str().is_some_and(changes_builds) {
            command.env_remove(name);
        }
    }
    command
        .args(["build", "--locked", "--release", "--target", image.target])
        .args(["--package", image.name, "--manifest-path"])
        .arg(source.join("Cargo.toml"))
        .arg("--target-dir")
        .arg(target)
        .env("CARGO_ENCODED_RUSTFLAGS", machine.flags(source, target))
        .current_dir(&machine.root);
    println!("building {} in {}", image.name, source.display());
    let status = command
        .status()
        .map_err(|error| format!("cannot run cargo build: {error}"))?;
    if !status.success() {
        return Err(format!("cargo build exited with {status}"));
    }
    let program = target.join(image.target).join("release").join(image.name);
    fs::read(&program).map_err(|error| format!("cannot read {}: {error}", program.display()))
}

/// The tracked files of the workspace, with their paths in it.
fn workspace_files(tree: &Tree) -> impl Iterator<Item = (&str, &[u8])> {
    tree.entries().filter_map(|(path, entry)| match entry {
        Entry::File(bytes) => {
            let path = path.strip_prefix(WORKSPACE)?.strip_prefix('/')?;
            Some((path, bytes.as_slice()))
        }
        Entry::Symlink | Entry::Submodule => None,
    })
}

/// Writes the tracked files of the workspace to the new directory `copy`, so
/// that a build that needs an untracked file fails there.
fn copy_workspace(tree: &Tree, copy: &Path) -> Result<(), String> {
    remove(copy)?;
    for (path, bytes) in workspace_files(tree) {
        let to = copy.join(path);
        to.parent()
            .map_or(Ok(()), fs::create_dir_all)
            .and_then(|()| fs::write(&to, bytes))
            .map_err(|error| format!("cannot write {}: {error}", to.display()))?;
    }
    Ok(())
}

fn remove(directory: &Path) -> Result<(), String> {
    match fs::remove_dir_all(directory) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
            Err(format!("cannot remove {}: {error}", directory.display()))
        }
        _ => Ok(()),
    }
}

fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// The version of the package of an image, which the image reports.
fn version(tree: &Tree, image: &Image) -> Result<String, String> {
    let path = format!("{WORKSPACE}/{}/Cargo.toml", image.name);
    let text = tree
        .text(&path)
        .ok_or_else(|| format!("{path}: is not a tracked text file"))?;
    let manifest: toml::Table = text.parse().map_err(|error| format!("{path}: {error}"))?;
    let version = manifest.get("package").and_then(|it| it.get("version"));
    let version = version.and_then(toml::Value::as_str);
    version
        .map(str::to_string)
        .ok_or_else(|| format!("{path}: gives the package no version of its own"))
}

/// The manifest of the images: which commit, run and toolchain gave them,
/// whether they may be written to a board, and their sizes and digests.
fn manifest(
    git: &GitState,
    environment: &Environment,
    tools: &Tools,
    products: &[(&Image, String, Product)],
) -> String {
    let github = |name: &str| {
        let value = environment.github.iter().find(|(found, _)| *found == name);
        value.and_then(|(_, value)| value.as_deref())
    };
    let images: Vec<Json> = products
        .iter()
        .map(|(image, version, product)| {
            json!({
                "name": image.name,
                "version": version,
                "chip": image.chip.name,
                "target": image.target,
                "address": format!("{:#010x}", image.chip.flash.start),
                "image": { "bytes": product.image.len(), "sha256": digest(&product.image) },
                "uf2": file(image, "uf2", &product.uf2),
                "elf": file(image, "elf", &product.elf),
            })
        })
        .collect();
    let run = github("GITHUB_RUN_ID");
    // Only images that CI built from a commit may be written to a board.
    let why_not = match (run, git.clean) {
        (None, _) => Some("no run of CI built these files"),
        (_, Some(true)) => None,
        _ => Some("the working copy may differ from the commit"),
    };
    let manifest = json!({
        "format": FORMAT,
        "commit": git.commit,
        "clean": git.clean,
        "run": { "id": run, "attempt": github("GITHUB_RUN_ATTEMPT") },
        "rustc": tools.rustc,
        "for_boards": why_not.is_none(),
        "why_not": why_not,
        "images": images,
    });
    format!("{manifest:#}\n")
}

fn file(image: &Image, extension: &str, bytes: &[u8]) -> Json {
    json!({
        "file": format!("{}.{extension}", image.name),
        "bytes": bytes.len(),
        "sha256": digest(bytes),
    })
}

/// The licenses of what an image can hold of other people's code: the parts of
/// Rust's own library that every program links, and the packages.
fn licenses(root: &Path) -> Result<String, String> {
    let mut text = String::from(
        "What an image of kyto's firmware can hold of other people's code: parts of Rust's\n\
         own library, and packages from crates.io. Each one stands here with the license\n\
         that kyto takes it under. The code of kyto itself is under the MIT License.\n",
    );
    for part in crates::licensed(root)? {
        text.push_str(&format!(
            "\n{}\n{} {}: {}\n\n{}\n",
            "=".repeat(72),
            part.name,
            part.version,
            part.license,
            part.text.trim_end()
        ));
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::elf::tests::write as write_elf;

    /// A program for the RP2350 with a vector table of 16 bytes, then `after`,
    /// then a header, and `end` bytes of code.
    fn program(after: usize, header: &[u32], end: usize) -> Vec<u8> {
        let mut bytes = vec![0x11; 16 + after];
        bytes.extend(header.iter().flat_map(|word| word.to_le_bytes()));
        bytes.extend(vec![0x22; end]);
        let end = RP2350.flash.start + (bytes.len() as u32).next_multiple_of(END_ALIGN);
        write_elf(&[(RP2350.flash.start, &bytes[..])], &[(END, end)])
    }

    fn problem(elf: Vec<u8>) -> String {
        Product::of(elf, &RP2350).expect_err("the program is wrong")
    }

    #[test]
    fn a_program_that_writes_the_one_time_memory_is_refused_twice() {
        let writes = Product::of(program(0, &RP2350.header, 0), &RP2350).unwrap();
        assert_eq!(no_traces(&writes, &RP2350), Ok(()));
        let mut image = writes.image.clone();
        // The address of the first register, as a word of the program.
        image.extend(0x4012_0000_u32.to_le_bytes());
        let traces = Product {
            image,
            ..writes.clone()
        };
        let problem = no_traces(&traces, &RP2350).unwrap_err();
        assert!(problem.contains("registers"), "{problem}");
        // The name of a function that writes it, among the symbols.
        let symbols = [("otp_access", RP2350.flash.start)];
        let named = Product {
            elf: write_elf(&[(RP2350.flash.start, &writes.image[..])], &symbols),
            ..writes.clone()
        };
        let problem = no_traces(&named, &RP2350).unwrap_err();
        assert!(problem.contains("`otp_access`"), "{problem}");
        let text = "embassy_rp::pac::OTP.sbpi_wdata(0).write_value(0);";
        assert_eq!(refused(text, &traces, &RP2350), Ok(()));
        for (text, product, expected) in
            [("", &traces, "the sources"), (text, &writes, "the images")]
        {
            let problem = refused(text, product, &RP2350).unwrap_err();
            assert!(problem.contains(expected), "{problem}");
        }
    }

    #[test]
    fn each_sample_names_what_the_sources_must_not_name() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        for sample in SAMPLES {
            let text = fs::read_to_string(root.join(sample)).unwrap();
            assert!(!crates::one_time_words(&text).is_empty(), "{sample}");
        }
    }

    #[test]
    fn a_program_gives_its_image_and_its_uf2_file() {
        let product = Product::of(program(0, &RP2350.header, 300), &RP2350).unwrap();
        // 16 + 20 + 300 bytes, and zeros up to a multiple of 32.
        assert_eq!(product.image.len(), 352);
        assert_eq!(product.image[336..], [0; 16]);
        assert_eq!(product.uf2.len(), 2 * 512);
        assert_eq!(product.uf2[32..288], product.image[..256]);
    }

    #[test]
    fn a_program_without_the_one_header_is_refused() {
        let header = RP2350.header;
        assert!(problem(program(0, &[], 300)).contains("no header"));
        assert!(problem(program(4096 - 32, &header, 0)).contains("after the first 4 KiB"));
        let twice = [header, header].concat();
        assert!(problem(program(0, &twice, 0)).contains("several headers"));
        // With a version for the protection against older images.
        let versioned = [
            0xffff_ded3,
            0x1021_0142,
            0x0001_0248,
            0,
            0x0000_03ff,
            0,
            0xab12_3579,
        ];
        assert!(problem(program(0, &versioned, 0)).contains("another header"));
    }

    #[test]
    fn a_program_without_the_symbol_at_its_end_is_refused() {
        let start = RP2350.flash.start;
        let elf = write_elf(&[(start, &[0; 64])], &[]);
        assert!(problem(elf).contains(END));
        let elf = write_elf(&[(start, &[0; 64])], &[(END, start + 32)]);
        assert!(problem(elf).contains("puts the end at"));
    }

    #[test]
    fn builds_that_differ_in_one_byte_are_found() {
        let first = Product::of(program(0, &RP2350.header, 300), &RP2350).unwrap();
        assert_eq!(same(&first, &first.clone()), Ok(()));
        let mut elf = first.clone();
        *elf.elf.last_mut().unwrap() ^= 1;
        assert!(same(&first, &elf).unwrap_err().contains("different elf"));
        let mut image = first.clone();
        image.image[40] ^= 1;
        let problem = same(&first, &image).unwrap_err();
        assert!(problem.contains("different image"), "{problem}");
        assert!(problem.contains("at byte 40"), "{problem}");
        let mut uf2 = first.clone();
        uf2.uf2.truncate(512);
        assert!(same(&first, &uf2).unwrap_err().contains("different uf2"));
    }

    fn machine() -> Machine {
        Machine {
            root: "/work/kyto".into(),
            cargo_home: "/opt/cargo".into(),
            sysroot: "/opt/rust".into(),
            home: Some("/home/user".into()),
        }
    }

    #[test]
    fn a_path_of_the_machine_in_a_file_is_found() {
        let copy = Path::new("/elsewhere/firmware");
        let product = |text: &str, in_image: bool| {
            let bytes = format!("code {text}/src/main.rs code").into_bytes();
            Product {
                elf: if in_image { Vec::new() } else { bytes.clone() },
                image: if in_image { bytes } else { Vec::new() },
                uf2: Vec::new(),
            }
        };
        for in_image in [false, true] {
            for path in [
                "/work/kyto",
                "/opt/cargo",
                "/opt/rust",
                "/home/user/documents",
                "/elsewhere/firmware",
            ] {
                let found = machine().no_paths(&product(path, in_image), copy);
                assert!(found.is_err(), "{path}");
            }
            for path in ["/kyto/firmware", "/cargo/registry", "/rustc/0123"] {
                let found = machine().no_paths(&product(path, in_image), copy);
                assert_eq!(found, Ok(()), "{path}");
            }
        }
    }

    #[test]
    fn the_copy_has_the_files_of_the_workspace_and_no_others() {
        let tree = Tree::from_files(&[
            ("firmware/Cargo.toml", "a"),
            ("firmware/image/src/main.rs", "b"),
            ("firmware-notes.md", "c"),
            ("tools/firmware/Cargo.toml", "d"),
        ]);
        let files: Vec<_> = workspace_files(&tree).collect();
        let expected: [(&str, &[u8]); 2] = [("Cargo.toml", b"a"), ("image/src/main.rs", b"b")];
        assert_eq!(files, expected);
    }

    #[test]
    fn a_build_gets_fixed_names_for_its_paths() {
        let flags = machine().flags(Path::new("/work/kyto/firmware"), Path::new("/t/first"));
        assert_eq!(
            flags.to_str().unwrap().split('\u{1f}').collect::<Vec<_>>(),
            [
                "--remap-path-prefix=/opt/cargo=/cargo",
                "--remap-path-prefix=/opt/rust=/rust",
                "--remap-path-prefix=/t/first=/kyto/target",
                "--remap-path-prefix=/work/kyto/firmware=/kyto/firmware",
            ]
        );
    }

    #[test]
    fn a_build_does_not_see_settings_of_the_environment() {
        for name in [
            "RUSTFLAGS",
            "RUSTC",
            "RUSTC_WRAPPER",
            "CARGO_INCREMENTAL",
            "CARGO_BUILD_RUSTFLAGS",
            "CARGO_PROFILE_RELEASE_LTO",
            "CARGO_TARGET_DIR",
            "CARGO_TARGET_THUMBV8M_MAIN_NONE_EABIHF_RUSTFLAGS",
        ] {
            assert!(changes_builds(name), "{name}");
        }
        for name in ["PATH", "HOME", "CARGO_HOME", "RUSTUP_TOOLCHAIN"] {
            assert!(!changes_builds(name), "{name}");
        }
    }

    fn manifest_of(run: Option<&'static str>, clean: Option<bool>) -> Json {
        let git = GitState {
            commit: Some("0123".to_string()),
            clean,
        };
        let tools = Tools {
            rustc: Some("rustc 1.99.0".to_string()),
        };
        let product = Product {
            elf: b"abc".to_vec(),
            image: Vec::new(),
            uf2: b"abc".to_vec(),
        };
        let environment = Environment::from_sources(
            |name| run.filter(|_| name == "GITHUB_RUN_ID").map(str::to_string),
            None,
        );
        let images = [(&IMAGES[0], "0.1.0".to_string(), product)];
        let text = manifest(&git, &environment, &tools, &images);
        assert!(text.ends_with("}\n"));
        serde_json::from_str(&text).unwrap()
    }

    #[test]
    fn the_manifest_names_the_digests() {
        let manifest = manifest_of(Some("42"), Some(true));
        assert_eq!(manifest["commit"], "0123");
        assert_eq!(manifest["run"], json!({ "id": "42", "attempt": null }));
        let image = &manifest["images"][0];
        assert_eq!(image["name"], "injector");
        assert_eq!(image["version"], "0.1.0");
        assert_eq!(image["chip"], "RP2350");
        assert_eq!(image["address"], "0x10000000");
        assert_eq!(image["image"]["bytes"], 0);
        assert_eq!(
            image["image"]["sha256"],
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        for file in ["uf2", "elf"] {
            assert_eq!(image[file]["file"], format!("injector.{file}"));
            assert_eq!(
                image[file]["sha256"],
                "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
            );
        }
    }

    #[test]
    fn only_images_that_ci_built_from_a_commit_are_for_boards() {
        let manifest = manifest_of(Some("42"), Some(true));
        assert_eq!(manifest["for_boards"], true);
        assert_eq!(manifest["why_not"], Json::Null);
        for (run, clean, why_not) in [
            (None, Some(true), "no run of CI"),
            (Some("42"), Some(false), "may differ from the commit"),
            (Some("42"), None, "may differ from the commit"),
        ] {
            let manifest = manifest_of(run, clean);
            assert_eq!(manifest["for_boards"], false);
            assert!(manifest["why_not"].as_str().unwrap().contains(why_not));
        }
    }

    #[test]
    fn the_version_of_an_image_is_that_of_its_package() {
        let with = |manifest: &str| {
            let tree = Tree::from_files(&[("firmware/injector/Cargo.toml", manifest)]);
            version(&tree, &IMAGES[0])
        };
        assert_eq!(with("[package]\nversion = \"0.1.0\"\n"), Ok("0.1.0".into()));
        let shared = with("[package]\nversion.workspace = true\n").unwrap_err();
        assert!(shared.contains("no version of its own"), "{shared}");
    }
}
