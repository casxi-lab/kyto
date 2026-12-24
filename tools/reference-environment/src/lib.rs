//! Checks of the reference environment, the fixed Raspberry Pi OS image,
//! packages and settings that measurements run on: that a downloaded image is
//! the registered one, that the stored packages are, and that the boot
//! partition of a disk holds the registered files and nothing else.
//!
//! `manifest.toml` defines the environment. Every check returns the problems
//! it found, one line each, and an error only when it could not read what it
//! was asked to check. No problem quotes a value that the operator filled in.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::{self, Read as _};
use std::path::Path;

use serde::Deserialize;
use sha2::{Digest as _, Sha256};

/// The definition of the environment.
pub const MANIFEST: &str = include_str!("../manifest.toml");

/// The files of `disk/`, by name.
pub const DISK_FILES: [(&str, &str); 8] = [
    ("cmdline.txt", include_str!("../disk/cmdline.txt")),
    ("config-cm5.txt", include_str!("../disk/config-cm5.txt")),
    (
        "config-cm5-write-test.txt",
        include_str!("../disk/config-cm5-write-test.txt"),
    ),
    ("config-pi5.txt", include_str!("../disk/config-pi5.txt")),
    ("install.sh", include_str!("../disk/install.sh")),
    ("load.sh", include_str!("../disk/load.sh")),
    ("packages.sha256", include_str!("../disk/packages.sha256")),
    ("user-data", include_str!("../disk/user-data")),
];

/// The names of the configurations of a disk.
pub const CONFIGURATIONS: [&str; 3] = ["pi5", "cm5", "cm5-write-test"];

/// The directory of the environment's own files on the boot partition.
pub const DIRECTORY: &str = "reference-environment";

/// The file with the placeholders that the operator fills in.
const FILLED_IN: &str = "user-data";

/// The file that the first start of the image changes.
const COMMAND_LINE: &str = "cmdline.txt";

/// The word of the command line that the first start removes.
const FIRST_START: &str = "resize";

/// The start of the word of the command line whose disk identifier the first
/// start replaces.
const ROOT: &str = "root=PARTUUID=";

/// Names that macOS writes to a disk that it mounts, apart from those that
/// start with `._`.
const MACOS_NAMES: [&str; 5] = [
    ".DS_Store",
    ".Spotlight-V100",
    ".TemporaryItems",
    ".Trashes",
    ".fseventsd",
];

/// The contents of `manifest.toml`.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    /// The version of the manifest's own format.
    pub format: u32,
    /// The version of the environment, which a measurement names.
    pub version: u32,
    /// The image.
    pub image: Image,
    /// The files of the image that stay as the image has them.
    pub image_file: Vec<ImageFile>,
    /// The files of `disk/`.
    pub disk_file: Vec<DiskFile>,
    /// The packages added to the image.
    pub package: Vec<Package>,
}

/// The image of the operating system.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Image {
    /// The name of the compressed image.
    pub file: String,
    /// Where it came from.
    pub url: String,
    /// Its size in bytes.
    pub size: u64,
    /// Its SHA-256.
    pub sha256: String,
    /// The release of the kernel that a BCM2712 board starts.
    pub kernel: String,
    /// The names at the top of the boot partition.
    pub boot_names: Vec<String>,
    /// The image after unpacking.
    pub unpacked: Contents,
    /// The partition that holds the system.
    pub system_partition: Contents,
}

/// A size and a digest.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Contents {
    /// The size in bytes.
    pub size: u64,
    /// The SHA-256.
    pub sha256: String,
}

/// A file of the image's boot partition.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImageFile {
    /// Its path on the boot partition.
    pub file: String,
    /// Its SHA-256.
    pub sha256: String,
}

/// A file that this directory adds to a disk.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DiskFile {
    /// Its name in `disk/`.
    pub source: String,
    /// Its path on the boot partition.
    pub target: String,
    /// The configurations that have it; every one when it is absent.
    pub configurations: Option<Vec<String>>,
    /// Its SHA-256.
    pub sha256: String,
}

/// A Debian package.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Package {
    /// Its name.
    pub name: String,
    /// Its version.
    pub version: String,
    /// Its architecture.
    pub architecture: String,
    /// The name of its file.
    pub file: String,
    /// The size of the file in bytes.
    pub size: u64,
    /// The SHA-256 of the file.
    pub sha256: String,
    /// Where the file came from.
    pub url: String,
}

/// When a disk is checked.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Moment {
    /// After the files were copied and before the first start.
    BeforeFirstStart,
    /// After a start, which changes the command line in two places.
    AfterAStart,
}

impl Manifest {
    /// The registered manifest.
    ///
    /// # Errors
    ///
    /// The message of the parser when `manifest.toml` is not a manifest.
    pub fn registered() -> Result<Self, String> {
        toml::from_str(MANIFEST).map_err(|error| error.to_string())
    }
}

/// The text of a file of `disk/`.
#[must_use]
pub fn disk_file(name: &str) -> Option<&'static str> {
    DISK_FILES
        .iter()
        .find(|(file, _)| *file == name)
        .map(|(_, text)| *text)
}

