//! Checks of the reference environment, the fixed Raspberry Pi OS image,
//! packages and settings that measurements run on: that a downloaded image is
//! the registered one, that the stored packages are, and that the boot
//! partition of a disk holds the files that a Raspberry Pi 5 or a Compute
//! Module 5 starts from, unchanged, and those of the environment.
//!
//! `manifest.toml` defines the environment. Every check returns the problems
//! it found, one line each, and an error only when it could not read what it
//! was asked to check. A problem quotes a line of a disk only if kyto holds
//! the same line, so that none shows a value that the operator filled in.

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

/// The directory of the environment's own files on the boot partition.
pub const DIRECTORY: &str = "reference-environment";

/// The file with the placeholders that the operator fills in.
const FILLED_IN: &str = "user-data";

/// The file that the first start of the image changes.
const COMMAND_LINE: &str = "cmdline.txt";

/// The text of the command line that the first start removes.
const FIRST_START: &str = " resize";

/// The text of the command line before the identifier of the disk, eight
/// hexadecimal digits that the first start replaces.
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

/// The kinds of public key that the SSH server of the image takes.
const SSH_KEYS: [&str; 7] = [
    "ssh-ed25519",
    "ssh-rsa",
    "ecdsa-sha2-nistp256",
    "ecdsa-sha2-nistp384",
    "ecdsa-sha2-nistp521",
    "sk-ssh-ed25519@openssh.com",
    "sk-ecdsa-sha2-nistp256@openssh.com",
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
    /// The names of its users and groups, which no user of a disk can have.
    pub account_names: Vec<String>,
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
    pub configurations: Option<Vec<Configuration>>,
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

/// What a disk is for.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "kebab-case")]
pub enum Configuration {
    /// The card of a Raspberry Pi 5.
    Pi5,
    /// The USB disk of a Compute Module 5.
    Cm5,
    /// The same disk during a test that writes the eMMC.
    Cm5WriteTest,
}

impl Configuration {
    /// Every configuration.
    pub const ALL: [Self; 3] = [Self::Pi5, Self::Cm5, Self::Cm5WriteTest];

    /// The name that the manifest and the command line use.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Pi5 => "pi5",
            Self::Cm5 => "cm5",
            Self::Cm5WriteTest => "cm5-write-test",
        }
    }
}

impl DiskFile {
    /// Whether a disk of this configuration has the file.
    #[must_use]
    pub fn is_on(&self, configuration: Configuration) -> bool {
        self.configurations
            .as_ref()
            .is_none_or(|configurations| configurations.contains(&configuration))
    }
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
    let found = digest(path).map_err(|error| at(&path.display(), &error))?;
    let mut problems = Vec::new();
    compare_digests("the image", &found, &manifest.image.sha256, &mut problems);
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
        check_digest(directory, &package.file, &package.sha256, &mut problems)?;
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
    configuration: Configuration,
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
        check_digest(boot, &file.file, &file.sha256, &mut problems)?;
    }
    let mut expected = BTreeSet::from(["packages"]);
    for file in &manifest.disk_file {
        if !file.is_on(configuration) {
            continue;
        }
        let target = file.target.as_str();
        if let Some(name) = target.strip_prefix(&format!("{DIRECTORY}/")) {
            expected.insert(name);
        }
        let registered = disk_file(&file.source)
            .ok_or_else(|| io::Error::other(format!("{}: not a file of disk/", file.source)))?;
        if !is_a(Kind::File, boot, target, &mut problems)? {
            continue;
        }
        let found = fs::read(boot.join(target)).map_err(|error| at(&target, &error))?;
        match target {
            FILLED_IN => {
                let taken = &manifest.image.account_names;
                check_filled_in(target, registered, &found, taken, &mut problems);
            }
            COMMAND_LINE => check_command_line(registered, &found, moment, &mut problems),
            _ => check_text(target, registered, &found, &mut problems),
        }
    }
    if !is_a(Kind::Directory, boot, DIRECTORY, &mut problems)? {
        return Ok(problems);
    }
    for name in names(&boot.join(DIRECTORY))? {
        if !expected.contains(name.as_str()) {
            problems.push(format!("{DIRECTORY}/{name}: not a file of the environment"));
        }
    }
    let packages = format!("{DIRECTORY}/packages");
    if is_a(Kind::Directory, boot, &packages, &mut problems)? {
        problems.extend(check_packages(manifest, &boot.join(&packages))?);
    }
    Ok(problems)
}

/// Adds what was read to an error of reading it.
fn at(name: &dyn std::fmt::Display, error: &io::Error) -> io::Error {
    io::Error::new(error.kind(), format!("{name}: {error}"))
}

/// The names in a directory, without those that macOS writes.
fn names(directory: &Path) -> io::Result<BTreeSet<String>> {
    let mut names = BTreeSet::new();
    for entry in fs::read_dir(directory).map_err(|error| at(&directory.display(), &error))? {
        let name = entry
            .map_err(|error| at(&directory.display(), &error))?
            .file_name()
            .to_string_lossy()
            .into_owned();
        if !name.starts_with("._") && !MACOS_NAMES.contains(&name.as_str()) {
            names.insert(name);
        }
    }
    Ok(names)
}

/// What a name on a disk stands for.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Kind {
    File,
    Directory,
}

