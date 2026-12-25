//! The crates step: what the firmware takes from other people's packages.
//!
//! # Rules
//!
//! 1. The packages that Cargo resolves for the workspace `firmware/` are those
//!    of [`LIST`], each with the same version, the same features and the same
//!    place: `image` for a package whose code can become part of an image, and
//!    `build` for one that only runs during the build or is only locked, such
//!    as one for another system.
//!    A procedural macro counts as `build`, though the code that it writes goes
//!    into the image.
//! 2. Every package comes from crates.io, or lies in `firmware/` itself. A
//!    package of `firmware/` is under the MIT License, names an exact version of
//!    what it depends on, does not take the place of a package from crates.io,
//!    and does not depend on [`REGISTERS`] directly, whose code would then be
//!    reached without the names of rule 5. An image of [`IMAGES`] has one program,
//!    of its own name, and no other package has any, so that no program goes
//!    without the checks of the images.
//! 3. The license in the list is one that the package offers, and MIT where it
//!    offers that. A package in an image has one of [`IMAGE_LICENSES`], one of
//!    the build may also have one of [`BUILD_LICENSES`].
//! 4. A direct dependency states its purpose. The text of the license of a
//!    package in an image is there, in the package or in `firmware/`. The text
//!    in the package names the holder of the copyright; where it does not, a
//!    file in `firmware/` says what the package states instead.
//! 5. No text file of the firmware holds one of the words [`ONE_TIME`], with
//!    which its code could write the one-time programmable memory of the RP2350,
//!    not even in a comment. Only its documents, license texts, lock file and
//!    [`LIST`] are left out. The words were taken from the sources of the
//!    versions [`READ`]; other versions need them to be taken again.
//! 6. The list also holds the parts of Rust's own library that every image
//!    links, [`LIBRARY`], which Cargo does not name, each with its licenses and
//!    their texts. They were taken from the version of Rust that the list
//!    states, which is the one in `rust-toolchain.toml`.
//!
//! Cargo reports the features of a package for all its users together, so a
//! feature of a build tool may be listed for a package of an image as well.
//! Rule 5 finds a slip. It does not find an address that the code works out,
//! and it says nothing about the code of the packages.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value as Json;
use toml::{Table, Value as Toml};

use crate::check::{Facts, cargo};
use crate::fields::Fields;
use crate::firmware::{IMAGES, WORKSPACE};
use crate::repo::Tree;

/// The list of the packages.
pub const LIST: &str = "firmware/allowed-crates.toml";

/// Where the version of Rust is pinned.
const TOOLCHAIN: &str = "rust-toolchain.toml";

/// The licenses of a package in an image.
const IMAGE_LICENSES: [&str; 3] = ["Apache-2.0", "BSD-3-Clause", "MIT"];

/// The parts of Rust's own library that a program without the standard library
/// and without a memory allocator links.
const LIBRARY: [&str; 2] = ["compiler_builtins", "core"];

/// Words that the text of each license holds.
const LICENSE_TEXTS: [(&str, &[&str]); 5] = [
    ("Apache-2.0", &[APACHE]),
    (
        "Apache-2.0 WITH LLVM-exception",
        &[APACHE, "LLVM Exceptions to the Apache 2.0 License"],
    ),
    (
        "BSD-3-Clause",
        &["Redistribution and use in source and binary forms"],
    ),
    ("MIT", &["to deal in the Software without restriction"]),
    ("Unicode-3.0", &["UNICODE LICENSE V3"]),
];
const APACHE: &str = "TERMS AND CONDITIONS FOR USE, REPRODUCTION, AND DISTRIBUTION";

/// What stands in a copyright line that nobody filled in, in lower case.
const BLANKS: [&str; 5] = ["<year>", "[year]", "yyyy", "<copyright", "[fullname]"];

/// The licenses that only a package of the build may have as well.
const BUILD_LICENSES: [&str; 1] = ["Unicode-3.0"];

/// Where Cargo says that a package of crates.io comes from.
const CRATES_IO: &str = "registry+https://github.com/rust-lang/crates.io-index";

/// The package of the registers of the chips.
const REGISTERS: &str = "rp-pac";

/// The versions whose sources were read for [`ONE_TIME`].
const READ: [(&str, &str); 2] = [("embassy-rp", "0.10.0"), (REGISTERS, "7.0.0")];

/// The words that lead to the one-time programmable memory, and what each is.
const ONE_TIME: [(&str, &str); 14] = [
    ("otp", "the module that writes it"),
    ("write_raw_word", "writes it"),
    ("write_ecc_word", "writes it"),
    ("OTP", "its control registers"),
    ("rom_data", "the functions of the boot ROM"),
    ("otp_access", "the function of the boot ROM that writes it"),
    (
        "otp_access_ns",
        "the function of the boot ROM that writes it",
    ),
    ("rom_table_lookup", "finds any function of the boot ROM"),
    ("rom_data_lookup", "finds any function of the boot ROM"),
    ("explicit_buy", "can write it on a chip with secure boot"),
    ("chain_image", "can write it on a chip with secure boot"),
    ("DMA", "the registers of the DMA, which reach every address"),
    (REGS, "gives the registers of a DMA channel"),
    ("rp_pac", "the registers under another name"),
];

/// This word does not count before `::`. There it is a module, which holds the
/// types of what a register holds, and no register.
const REGS: &str = "regs";

/// Where the code of a package goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Image,
    Build,
}

impl Place {
    fn parse(text: &str) -> Result<Place, String> {
        match text {
            "image" => Ok(Place::Image),
            "build" => Ok(Place::Build),
            _ => Err(format!("`{text}` is neither `image` nor `build`")),
        }
    }

    fn name(self) -> &'static str {
        match self {
            Place::Image => "image",
            Place::Build => "build",
        }
    }
}

/// A name and a version: Cargo may resolve several versions of one package.
type Id = (String, String);

/// A package that Cargo resolved.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Package {
    features: BTreeSet<String>,
    license: String,
    place: Place,
    /// Whether a package of `firmware/` names it.
    direct: bool,
    /// The directory of its source.
    directory: PathBuf,
}

/// An entry of the list.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Allowed {
    features: BTreeSet<String>,
    license: String,
    place: Place,
    purpose: Option<String>,
    /// The file that holds the text of the license, when it is not
    /// `LICENSE-MIT` in the package.
    text: Option<String>,
}