/// The SHA-256 of a file in lower-case hexadecimal.
///
/// # Errors
///
/// An error of reading the file.
pub fn digest(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 1 << 20];
    loop {
        let length = file.read(&mut buffer)?;
        if length == 0 {
            break;
        }
        hash.update(&buffer[..length]);
    }
    Ok(hash.finalize().iter().fold(String::new(), |mut hex, byte| {
        let _ = write!(hex, "{byte:02x}");
        hex
    }))
}

/// Checks a downloaded image.
///
/// # Errors
///
/// An error of reading the image.
pub fn check_image(manifest: &Manifest, path: &Path) -> io::Result<Vec<String>> {
    let mut problems = Vec::new();
    check_digest(path, "the image", &manifest.image.sha256, &mut problems)?;
    Ok(problems)
}

/// Checks a directory that holds the packages.
///
/// # Errors
///
/// An error of reading the directory or a file of it.
pub fn check_packages(manifest: &Manifest, directory: &Path) -> io::Result<Vec<String>> {
    let mut problems = Vec::new();
    let mut expected = BTreeSet::new();
    for package in &manifest.package {
        expected.insert(package.file.as_str());
        let path = directory.join(&package.file);
        check_digest(&path, &package.file, &package.sha256, &mut problems)?;
    }
    for name in names(directory)? {
        if !expected.contains(name.as_str()) {
            problems.push(format!("{name}: not a package of the environment"));
        }
    }
    Ok(problems)
}

/// Checks the mounted boot partition of a disk against one configuration.
///
/// # Errors
///
/// An error of reading the partition.
pub fn check_disk(
    manifest: &Manifest,
    configuration: &str,
    moment: Moment,
    boot: &Path,
) -> io::Result<Vec<String>> {
    let mut problems = Vec::new();
    for name in names(boot)? {
        if name != DIRECTORY && !manifest.image.boot_names.contains(&name) {
            problems.push(format!(
                "{name}: neither the image nor the environment has this file"
            ));
        }
    }
    for file in &manifest.image_file {
        check_digest(
            &boot.join(&file.file),
            &file.file,
            &file.sha256,
            &mut problems,
        )?;
    }
    let mut expected = BTreeSet::from(["packages"]);
    for file in &manifest.disk_file {
        if let Some(configurations) = &file.configurations
            && !configurations.iter().any(|name| name == configuration)
        {
            continue;
        }
        if let Some(name) = file.target.strip_prefix(&format!("{DIRECTORY}/")) {
            expected.insert(name);
        }
        let registered = disk_file(&file.source)
            .ok_or_else(|| io::Error::other(format!("{}: not a file of disk/", file.source)))?;
        let Some(found) = read(&boot.join(&file.target))? else {
            problems.push(format!("{}: missing", file.target));
            continue;
        };
        match file.target.as_str() {
            FILLED_IN => check_filled_in(&file.target, registered, &found, &mut problems),
            COMMAND_LINE => check_command_line(registered, &found, moment, &mut problems),
            target => check_text(target, registered, &found, &mut problems),
        }
    }
    let directory = boot.join(DIRECTORY);
    if directory.is_dir() {
        for name in names(&directory)? {
            if !expected.contains(name.as_str()) {
                problems.push(format!("{DIRECTORY}/{name}: not a file of the environment"));
            }
        }
    }
    let packages = directory.join("packages");
    if packages.is_dir() {
        problems.extend(check_packages(manifest, &packages)?);
    } else {
        problems.push(format!("{DIRECTORY}/packages: missing"));
    }
    Ok(problems)
}

/// The names in a directory, without those that macOS writes.
fn names(directory: &Path) -> io::Result<BTreeSet<String>> {
    let mut names = BTreeSet::new();
    for entry in fs::read_dir(directory)? {
        let name = entry?.file_name().to_string_lossy().into_owned();
        if !name.starts_with("._") && !MACOS_NAMES.contains(&name.as_str()) {
            names.insert(name);
        }
    }
    Ok(names)
}

/// The bytes of a file, or nothing when there is none.
fn read(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// Compares the digest of a file.
fn check_digest(
    path: &Path,
    name: &str,
    registered: &str,
    problems: &mut Vec<String>,
) -> io::Result<()> {
    match digest(path) {
        Ok(found) if found == registered => {}
        Ok(found) => problems.push(format!(
            "{name}: its SHA-256 is {found}, the registered one is {registered}"
        )),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            problems.push(format!("{name}: missing"));
        }
        Err(error) => return Err(error),
    }
    Ok(())
}

/// Compares a text byte for byte and names the settings that differ.
fn check_text(name: &str, registered: &str, found: &[u8], problems: &mut Vec<String>) {
    if found == registered.as_bytes() {
        return;
    }
    let found = String::from_utf8_lossy(found);
    if !differences(name, registered.lines(), found.lines(), problems) {
        problems.push(format!(
            "{name}: differs from the registered file in order, comments or line ends"
        ));
    }
}