/// Whether a name stands for a file or a directory itself. A link to one is
/// neither, since the file system of a boot partition has no links.
fn is_a(kind: Kind, directory: &Path, name: &str, problems: &mut Vec<String>) -> io::Result<bool> {
    let missing = [io::ErrorKind::NotFound, io::ErrorKind::NotADirectory];
    let found = match fs::symlink_metadata(directory.join(name)) {
        Ok(found) => found,
        Err(error) if missing.contains(&error.kind()) => {
            problems.push(format!("{name}: missing"));
            return Ok(false);
        }
        Err(error) => return Err(at(&name, &error)),
    };
    let (is, what) = match kind {
        Kind::File => (found.is_file(), "file"),
        Kind::Directory => (found.is_dir(), "directory"),
    };
    if !is {
        problems.push(format!("{name}: it is not a {what}"));
    }
    Ok(is)
}

/// Compares the digest of a file on a disk.
fn check_digest(
    directory: &Path,
    name: &str,
    registered: &str,
    problems: &mut Vec<String>,
) -> io::Result<()> {
    if is_a(Kind::File, directory, name, problems)? {
        let found = digest(&directory.join(name)).map_err(|error| at(&name, &error))?;
        compare_digests(name, &found, registered, problems);
    }
    Ok(())
}

/// Names a digest that is not the registered one.
fn compare_digests(name: &str, found: &str, registered: &str, problems: &mut Vec<String>) {
    if found != registered {
        problems.push(format!(
            "{name}: its SHA-256 is {found}, the registered one is {registered}"
        ));
    }
}

/// Compares a text byte for byte and names the settings that differ.
fn check_text(name: &str, registered: &str, found: &[u8], problems: &mut Vec<String>) {
    if found == registered.as_bytes() {
        return;
    }
    let found = String::from_utf8_lossy(found);
    let held: BTreeSet<&str> = DISK_FILES
        .iter()
        .flat_map(|(_, text)| text.lines())
        .map(str::trim)
        .collect();
    let named = differences(
        name,
        "line",
        registered.lines(),
        found.lines(),
        &held,
        problems,
    );
    if !named {
        problems.push(format!(
            "{name}: differs from the registered file in order, comments, spaces or line ends"
        ));
    }
}

/// Names the lines or words that only one of two texts has, without blank
/// lines and comments, and says whether there are any. What kyto does not
/// hold itself is named by its number only: a file in the wrong place may be
/// the one with the password.
fn differences<'a>(
    name: &str,
    unit: &str,
    registered: impl Iterator<Item = &'a str>,
    found: impl Iterator<Item = &'a str>,
    held: &BTreeSet<&str>,
    problems: &mut Vec<String>,
) -> bool {
    let is_setting = |item: &&str| !item.is_empty() && !item.starts_with('#');
    let registered: BTreeSet<&str> = registered.map(str::trim).filter(is_setting).collect();
    let found: Vec<(usize, &str)> = (1..)
        .zip(found.map(str::trim))
        .filter(|(_, item)| is_setting(item))
        .collect();
    let before = problems.len();
    for item in &registered {
        if !found.iter().any(|(_, other)| other == item) {
            problems.push(format!("{name}: `{item}` is missing"));
        }
    }
    for (number, item) in found {
        if registered.contains(item) {
            continue;
        }
        problems.push(if held.contains(item) {
            format!("{name}: `{item}` does not belong there")
        } else {
            format!("{name}: {unit} {number} does not belong there")
        });
    }
    problems.len() != before
}

/// Compares the command line of the kernel byte for byte. Before the first
/// start it is the registered one. The first start removes one word and
/// replaces the identifier of the disk; every other byte stays.
///
/// The kernel and systemd split the line at ASCII white space only, so any
/// other space would join two words into one that neither of them knows.
fn check_command_line(registered: &str, found: &[u8], moment: Moment, problems: &mut Vec<String>) {
    let expected = match moment {
        Moment::BeforeFirstStart => registered.to_string(),
        Moment::AfterAStart => registered.replace(FIRST_START, ""),
    };
    let identifier = |text: &str| -> Option<String> {
        let start = text.find(ROOT)? + ROOT.len();
        let identifier = text.get(start..start + 8)?;
        identifier
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
            .then(|| identifier.to_string())
    };
    let found = String::from_utf8_lossy(found);
    let expected = match (moment, identifier(&expected), identifier(&found)) {
        (Moment::AfterAStart, Some(old), Some(new)) => expected.replacen(&old, &new, 1),
        _ => expected,
    };
    if found == expected {
        return;
    }
    let held: BTreeSet<&str> = registered.split_ascii_whitespace().collect();
    let named = differences(
        COMMAND_LINE,
        "word",
        expected.split_ascii_whitespace(),
        found.split_ascii_whitespace(),
        &held,
        problems,
    );
    if !named {
        problems.push(format!(
            "{COMMAND_LINE}: differs from the registered line in order, spaces or line ends"
        ));
    }
}

/// Compares a file whose placeholders the operator filled in. Every byte
/// outside the placeholders is the registered one. A problem names the line
/// and the placeholder, never what the file holds.
fn check_filled_in(
    name: &str,
    registered: &str,
    found: &[u8],
    taken: &[String],
    problems: &mut Vec<String>,
) {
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
            Some(value) if placeholder == "USER_NAME" && taken.iter().any(|name| name == value) => {
                problems.push(format!(
                    "{name}: line {number}: the image already has a user or a group with the \
                     name that stands for {placeholder}"
                ));
            }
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
            SSH_KEYS.contains(&kind)
                && key.starts_with("AAAA")
                && key
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"+/=".contains(&byte))
                && !value.contains(['"', '\\'])
        }
        _ => false,
    }
}