/// What the list holds.
#[derive(Debug, Clone, PartialEq, Eq)]
struct List {
    /// The version of Rust that `library` was taken from.
    rust: String,
    library: Vec<Part>,
    crates: BTreeMap<Id, Allowed>,
}

/// A part of Rust's own library.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Part {
    name: String,
    license: String,
    /// The files with the texts of its licenses.
    texts: Vec<String>,
}

/// A package or a part of Rust's own library in an image, with the license that
/// was chosen and its text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Licensed {
    pub name: String,
    pub version: String,
    pub license: String,
    pub text: String,
}

/// The crates step. The numbers of packages become facts.
pub fn run(root: &Path, facts: &mut Facts) -> Result<(), String> {
    let tree = Tree::load(root)?;
    let packages = resolve(root)?;
    for place in [Place::Image, Place::Build] {
        let count = packages.values().filter(|package| package.place == place);
        facts.push((place.name().to_string(), count.count().to_string()));
    }
    let mut problems = words(&tree);
    problems.extend(unread_versions(&packages));
    let list = list(&tree)?;
    problems.extend(compare(&list.crates, &packages));
    problems.extend(license_texts(&tree, &list.crates, &packages).err());
    problems.extend(library_texts(&tree, &list).err());
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems.join("\n"))
    }
}

/// What the images can hold of Rust's own library and of the packages, with the
/// texts of the licenses.
pub fn licensed(root: &Path) -> Result<Vec<Licensed>, String> {
    let tree = Tree::load(root)?;
    let list = list(&tree)?;
    let mut texts = library_texts(&tree, &list)?;
    texts.extend(license_texts(&tree, &list.crates, &resolve(root)?)?);
    Ok(texts)
}

/// Whether rule 5 looks at the file: at everything that the compiler could
/// take for code, whatever its name says.
fn may_hold_code(path: &str) -> bool {
    path.strip_prefix("firmware/").is_some_and(|name| {
        path != LIST
            && name != "Cargo.lock"
            && !name.starts_with("licenses/")
            && !name.ends_with(".md")
    })
}

/// Rule 5.
fn words(tree: &Tree) -> Vec<String> {
    let mut problems = Vec::new();
    for (path, text) in tree.texts().filter(|(path, _)| may_hold_code(path)) {
        for (number, word, why) in one_time_words(text) {
            problems.push(format!(
                "{path}:{number}: names `{word}`: {why}; the firmware never writes the one-time programmable memory"
            ));
        }
    }
    problems
}

/// The words of [`ONE_TIME`] in `text`, each with its line and what it is.
pub fn one_time_words(text: &str) -> Vec<(usize, &'static str, &'static str)> {
    let mut found = Vec::new();
    for (number, line) in text.lines().enumerate() {
        for (word, why) in ONE_TIME {
            if holds_word(line, word) {
                found.push((number + 1, word, why));
            }
        }
    }
    found
}

/// Whether `line` holds `word` and not only a longer word that contains it.
fn holds_word(line: &str, word: &str) -> bool {
    let part = |c: char| c.is_alphanumeric() || c == '_';
    line.match_indices(word).any(|(at, _)| {
        let rest = &line[at + word.len()..];
        !line[..at].ends_with(part)
            && !rest.starts_with(part)
            && !(word == REGS && rest.starts_with("::"))
    })
}

/// A problem when the words of rule 5 were taken from other versions.
fn unread_versions(packages: &BTreeMap<Id, Package>) -> Vec<String> {
    let mut problems = Vec::new();
    for (name, version) in READ {
        for (found, other) in packages.keys() {
            if found == name && other != version {
                problems.push(format!(
                    "{name} {other}: the words that lead to the one-time programmable memory were taken from {version}; read the sources again and change them in xtask/src/crates.rs"
                ));
            }
        }
    }
    problems
}

/// Rules 1, 3 and the purposes of rule 4.
fn compare(allowed: &BTreeMap<Id, Allowed>, packages: &BTreeMap<Id, Package>) -> Vec<String> {
    let mut problems = Vec::new();
    for ((name, version), package) in packages {
        let Some(entry) = allowed.get(&(name.clone(), version.clone())) else {
            problems.push(format!("{name} {version}: is not in {LIST}"));
            continue;
        };
        let mut problem = |text: String| problems.push(format!("{name} {version}: {text}"));
        if entry.features != package.features {
            problem(format!(
                "has the features {:?}, but {LIST} lists {:?}",
                package.features, entry.features
            ));
        }
        if entry.place != package.place {
            problem(format!(
                "belongs to `{}`, but {LIST} says `{}`",
                package.place.name(),
                entry.place.name()
            ));
        }
        if entry.purpose.is_some() != package.direct {
            problem(
                "a direct dependency states its purpose in the list, and no other package does"
                    .to_string(),
            );
        }
        if let Err(text) = license_fits(&entry.license, &package.license, package.place) {
            problem(text);
        }
    }
    for (name, version) in allowed.keys() {
        if !packages.contains_key(&(name.clone(), version.clone())) {
            problems.push(format!(
                "{name} {version}: is in {LIST}, but Cargo does not resolve it"
            ));
        }
    }
    problems
}

/// Rule 3: whether `chosen` is one of the ways that `offered` gives, and which
/// licenses it may consist of.
fn license_fits(chosen: &str, offered: &str, place: Place) -> Result<(), String> {
    let ways = ways(offered)?;
    let chosen = match self::ways(chosen)?.as_slice() {
        [one] => one.clone(),
        _ => return Err(format!("`{chosen}` leaves a choice open")),
    };
    if !ways.contains(&chosen) {
        return Err(format!("offers `{offered}`, not {chosen:?}"));
    }
    // A way with MIT that asks for fewer of the other licenses.
    let mit = BTreeSet::from(["MIT".to_string()]);
    let others = |way: &BTreeSet<String>| way - &mit;
    let fewer = |way: &BTreeSet<String>| {
        others(way) != others(&chosen) && others(way).is_subset(&others(&chosen))
    };
    if let Some(way) = ways.iter().find(|way| way.contains("MIT") && fewer(way)) {
        return Err(format!(
            "offers MIT in {way:?}, which is taken before {chosen:?}"
        ));
    }
    for license in &chosen {
        let known = IMAGE_LICENSES.contains(&license.as_str())
            || place == Place::Build && BUILD_LICENSES.contains(&license.as_str());
        if !known {
            return Err(format!(
                "`{license}` is not a license that `{}` allows",
                place.name()
            ));
        }
    }
    Ok(())
}