/// Names the lines or words that only one of two texts has, without blank
/// lines and comments, and says whether there are any.
fn differences<'a>(
    name: &str,
    registered: impl Iterator<Item = &'a str>,
    found: impl Iterator<Item = &'a str>,
    problems: &mut Vec<String>,
) -> bool {
    let registered = settings(registered);
    let found = settings(found);
    for item in registered.difference(&found) {
        problems.push(format!("{name}: `{item}` is missing"));
    }
    for item in found.difference(&registered) {
        problems.push(format!("{name}: `{item}` does not belong there"));
    }
    registered != found
}

/// The lines or words that are settings.
fn settings<'a>(items: impl Iterator<Item = &'a str>) -> BTreeSet<&'a str> {
    items
        .map(str::trim)
        .filter(|item| !item.is_empty() && !item.starts_with('#'))
        .collect()
}

/// Compares the command line of the kernel, which is one line of words.
/// Before the first start it is the registered one. The first start removes
/// one word and gives the disk a new identifier; every other word stays.
fn check_command_line(registered: &str, found: &[u8], moment: Moment, problems: &mut Vec<String>) {
    let found = String::from_utf8_lossy(found);
    let mut expected: Vec<&str> = registered.split_whitespace().collect();
    let mut words: Vec<&str> = found.split_whitespace().collect();
    if moment == Moment::AfterAStart {
        expected.retain(|word| *word != FIRST_START);
        let root = expected.iter().find(|word| word.starts_with(ROOT)).copied();
        for word in &mut words {
            if let Some(root) = root
                && is_root(word)
            {
                *word = root;
            }
        }
    }
    let one_line = found.trim_end().lines().count() == 1;
    if words == expected && one_line {
        return;
    }
    if !differences(
        COMMAND_LINE,
        expected.into_iter(),
        words.into_iter(),
        problems,
    ) {
        problems.push(format!(
            "{COMMAND_LINE}: it is not one line of the registered words in their order"
        ));
    }
}

/// Whether a word names the second partition of a disk with a DOS identifier.
fn is_root(word: &str) -> bool {
    word.strip_prefix(ROOT)
        .and_then(|rest| rest.strip_suffix("-02"))
        .is_some_and(|identifier| {
            identifier.len() == 8 && identifier.bytes().all(|byte| byte.is_ascii_hexdigit())
        })
}

/// Compares a file whose placeholders the operator filled in. Every byte
/// outside the placeholders is the registered one. A problem names the line
/// and the placeholder, never what the file holds.
fn check_filled_in(name: &str, registered: &str, found: &[u8], problems: &mut Vec<String>) {
    let Ok(found) = str::from_utf8(found) else {
        problems.push(format!("{name}: it is not UTF-8 text"));
        return;
    };
    let registered: Vec<&str> = registered.split('\n').collect();
    let found: Vec<&str> = found.split('\n').collect();
    if registered.len() != found.len() {
        problems.push(format!(
            "{name}: it has {} lines, the registered file has {}",
            found.len(),
            registered.len()
        ));
        return;
    }
    for (number, (registered, found)) in (1..).zip(registered.into_iter().zip(found)) {
        let Some((before, placeholder, after)) = placeholder(registered) else {
            if registered != found {
                problems.push(format!(
                    "{name}: line {number} differs from the registered file"
                ));
            }
            continue;
        };
        let value = found
            .strip_prefix(before)
            .and_then(|rest| rest.strip_suffix(after));
        match value {
            None => problems.push(format!(
                "{name}: line {number} differs from the registered file around {placeholder}"
            )),
            Some(value) if value.contains('@') && value.contains(placeholder) => {
                problems.push(format!(
                    "{name}: line {number}: the placeholder {placeholder} is not filled in"
                ));
            }
            Some(value) if !is_usable(placeholder, value) => problems.push(format!(
                "{name}: line {number}: what stands for {placeholder} has the wrong form"
            )),
            Some(_) => {}
        }
    }
}

/// Splits a line at its placeholder, which is written `@LIKE_THIS@`.
fn placeholder(line: &str) -> Option<(&str, &str, &str)> {
    let (before, rest) = line.split_once('@')?;
    let (name, after) = rest.split_once('@')?;
    let is_name = !name.is_empty()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_uppercase() || byte == b'_');
    is_name.then_some((before, name, after))
}

/// Whether a value has the form that its placeholder asks for.
fn is_usable(placeholder: &str, value: &str) -> bool {
    match placeholder {
        "USER_NAME" => {
            value.len() <= 32
                && value.starts_with(|first: char| first.is_ascii_lowercase() || first == '_')
                && value.bytes().all(|byte| {
                    byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"_-".contains(&byte)
                })
        }
        "PASSWORD_HASH" => {
            (value.starts_with("$6$") || value.starts_with("$y$"))
                && value.len() > 40
                && value
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"$./=,".contains(&byte))
        }
        "SSH_PUBLIC_KEY" => {
            let mut words = value.split(' ');
            let kind = words.next().unwrap_or_default();
            let key = words.next().unwrap_or_default();
            ["ssh-", "ecdsa-sha2-", "sk-"]
                .iter()
                .any(|start| kind.starts_with(start))
                && key.starts_with("AAAA")
                && !value.contains(['"', '\\'])
        }
        _ => false,
    }
}