/// The sets of licenses that each fulfill `expression`, an SPDX expression or
/// one of the older form with `/` for `OR`.
fn ways(expression: &str) -> Result<Vec<BTreeSet<String>>, String> {
    let spaced = expression
        .replace('/', " OR ")
        .replace('(', " ( ")
        .replace(')', " ) ");
    let mut words = spaced.split_whitespace().peekable();
    let ways = any_of(&mut words);
    match (ways, words.next()) {
        (Some(ways), None) => Ok(ways),
        _ => Err(format!("`{expression}` is not a license expression")),
    }
}

type Words<'a> = std::iter::Peekable<std::str::SplitWhitespace<'a>>;

fn any_of(words: &mut Words) -> Option<Vec<BTreeSet<String>>> {
    let mut ways = all_of(words)?;
    while words.next_if_eq(&"OR").is_some() {
        ways.extend(all_of(words)?);
    }
    Some(ways)
}

fn all_of(words: &mut Words) -> Option<Vec<BTreeSet<String>>> {
    let mut ways = one_of(words)?;
    while words.next_if_eq(&"AND").is_some() {
        let more = one_of(words)?;
        ways = ways
            .iter()
            .flat_map(|way| more.iter().map(move |other| way | other))
            .collect();
    }
    Some(ways)
}

fn one_of(words: &mut Words) -> Option<Vec<BTreeSet<String>>> {
    match words.next()? {
        "(" => {
            let ways = any_of(words)?;
            words.next_if_eq(&")").map(|_| ways)
        }
        ")" | "OR" | "AND" | "WITH" => None,
        license => {
            let mut license = license.to_string();
            if words.next_if_eq(&"WITH").is_some() {
                license = format!("{license} WITH {}", words.next()?);
            }
            Some(vec![BTreeSet::from([license])])
        }
    }
}

/// The text of the license of every package in an image, or what is missing.
fn license_texts(
    tree: &Tree,
    allowed: &BTreeMap<Id, Allowed>,
    packages: &BTreeMap<Id, Package>,
) -> Result<Vec<Licensed>, String> {
    let mut texts = Vec::new();
    let mut problems = Vec::new();
    for ((name, version), package) in packages {
        let Some(entry) = allowed.get(&(name.clone(), version.clone())) else {
            continue;
        };
        if package.place != Place::Image {
            if entry.text.is_some() {
                problems.push(format!(
                    "{name} {version}: `text` is only for a package in an image"
                ));
            }
            continue;
        }
        let file = entry.text.as_deref().unwrap_or("LICENSE-MIT");
        let text = if file.contains('/') {
            tree.text(&format!("{WORKSPACE}/{file}"))
                .map(str::to_string)
                .ok_or_else(|| "is not a tracked text file".to_string())
        } else {
            std::fs::read_to_string(package.directory.join(file)).map_err(|error| error.to_string())
        };
        let checked = text
            .map_err(|error| format!("has no license text `{file}`: {error}"))
            .and_then(|text| {
                let missing = missing_texts(&entry.license, &text)?;
                if !missing.is_empty() {
                    Err(format!(
                        "`{file}` does not hold the text of {}",
                        missing.join(" and ")
                    ))
                } else if !file.contains('/') && !names_a_holder(&text) {
                    Err(format!(
                        "`{file}` names no holder of the copyright; write what the package states into a file in {WORKSPACE}/licenses/"
                    ))
                } else {
                    Ok(text)
                }
            });
        match checked {
            Ok(text) => texts.push(Licensed {
                name: name.clone(),
                version: version.clone(),
                license: entry.license.clone(),
                text,
            }),
            Err(problem) => problems.push(format!("{name} {version}: {problem}")),
        }
    }
    if problems.is_empty() {
        Ok(texts)
    } else {
        Err(problems.join("\n"))
    }
}

/// The licenses of the expression `chosen` whose words `text` does not hold,
/// however its lines are broken.
fn missing_texts(chosen: &str, text: &str) -> Result<Vec<String>, String> {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let there = |license: &str| {
        LICENSE_TEXTS
            .iter()
            .any(|(name, words)| *name == license && words.iter().all(|words| text.contains(words)))
    };
    match ways(chosen)?.as_slice() {
        [licenses] => Ok(licenses
            .iter()
            .filter(|license| !there(license))
            .cloned()
            .collect()),
        _ => Err(format!("`{chosen}` leaves a choice open")),
    }
}

/// Whether a line of `text` states a copyright, with a year or the sign before
/// the holder. The conditions of the licenses only mention "the copyright
/// notice", and a form that nobody filled in has one of [`BLANKS`] there.
fn names_a_holder(text: &str) -> bool {
    text.lines().map(str::to_lowercase).any(|line| {
        line.split_once("copyright").is_some_and(|(_, rest)| {
            let rest = rest.trim_start();
            let holder = rest
                .strip_prefix("(c)")
                .or_else(|| rest.strip_prefix('©'))
                .or_else(|| {
                    rest.starts_with(|c: char| c.is_ascii_digit())
                        .then_some(rest)
                });
            holder.is_some_and(|holder| {
                holder.contains(char::is_alphabetic)
                    && !BLANKS.iter().any(|blank| holder.contains(blank))
            })
        })
    })
}

/// Rule 6: the parts of Rust's own library with the texts of their licenses, or
/// what is wrong.
fn library_texts(tree: &Tree, list: &List) -> Result<Vec<Licensed>, String> {
    let mut problems = Vec::new();
    let toolchain = tree
        .text(TOOLCHAIN)
        .and_then(|text| text.parse::<Table>().ok())
        .and_then(|table| {
            table
                .get("toolchain")?
                .get("channel")?
                .as_str()
                .map(str::to_string)
        })
        .ok_or_else(|| format!("{TOOLCHAIN}: names no `toolchain.channel`"))?;
    if toolchain != list.rust {
        problems.push(format!(
            "{LIST}: the licenses of Rust's own library were taken from Rust {}, but {TOOLCHAIN} has {toolchain}; read them again",
            list.rust
        ));
    }
    let names: BTreeSet<&str> = list.library.iter().map(|part| part.name.as_str()).collect();
    if names != BTreeSet::from(LIBRARY) || list.library.len() != LIBRARY.len() {
        problems.push(format!(
            "{LIST}: `library` does not list {LIBRARY:?}, each once"
        ));
    }
    let mut texts = Vec::new();
    for part in &list.library {
        let mut text = String::new();
        for file in &part.texts {
            match tree.text(&format!("{WORKSPACE}/{file}")) {
                Some(more) if text.is_empty() => text = more.to_string(),
                Some(more) => text = format!("{}\n\n{more}", text.trim_end()),
                None => problems.push(format!(
                    "{}: `{file}` is not a tracked text file",
                    part.name
                )),
            }
        }
        match missing_texts(&part.license, &text) {
            Ok(missing) => problems.extend(
                missing
                    .iter()
                    .map(|license| format!("{}: has no text of {license}", part.name)),
            ),
            Err(problem) => problems.push(format!("{}: {problem}", part.name)),
        }
        texts.push(Licensed {
            name: format!("{} of Rust", part.name),
            version: list.rust.clone(),
            license: part.license.clone(),
            text,
        });
    }
    if problems.is_empty() {
        Ok(texts)
    } else {
        Err(problems.join("\n"))
    }
}

/// Reads [`LIST`].
fn list(tree: &Tree) -> Result<List, String> {
    let text = tree
        .text(LIST)
        .ok_or_else(|| format!("{LIST}: is not a tracked text file"))?;
    parse_list(text).map_err(|problem| format!("{LIST}: {problem}"))
}

fn parse_list(text: &str) -> Result<List, String> {
    let mut table = text.parse::<Table>().map_err(|error| error.to_string())?;
    let keys = ["rust", "library", "crates"].map(|key| table.remove(key));
    let [
        Some(Toml::String(rust)),
        Some(Toml::Array(library)),
        Some(Toml::Array(crates)),
    ] = keys
    else {
        return Err(
            "does not hold the text `rust` and the arrays `library` and `crates`".to_string(),
        );
    };
    if let Some(key) = table.keys().next() {
        return Err(format!("`{key}` is not a key of this file"));
    }
    let library = library
        .into_iter()
        .map(parse_part)
        .collect::<Result<_, String>>()?;
    let mut allowed = BTreeMap::new();
    for entry in crates {
        let Toml::Table(mut entry) = entry else {
            return Err("holds an entry that is not a table".to_string());
        };
        let features = names(entry.remove("features"));
        let mut fields = Fields::of(&entry)?;
        let id = (fields.required("name")?, fields.required("version")?);
        let in_entry = |problem: String| format!("{} {}: {problem}", id.0, id.1);
        let read = Allowed {
            features: features
                .ok_or_else(|| in_entry("has no list `features` of names".to_string()))?
                .into_iter()
                .collect(),
            license: fields.required("license").map_err(in_entry)?,
            place: Place::parse(&fields.required("place").map_err(in_entry)?).map_err(in_entry)?,
            purpose: fields.optional("purpose"),
            text: fields.optional("text"),
        };
        fields.finish().map_err(in_entry)?;
        if allowed.insert(id.clone(), read).is_some() {
            return Err(in_entry("is there twice".to_string()));
        }
    }
    Ok(List {
        rust,
        library,
        crates: allowed,
    })
}

fn parse_part(entry: Toml) -> Result<Part, String> {
    let Toml::Table(mut entry) = entry else {
        return Err("`library` holds an entry that is not a table".to_string());
    };
    let texts = names(entry.remove("texts"));
    let mut fields = Fields::of(&entry)?;
    let name = fields.required("name")?;
    let in_entry = |problem: String| format!("{name}: {problem}");
    let part = Part {
        license: fields.required("license").map_err(in_entry)?,
        texts: texts.ok_or_else(|| in_entry("has no list `texts` of names".to_string()))?,
        name: name.clone(),
    };
    fields.finish().map_err(in_entry)?;
    Ok(part)
}

/// The names in an array of TOML that holds nothing else.
fn names(value: Option<Toml>) -> Option<Vec<String>> {
    value?
        .as_array()?
        .iter()
        .map(|name| name.as_str().map(str::to_string))
        .collect()
}

/// The packages that Cargo resolves for the firmware.
fn resolve(root: &Path) -> Result<BTreeMap<Id, Package>, String> {
    let all = metadata(root, None)?;
    let images: Vec<(&str, Json)> = IMAGES
        .iter()
        .map(|image| Ok((image.name, metadata(root, Some(image.target))?)))
        .collect::<Result<_, String>>()?;
    packages(&all, &images, &root.join(WORKSPACE))
}

/// What `cargo metadata` says about the workspace, for every system or for
/// `target`.
fn metadata(root: &Path, target: Option<&str>) -> Result<Json, String> {
    let mut command = Command::new(cargo());
    command
        .args(["metadata", "--locked", "--format-version", "1"])
        .args(["--manifest-path", &format!("{WORKSPACE}/Cargo.toml")])
        .current_dir(root);
    if let Some(target) = target {
        command.args(["--filter-platform", target]);
    }
    let output = command
        .output()
        .map_err(|error| format!("cannot run cargo metadata: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "cargo metadata failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    serde_json::from_slice(&output.stdout)
        .map_err(|error| format!("cargo metadata printed no JSON: {error}"))
}

/// Reads what `cargo metadata` said: about every package in `all`, and about
/// the target of each image, given with its name, in `images`. The packages of
/// `workspace` themselves are left out.
fn packages(
    all: &Json,
    images: &[(&str, Json)],
    workspace: &Path,
) -> Result<BTreeMap<Id, Package>, String> {
    let mut in_image = BTreeSet::new();
    for (name, metadata) in images {
        in_image.extend(reached(metadata, name)?);
    }
    let mut features: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
    for node in items(&all["resolve"]["nodes"])? {
        let names = items(&node["features"])?
            .iter()
            .map(|feature| text(feature).map(str::to_string))
            .collect::<Result<_, String>>()?;
        features.insert(text(&node["id"])?, names);
    }
    let mut direct = BTreeSet::new();
    let mut own = BTreeSet::new();
    let mut resolved = BTreeMap::new();
    for package in items(&all["packages"])? {
        let name = text(&package["name"])?;
        let manifest = Path::new(text(&package["manifest_path"])?);
        match package["source"].as_str() {
            Some(CRATES_IO) => {}
            Some(other) => return Err(format!("{name}: comes from {other}, not from crates.io")),
            None if manifest.starts_with(workspace) => {
                own.insert(text(&package["id"])?);
                if package["license"] != "MIT" {
                    return Err(format!("{name}: is in {WORKSPACE}/, but not under MIT"));
                }
                let programs = targets(package, "bin")?;
                let image = images.iter().filter(|(image, _)| *image == name);
                if !programs.iter().eq(image.map(|(image, _)| image)) {
                    return Err(format!(
                        "{name}: has the programs {programs:?}, but only an image of xtask/src/firmware.rs has one, of its own name"
                    ));
                }
                for dependency in items(&package["dependencies"])? {
                    let to = text(&dependency["name"])?;
                    if dependency["source"].is_null() {
                        continue;
                    }
                    if to == REGISTERS {
                        return Err(format!("{name}: depends on {to} directly"));
                    }
                    let version = text(&dependency["req"])?.trim_start_matches('=');
                    direct.insert((to.to_string(), version.to_string()));
                }
                continue;
            }
            None => return Err(format!("{name}: lies outside {WORKSPACE}/")),
        }
        let id = text(&package["id"])?;
        let place = if in_image.contains(id) {
            Place::Image
        } else {
            Place::Build
        };
        resolved.insert(
            (name.to_string(), text(&package["version"])?.to_string()),
            Package {
                features: features.remove(id).unwrap_or_default(),
                license: package["license"].as_str().unwrap_or_default().to_string(),
                place,
                direct: false,
                directory: manifest.parent().unwrap_or(manifest).to_path_buf(),
            },
        );
    }
    for node in items(&all["resolve"]["nodes"])? {
        let id = text(&node["id"])?;
        for dependency in items(&node["deps"])? {
            let to = text(&dependency["pkg"])?;
            if own.contains(to) && !own.contains(id) {
                return Err(format!(
                    "{id}: uses {to}, which takes the place of a package from crates.io"
                ));
            }
        }
    }
    for id in direct {
        // `=1.2` and `^1.2.3` name no version that a package has.
        let package = resolved
            .get_mut(&id)
            .ok_or_else(|| format!("{WORKSPACE}/ names no exact version of {}", id.0))?;
        package.direct = true;
    }
    Ok(resolved)
}

/// The ids of the packages whose code the program `name` can hold: those that
/// it reaches through ordinary dependencies, without the procedural macros,
/// which run in the compiler.
fn reached(metadata: &Json, name: &str) -> Result<BTreeSet<String>, String> {
    let mut start = None;
    let mut macros = BTreeSet::new();
    for package in items(&metadata["packages"])? {
        let id = text(&package["id"])?;
        if package["source"].is_null() && text(&package["name"])? == name {
            start = Some(id);
        }
        if !targets(package, "proc-macro")?.is_empty() {
            macros.insert(id);
        }
    }
    let mut dependencies: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for node in items(&metadata["resolve"]["nodes"])? {
        let mut ordinary = Vec::new();
        for dependency in items(&node["deps"])? {
            let id = text(&dependency["pkg"])?;
            let kinds = items(&dependency["dep_kinds"])?;
            if kinds.iter().any(|kind| kind["kind"].is_null()) && !macros.contains(id) {
                ordinary.push(id);
            }
        }
        dependencies.insert(text(&node["id"])?, ordinary);
    }
    let start = start.ok_or_else(|| format!("{WORKSPACE}/ has no package `{name}`"))?;
    let mut found = BTreeSet::new();
    let mut open = vec![start];
    while let Some(id) = open.pop() {
        if found.insert(id.to_string()) {
            open.extend(dependencies.get(id).into_iter().flatten());
        }
    }
    Ok(found)
}

/// The names of the targets of this kind that `package` builds.
fn targets<'a>(package: &'a Json, kind: &str) -> Result<Vec<&'a str>, String> {
    let mut names = Vec::new();
    for target in items(&package["targets"])? {
        if items(&target["kind"])?.iter().any(|found| found == kind) {
            names.push(text(&target["name"])?);
        }
    }
    Ok(names)
}

fn items(value: &Json) -> Result<&[Json], String> {
    value
        .as_array()
        .map(Vec::as_slice)
        .ok_or_else(|| "cargo metadata printed something else than expected".to_string())
}

fn text(value: &Json) -> Result<&str, String> {
    value
        .as_str()
        .ok_or_else(|| "cargo metadata printed something else than expected".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const EMBASSY: &str = "registry+https://example.invalid#embassy-rp@0.10.0";

    /// What `cargo metadata` says of a workspace whose image `image` uses
    /// `embassy-rp`, which uses the macro `mac` and, in its build script,
    /// `tool`; `mac` uses `inner`, and `other` is only locked.
    fn metadata() -> Json {
        let package = |name: &str, version: &str, license: &str, kind: &str| {
            serde_json::json!({
                "name": name, "version": version, "license": license,
                "id": format!("registry+https://example.invalid#{name}@{version}"),
                "source": CRATES_IO, "targets": [{ "kind": [kind], "name": name }],
                "dependencies": [],
                "manifest_path": format!("/cargo/{name}-{version}/Cargo.toml"),
            })
        };
        let node = |id: &str, features: &[&str], deps: &[(&str, Option<&str>)]| {
            let deps: Vec<Json> = deps
                .iter()
                .map(|(to, kind)| {
                    serde_json::json!({
                        "pkg": format!("registry+https://example.invalid#{to}"),
                        "dep_kinds": [{ "kind": kind, "target": null }],
                    })
                })
                .collect();
            serde_json::json!({ "id": id, "features": features, "deps": deps })
        };
        let registry = |name: &str| format!("registry+https://example.invalid#{name}");
        serde_json::json!({
            "packages": [
                {
                    "name": "image", "version": "0.0.0", "license": "MIT", "id": "path#image",
                    "source": null, "targets": [{ "kind": ["bin"], "name": "image" }],
                    "manifest_path": "/kyto/firmware/image/Cargo.toml",
                    "dependencies": [{ "name": "embassy-rp", "source": CRATES_IO, "req": "=0.10.0" }],
                },
                package("embassy-rp", "0.10.0", "MIT OR Apache-2.0", "lib"),
                package("rp-pac", "7.0.0", "BSD-3-Clause", "lib"),
                package("mac", "1.0.0", "MIT", "proc-macro"),
                package("inner", "1.0.0", "(MIT OR Apache-2.0) AND Unicode-3.0", "lib"),
                package("tool", "1.0.0", "Apache-2.0", "lib"),
                package("other", "1.0.0", "Unlicense/MIT", "lib"),
            ],
            "resolve": { "nodes": [
                node("path#image", &[], &[("embassy-rp@0.10.0", None)]),
                node(EMBASSY, &["rt"], &[
                    ("rp-pac@7.0.0", None), ("mac@1.0.0", None), ("tool@1.0.0", Some("build")),
                ]),
                node(&registry("rp-pac@7.0.0"), &[], &[]),
                node(&registry("mac@1.0.0"), &[], &[("inner@1.0.0", None)]),
                node(&registry("inner@1.0.0"), &[], &[]),
                node(&registry("tool@1.0.0"), &[], &[]),
                node(&registry("other@1.0.0"), &[], &[]),
            ] },
        })
    }

    const LISTED: &str = r#"rust = "1.99.0"
    library = [
        { name = "core", license = "MIT AND Unicode-3.0", texts = ["licenses/rust.txt", "licenses/rust-unicode.txt"] },
        { name = "compiler_builtins", license = "MIT AND Apache-2.0 WITH LLVM-exception", texts = ["licenses/rust-compiler-builtins.txt", "licenses/rust-libm.txt"] },
    ]
    crates = [
        { name = "embassy-rp", version = "0.10.0", features = ["rt"], license = "MIT", place = "image", purpose = "the chip" },
        { name = "rp-pac", version = "7.0.0", features = [], license = "BSD-3-Clause", place = "image", text = "licenses/rp-pac.txt" },
        { name = "mac", version = "1.0.0", features = [], license = "MIT", place = "build" },
        { name = "inner", version = "1.0.0", features = [], license = "MIT AND Unicode-3.0", place = "build" },
        { name = "tool", version = "1.0.0", features = [], license = "Apache-2.0", place = "build" },
        { name = "other", version = "1.0.0", features = [], license = "MIT", place = "build" },
    ]"#;

    fn read(metadata: &Json) -> Result<BTreeMap<Id, Package>, String> {
        let images = [("image", metadata.clone())];
        packages(metadata, &images, Path::new("/kyto/firmware"))
    }

    /// What the step finds when `from` is `to` in the list.
    fn problems(from: &str, to: &str) -> Vec<String> {
        assert!(LISTED.contains(from), "{from}");
        let list = parse_list(&LISTED.replacen(from, to, 1)).unwrap();
        compare(&list.crates, &read(&metadata()).unwrap())
    }

    #[test]
    fn a_list_of_what_cargo_resolves_passes() {
        assert_eq!(problems("crates", "crates"), Vec::<String>::new());
    }

    #[test]
    fn a_package_is_in_the_image_only_through_ordinary_dependencies() {
        let packages = read(&metadata()).unwrap();
        let places: Vec<(&str, &str)> = packages
            .iter()
            .map(|((name, _), package)| (name.as_str(), package.place.name()))
            .collect();
        assert_eq!(
            places,
            [
                ("embassy-rp", "image"),
                ("inner", "build"),
                ("mac", "build"),
                ("other", "build"),
                ("rp-pac", "image"),
                ("tool", "build"),
            ]
        );
    }

    #[test]
    fn every_difference_from_the_list_is_a_problem() {
        let tool = r#"{ name = "tool", version = "1.0.0", features = [], license = "Apache-2.0", place = "build" },"#;
        let more = format!("{tool}{}", tool.replace("tool", "more"));
        for (from, to, expected) in [
            (tool, "", "tool 1.0.0: is not in"),
            (tool, more.as_str(), "more 1.0.0: is in"),
            (r#""7.0.0""#, r#""7.0.1""#, "rp-pac 7.0.0: is not in"),
            (r#"["rt"]"#, "[]", "embassy-rp 0.10.0: has the features"),
            (r#"["rt"]"#, r#"["log", "rt"]"#, "has the features"),
            (r#""image", text"#, r#""build", text"#, "belongs to `image`"),
            (r#", purpose = "the chip""#, "", "states its purpose"),
            (r#""BSD-3-Clause""#, r#""MIT""#, "offers `BSD-3-Clause`"),
            (
                r#""MIT", place = "image""#,
                r#""Apache-2.0", place = "image""#,
                "offers MIT",
            ),
        ] {
            let found = problems(from, to).join("\n");
            assert!(found.contains(expected), "{expected}: {found}");
        }
    }

    #[test]
    fn a_license_is_one_that_the_package_offers_and_the_place_allows() {
        let both = "(MIT OR Apache-2.0) AND Unicode-3.0";
        for (chosen, offered, place, fits) in [
            ("MIT", "MIT OR Apache-2.0", Place::Image, true),
            ("MIT", "Apache-2.0 / MIT", Place::Image, true),
            ("Apache-2.0", "MIT OR Apache-2.0", Place::Image, false),
            ("Apache-2.0", "Apache-2.0", Place::Image, true),
            ("GPL-3.0-only", "GPL-3.0-only", Place::Build, false),
            ("MIT", "MIT AND GPL-3.0-only", Place::Image, false),
            ("MIT AND Unicode-3.0", both, Place::Build, true),
            ("Apache-2.0 AND Unicode-3.0", both, Place::Build, false),
            ("MIT AND Unicode-3.0", both, Place::Image, false),
            ("MIT", both, Place::Build, false),
            (
                "MIT OR Apache-2.0",
                "MIT OR Apache-2.0",
                Place::Image,
                false,
            ),
            (
                "Apache-2.0 WITH LLVM-exception",
                "Apache-2.0 WITH LLVM-exception",
                Place::Image,
                false,
            ),
            ("MIT", "", Place::Image, false),
            ("MIT", "MIT OR", Place::Image, false),
            ("MIT", "(MIT", Place::Image, false),
            ("MIT", "MIT Apache-2.0", Place::Image, false),
        ] {
            let result = license_fits(chosen, offered, place);
            assert_eq!(result.is_ok(), fits, "{chosen} of {offered}: {result:?}");
        }
    }

    #[test]
    fn a_dependency_is_exact_and_comes_from_crates_io() {
        for (pointer, value, expected) in [
            (
                "/packages/0/dependencies/0/req",
                "^0.10.0",
                "no exact version",
            ),
            (
                "/packages/0/dependencies/0/req",
                "=0.10",
                "no exact version",
            ),
            ("/packages/0/dependencies/0/name", "rp-pac", "directly"),
            (
                "/packages/2/source",
                "git+https://example.invalid",
                "not from crates.io",
            ),
            (
                "/packages/0/manifest_path",
                "/kyto/tools/Cargo.toml",
                "lies outside",
            ),
            ("/packages/0/license", "Apache-2.0", "not under MIT"),
        ] {
            let mut metadata = metadata();
            *metadata.pointer_mut(pointer).expect("the pointer fits") = value.into();
            let problem = read(&metadata).expect_err(expected);
            assert!(problem.contains(expected), "{problem}");
        }
    }

    #[test]
    fn a_program_that_is_no_image_is_a_problem() {
        let mut metadata = metadata();
        let mut other = metadata["packages"][0].clone();
        other["name"] = "other-image".into();
        other["id"] = "path#other-image".into();
        // A library of the workspace is none.
        other["targets"] = serde_json::json!([{ "kind": ["lib"], "name": "other-image" }]);
        let packages = |metadata: &mut Json, package: Json| {
            let all = metadata["packages"].as_array_mut().unwrap();
            all.push(package);
            let result = read(metadata);
            metadata["packages"].as_array_mut().unwrap().pop();
            result
        };
        assert!(packages(&mut metadata, other.clone()).is_ok());
        other["targets"] = serde_json::json!([
            { "kind": ["custom-build"], "name": "build-script-build" },
            { "kind": ["bin"], "name": "other-image" },
        ]);
        let problem = packages(&mut metadata, other).unwrap_err();
        assert!(
            problem.starts_with("other-image: has the programs"),
            "{problem}"
        );
        // A second program of an image, one of another name, and none.
        let program = |name: &str| serde_json::json!({ "kind": ["bin"], "name": name });
        for programs in [
            vec![program("image"), program("extra")],
            vec![program("extra")],
            vec![],
        ] {
            metadata["packages"][0]["targets"] = programs.into();
            let problem = read(&metadata).unwrap_err();
            assert!(problem.starts_with("image: has the programs"), "{problem}");
        }
    }

    #[test]
    fn a_package_that_takes_the_place_of_one_from_crates_io_is_a_problem() {
        let mut metadata = metadata();
        let rp_pac = &mut metadata["packages"][2];
        assert_eq!(rp_pac["name"], "rp-pac");
        rp_pac["source"] = Json::Null;
        rp_pac["license"] = "MIT".into();
        rp_pac["manifest_path"] = "/kyto/firmware/rp-pac/Cargo.toml".into();
        let problem = read(&metadata).unwrap_err();
        assert!(problem.contains("takes the place of"), "{problem}");
    }

    #[test]
    fn a_list_with_unknown_or_missing_keys_is_refused() {
        for (from, to) in [
            ("crates", "packages"),
            ("purpose", "reason"),
            (r#"features = ["rt"]"#, r#"features = "rt""#),
            (r#""image""#, r#""chip""#),
            (r#"license = "MIT", "#, ""),
            (r#""inner""#, r#""mac""#),
            ("library", "libraries"),
            (r#"rust = "1.99.0""#, "rust = 1.99"),
            (r#"rust = "1.99.0""#, "rust = \"1.99.0\"\n more = 1"),
            ("texts", "text"),
            (r#"license = "MIT AND Unicode-3.0", "#, ""),
        ] {
            assert!(parse_list(&LISTED.replacen(from, to, 1)).is_err(), "{to}");
        }
    }

    #[test]
    fn every_word_that_leads_to_the_one_time_memory_is_found() {
        let found = |path: &str, line: &str| words(&Tree::from_files(&[(path, line)]));
        for (word, _) in ONE_TIME {
            for line in [
                format!("use some::{word};"),
                format!("{word}(1, 2);"),
                format!("r#{word}"),
                format!("// not even {word} in a comment"),
            ] {
                let found = found("firmware/image/src/main.rs", &line);
                let start = format!("firmware/image/src/main.rs:1: names `{word}`: ");
                assert_eq!(found.len(), 1, "{line}: {found:?}");
                assert!(found[0].starts_with(&start), "{line}: {found:?}");
            }
        }
        for line in [
            "let block = embassy_rp::dma::Channel::regs;",
            "let channel = p.DMA_CH0.regs /* here */ ();",
        ] {
            assert_eq!(found("firmware/image/src/main.rs", line).len(), 1, "{line}");
        }
        // Files that the compiler could take in under any name.
        for path in ["firmware/image/table.in", "firmware/image/memory.x"] {
            assert_eq!(found(path, "pac::OTP").len(), 1, "{path}");
        }
        for (path, line) in [
            ("firmware/a.rs", "use embassy_rp::pac::psm::regs::Wdsel;"),
            (
                "firmware/a.rs",
                "peripherals.DMA_CH0; pac::OTP_DATA; adopt(); Regs()",
            ),
            ("firmware/README.md", "It never writes the OTP."),
            ("firmware/licenses/a.txt", "otp"),
            ("firmware/Cargo.lock", "otp"),
            (LIST, "otp"),
            ("tools/a.rs", "otp"),
        ] {
            assert_eq!(words(&Tree::from_files(&[(path, line)])), [""; 0], "{line}");
        }
    }

    #[test]
    fn other_versions_need_the_words_to_be_read_again() {
        let mut packages = read(&metadata()).unwrap();
        assert!(unread_versions(&packages).is_empty());
        let id = |version: &str| ("rp-pac".to_string(), version.to_string());
        let package = packages.remove(&id("7.0.0")).unwrap();
        packages.insert(id("7.1.0"), package);
        let problems = unread_versions(&packages);
        assert_eq!(problems.len(), 1);
        assert!(problems[0].starts_with("rp-pac 7.1.0: "));
    }

    #[test]
    fn a_missing_or_wrong_license_text_is_a_problem() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let tree = Tree::load(root).unwrap();
        let mut packages = read(&metadata()).unwrap();
        packages.retain(|(name, _), _| name == "rp-pac");
        let texts = |text: &str| {
            let list = parse_list(&LISTED.replacen("licenses/rp-pac.txt", text, 1)).unwrap();
            license_texts(&tree, &list.crates, &packages)
        };
        let found = texts("licenses/rp-pac.txt").unwrap();
        assert!(found[0].text.starts_with("Copyright"));
        assert!(
            texts("licenses/none.txt")
                .unwrap_err()
                .contains("not a tracked text file")
        );
        // The text of another license.
        assert!(
            texts("licenses/void.txt")
                .unwrap_err()
                .contains("does not hold the text")
        );
        // Not in a package that is not on this machine either.
        assert!(
            texts("LICENSE")
                .unwrap_err()
                .contains("has no license text")
        );
    }

    #[test]
    fn every_license_of_a_package_needs_its_text() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let text = |name: &str| {
            std::fs::read_to_string(root.join("firmware/licenses").join(name)).unwrap()
        };
        let (mit, bsd) = (text("void.txt"), text("rp-pac.txt"));
        let mut packages = read(&metadata()).unwrap();
        packages.retain(|(name, _), _| name == "rp-pac");
        let texts = |license: &str, text: &str| {
            let list = parse_list(&LISTED.replacen("BSD-3-Clause", license, 1)).unwrap();
            let tree = Tree::from_files(&[("firmware/licenses/rp-pac.txt", text)]);
            license_texts(&tree, &list.crates, &packages)
        };
        let both = "MIT AND BSD-3-Clause";
        assert!(texts(both, &format!("{mit}\n{bsd}")).is_ok());
        for (license, text, expected) in [
            (both, &mit, "does not hold the text of BSD-3-Clause"),
            (both, &bsd, "does not hold the text of MIT"),
            ("MIT OR BSD-3-Clause", &mit, "leaves a choice open"),
        ] {
            let problem = texts(license, text).unwrap_err();
            assert!(problem.ends_with(expected), "{problem}");
        }
    }

    #[test]
    fn a_license_text_in_a_package_names_a_holder() {
        for (text, names) in [
            ("MIT License\n\nCopyright (c) 2016 A Person\n", true),
            ("Copyright © 2018–2026 A Person", true),
            ("  copyright 2018 The Developers of a Project", true),
            ("Portions copyright (c) an organization", true),
            (
                "Copyright (c) 2016 A Person <someone@example.invalid>",
                true,
            ),
            (
                "The above copyright notice and this permission notice",
                false,
            ),
            ("THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE", false),
            ("Copyright (c) <year> <copyright holders>", false),
            // Each of the blanks alone.
            ("Copyright (c) <year> A Person", false),
            ("Copyright (c) [year] A Person", false),
            ("Copyright (c) 2024 [fullname]", false),
            ("Copyright (c) YYYY A Person", false),
            ("Copyright (c) 2024 <copyright holders>", false),
            ("Copyright (c) 2024", false),
            ("Copyright 2024.", false),
            ("", false),
        ] {
            assert_eq!(names_a_holder(text), names, "{text}");
        }
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let mut packages = read(&metadata()).unwrap();
        packages.retain(|(name, _), _| name == "rp-pac");
        // This directory stands for the package, and the file for its license.
        for package in packages.values_mut() {
            package.directory = root.join("firmware/licenses");
        }
        let texts = |license: &str, file: &str| {
            let listed = LISTED.replacen("BSD-3-Clause", license, 1).replacen(
                "licenses/rp-pac.txt",
                file,
                1,
            );
            let list = parse_list(&listed).unwrap();
            license_texts(&Tree::from_files(&[]), &list.crates, &packages)
        };
        assert!(texts("BSD-3-Clause", "rp-pac.txt").is_ok());
        let problem = texts("MIT", "sha2-const-stable.txt").unwrap_err();
        assert!(problem.contains("names no holder"), "{problem}");
    }

    #[test]
    fn the_library_of_rust_has_the_texts_of_its_licenses() {
        // The texts of the repository, with the toolchain that the list names.
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let repository = Tree::load(root).unwrap();
        let mut files: Vec<(&str, &str)> = repository
            .texts()
            .filter(|(path, _)| path.starts_with("firmware/licenses/"))
            .collect();
        files.push((TOOLCHAIN, "[toolchain]\nchannel = \"1.99.0\"\n"));
        files.push((
            "firmware/licenses/exception.txt",
            "LLVM Exceptions to the Apache 2.0 License",
        ));
        let tree = Tree::from_files(&files);
        let texts = |from: &str, to: &str| {
            assert!(LISTED.contains(from), "{from}");
            let list = parse_list(&LISTED.replacen(from, to, 1)).unwrap();
            library_texts(&tree, &list)
        };
        let found = texts("rust", "rust").unwrap();
        let names: Vec<&str> = found.iter().map(|part| part.name.as_str()).collect();
        assert_eq!(names, ["core of Rust", "compiler_builtins of Rust"]);
        assert!(found[0].text.contains("The Rust Project Contributors"));
        assert!(found[0].text.contains("Unicode, Inc."));
        let core = r#"{ name = "core""#;
        let twice = format!(r#"{core}, license = "MIT", texts = ["licenses/rust.txt"] }}, {core}"#);
        for (from, to, expected) in [
            ("1.99.0", "1.98.0", "read them again"),
            (r#""core""#, r#""std""#, "does not list"),
            (core, twice.as_str(), "does not list"),
            (
                "licenses/rust.txt",
                "licenses/none.txt",
                "not a tracked text file",
            ),
            (r#"licenses/rust.txt", ""#, "", "has no text of MIT"),
            (
                r#", "licenses/rust-unicode.txt""#,
                "",
                "has no text of Unicode-3.0",
            ),
            (
                "licenses/rust-compiler-builtins.txt",
                "licenses/rust.txt",
                "has no text of Apache-2.0 WITH",
            ),
            // The exception without the license that it belongs to.
            (
                r#"licenses/rust-compiler-builtins.txt", "licenses/rust-libm.txt"#,
                r#"licenses/rust.txt", "licenses/exception.txt"#,
                "has no text of Apache-2.0 WITH",
            ),
            (
                "MIT AND Unicode-3.0",
                "MIT OR Unicode-3.0",
                "leaves a choice open",
            ),
        ] {
            let problem = texts(from, to).unwrap_err();
            assert!(problem.contains(expected), "{expected}: {problem}");
        }
    }
}
