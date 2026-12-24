//! The files step: where the files of the repository lie, which kinds of file
//! it holds, how large a file may be and which paths a KiCad file may name.
//!
//! # Rules
//!
//! 1. **Directories.** A tracked entry lies at the root or below one of
//!    [`DIRECTORIES`]; the license of a file follows from its directory, so a
//!    new directory is added there on purpose. No entry is a submodule, and
//!    none at the root is a symbolic link: both could bring in a directory
//!    that is not in the list. The [`DESIGN`] directories hold the design
//!    files, in directories below them, and only regular files. KiCad files
//!    lie nowhere else but in [`CHECK_FILES`].
//! 2. **Kinds.** Files that a design tool keeps for itself, exports, images,
//!    PDF files and archives are not tracked, by their extension. A design
//!    directory holds only the kinds in [`SOURCES`]. A file outside [`TOOLS`]
//!    is UTF-8 text, so that a kind without a rule of its own does not pass
//!    either.
//! 3. **Size.** A file holds at most [`MAX_SIZE`] bytes.
//! 4. **Paths.** A library table names a library in the repository, relative
//!    to the project as `${KIPRJMOD}/...`, or one of KiCad's own libraries
//!    through the variable of its container image. A footprint names its 3D
//!    model in the same two ways. A file of a sheet or of a simulation model
//!    and the directory of the plots are named relative to the file that names
//!    them, and no path in a project file leaves the repository. No string of a
//!    KiCad file is a path on one machine, except where it is the name of a net
//!    or a sheet, and no KiCad file has another file or an image embedded in
//!    it.
//! 5. **Third-party models.** A model from another maker is tracked only when
//!    [`REGISTER`] lists it with its digest and a license that was checked.
//!    While the license is [`UNCHECKED`], the register holds only where the
//!    model was downloaded from and the digest of the download.
//!
//! The step finds mistakes. It does not find a file whose content is not what
//! its name says, or an image inside an SVG file.

use std::collections::BTreeSet;
use std::path::Path;

use serde_json::Value as Json;
use sha2::{Digest, Sha256};
use toml::{Table, Value as Toml};

use crate::check::Facts;
use crate::fields::{Fields, is_sha256};
use crate::repo::{self, Entry, Tree};
use crate::sexpr::{self, Node};

/// The directories at the root of the repository.
pub const DIRECTORIES: [&str; 11] = [
    ".cargo",
    ".githooks",
    ".github",
    "bench",
    "docs",
    "electrical",
    "firmware",
    "mechanical",
    "mockups",
    "tools",
    "xtask",
];

/// The directories of the design files.
pub const DESIGN: [&str; 4] = ["bench", "electrical", "mechanical", "mockups"];

/// The directory of the files that the checks of the design tools use. Its
/// KiCad files are no design: the checks try themselves on them.
pub const CHECK_FILES: &str = "xtask/design/";

/// The directory of the programs, whose recordings and boot images are not
/// text.
const TOOLS: &str = "tools/";

/// The kinds of file, by extension, that a design directory holds, besides the
/// library tables: KiCad's sources, models in Python, text, tables and
/// drawings.
const SOURCES: [&str; 12] = [
    "csv",
    "kicad_dru",
    "kicad_jobset",
    "kicad_mod",
    "kicad_pcb",
    "kicad_pro",
    "kicad_sch",
    "kicad_sym",
    "md",
    "py",
    "svg",
    "toml",
];

/// The lists of a KiCad file whose strings name nets and sheets, which start
/// with `/` as a path does.
const NAMES: [&str; 5] = ["add_net", "last_netname", "net", "net_name", "sheetname"];

/// The names of KiCad's library tables.
const LIBRARY_TABLES: [&str; 2] = ["fp-lib-table", "sym-lib-table"];

/// The kinds of 3D model, tracked only as rule 5 allows.
const MODELS: [&str; 18] = [
    "3mf", "amf", "brep", "brp", "dae", "fbx", "glb", "gltf", "iges", "igs", "obj", "ply", "step",
    "stl", "stp", "stpz", "vrml", "wrl",
];

/// The kinds of manufacturing output that nothing else in the repository uses.
/// KiCad gives Gerber files the extension of their layer unless it is told
/// otherwise; [`is_inner_layer`] knows those of the inner layers.
const OUTPUTS: [&str; 19] = [
    "cvg", "d356", "drl", "dxf", "gba", "gbl", "gbo", "gbp", "gbr", "gbrjob", "gbs", "gcode",
    "gko", "gm1", "gta", "gtl", "gto", "gtp", "gts",
];

/// The kinds of file whose content a text search cannot read.
const OPAQUE: [&str; 29] = [
    "7z", "avif", "bmp", "bz2", "dmg", "dng", "gif", "gz", "heic", "heif", "ico", "jpeg", "jpg",
    "jxl", "pdf", "png", "psd", "rar", "svgz", "tar", "tbz2", "tgz", "tif", "tiff", "txz", "webp",
    "xz", "zip", "zst",
];

/// The largest tracked file, in bytes.
pub const MAX_SIZE: usize = 10 * 1024 * 1024;

/// The list of the third-party models.
pub const REGISTER: &str = "mechanical/third-party-models.toml";

/// The license of a model whose license nobody has checked.
pub const UNCHECKED: &str = "unchecked";

/// The directories at the root of a file system below which the files of one
/// machine lie. A path that starts with any other name after its first `/`
/// may be the name of a net or a sheet.
const LOCAL_ROOTS: [&str; 16] = [
    "Applications",
    "Library",
    "Users",
    "Volumes",
    "etc",
    "home",
    "media",
    "mnt",
    "opt",
    "private",
    "root",
    "run",
    "srv",
    "tmp",
    "usr",
    "var",
];

/// What else a path on one machine starts with: a file address, a home
/// directory or a network share.
const LOCAL_STARTS: [&str; 4] = ["file:", "~/", "${HOME}", "\\\\"];

/// The files step. The number of files and the largest one become facts.
pub fn run(root: &Path, facts: &mut Facts) -> Result<(), String> {
    let tree = Tree::load(root)?;
    let sizes: Vec<(usize, &str)> = tree
        .entries()
        .filter_map(|(path, entry)| match entry {
            Entry::File(bytes) => Some((bytes.len(), path)),
            Entry::Symlink | Entry::Submodule => None,
        })
        .collect();
    facts.push(("files".to_string(), sizes.len().to_string()));
    if let Some((size, path)) = sizes.iter().max() {
        facts.push(("largest".to_string(), format!("{path}, {size} bytes")));
    }
    let problems = check(&tree);
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems.join("\n"))
    }
}

/// Every problem of the tracked entries of `tree`.
pub fn check(tree: &Tree) -> Vec<String> {
    let (models, mut problems) = third_party_models(tree);
    for (path, entry) in tree.entries() {
        let found = [
            directory_problem(path, entry),
            kind_problem(path, &models).or_else(|| text_problem(path, entry, &models)),
            size_problem(entry),
        ];
        problems.extend(
            found
                .into_iter()
                .flatten()
                .map(|problem| format!("{path}: {problem}")),
        );
        if let Entry::File(bytes) = entry
            && is_kicad(path)
            && let Ok(text) = std::str::from_utf8(bytes)
        {
            check_kicad_file(tree, path, text, &mut problems);
        }
    }
    problems
}

/// The last component of `path`.
fn file_name(path: &str) -> &str {
    path.rsplit_once('/').map_or(path, |(_, name)| name)
}

/// The extension of `path` in lower case. A name that starts with its only dot
/// has one too, so `.kicad_pcb` is a board.
fn kind(path: &str) -> Option<String> {
    let (_, extension) = file_name(path).rsplit_once('.')?;
    Some(extension.to_ascii_lowercase())
}

/// Whether `path` names a file of KiCad.
fn is_kicad(path: &str) -> bool {
    LIBRARY_TABLES.contains(&file_name(path))
        || kind(path).is_some_and(|kind| kind.starts_with("kicad_"))
}

/// Whether `path` lies in a design directory.
fn in_design(path: &str) -> bool {
    path.split_once('/')
        .is_some_and(|(first, _)| DESIGN.contains(&first))
}

/// Rule 1.
fn directory_problem(path: &str, entry: &Entry) -> Option<String> {
    let mut parts = path.split('/');
    let first = parts.next().unwrap_or_default();
    let below = parts.next().is_some();
    let known = DIRECTORIES.contains(&first);
    if below && !known {
        return Some(format!(
            "`{first}` is not a directory of this repository; xtask/src/files.rs lists them"
        ));
    }
    match entry {
        Entry::Submodule => {
            return Some("is a submodule; this repository holds its files itself".to_string());
        }
        Entry::Symlink if !below => {
            return Some("is a symbolic link at the root, where it may stand for a directory that xtask/src/files.rs does not list".to_string());
        }
        Entry::Symlink if DESIGN.contains(&first) => {
            return Some("is not a regular file; a design directory holds only those".to_string());
        }
        Entry::Symlink | Entry::File(_) => {}
    }
    if in_design(path) {
        let alone = parts.next().is_none();
        let page = path == REGISTER || file_name(path) == "README.md";
        return (alone && !page).then(|| {
            format!("lies directly in `{first}`; keep it in the directory of its module or part")
        });
    }
    (is_kicad(path) && !path.starts_with(CHECK_FILES)).then(|| {
        format!(
            "is a KiCad file outside the design directories {}",
            DESIGN.join(", ")
        )
    })
}

/// Rule 2, with the third-party models that rule 5 allows.
fn kind_problem(path: &str, models: &BTreeSet<String>) -> Option<String> {
    let kind = kind(path);
    let is = |kinds: &[&str]| kind.as_deref().is_some_and(|kind| kinds.contains(&kind));
    let local_directory = path.split('/').any(|part| {
        matches!(part, ".history" | ".venv" | "__pycache__") || part.ends_with("-backups")
    });
    let backup = kind.as_deref().is_some_and(|kind| kind.ends_with("-bak"))
        || file_name(path).starts_with("_autosave-");
    if local_directory
        || backup
        || is(&["kicad_prl", "lck", "pyc"])
        || file_name(path) == "fp-info-cache"
    {
        return Some("is a file that a design tool keeps for itself, not a source".to_string());
    }
    if is(&MODELS) {
        return (!models.contains(path)).then(|| {
            format!("is a 3D model that {REGISTER} does not list as a file with a checked license; exports are not tracked")
        });
    }
    if is(&OUTPUTS) || kind.as_deref().is_some_and(is_inner_layer) {
        return Some("is an output generated from a source, which is not tracked".to_string());
    }
    if is(&OPAQUE) {
        return Some(
            "is an image other than SVG, a PDF file or an archive, which a text search cannot read"
                .to_string(),
        );
    }
    // The extension counts as it is written here.
    let source = SOURCES
        .iter()
        .any(|source| path.ends_with(&format!(".{source}")))
        || LIBRARY_TABLES.contains(&file_name(path));
    (in_design(path) && !source).then(|| {
        format!(
            "is not a kind of design file; a design directory holds library tables and .{} files",
            SOURCES.join(", .")
        )
    })
}

/// Whether `kind` is the extension that KiCad gives the Gerber file of an inner
/// layer: `g` and the number of the layer.
fn is_inner_layer(kind: &str) -> bool {
    kind.strip_prefix('g')
        .is_some_and(|number| number.parse::<u8>().is_ok())
}

/// The part of rule 2 that reads the content.
fn text_problem(path: &str, entry: &Entry, models: &BTreeSet<String>) -> Option<String> {
    let Entry::File(bytes) = entry else {
        return None;
    };
    let text = path.starts_with(TOOLS) || models.contains(path);
    (!text && std::str::from_utf8(bytes).is_err())
        .then(|| format!("is not UTF-8 text; only `{TOOLS}` holds other files"))
}

/// Rule 3.
fn size_problem(entry: &Entry) -> Option<String> {
    match entry {
        Entry::File(bytes) if bytes.len() > MAX_SIZE => Some(format!(
            "holds {} bytes; the largest file may hold {MAX_SIZE}",
            bytes.len()
        )),
        _ => None,
    }
}

/// Rule 4 on one KiCad file.
fn check_kicad_file(tree: &Tree, path: &str, text: &str, problems: &mut Vec<String>) {
    if matches!(kind(path).as_deref(), Some("kicad_pro" | "kicad_jobset")) {
        match serde_json::from_str(text) {
            Ok(json) => check_json(path, &json, problems),
            Err(error) => problems.push(format!("{path}: is not valid JSON: {error}")),
        }
        return;
    }
    match sexpr::parse(text) {
        Ok(nodes) => {
            for node in &nodes {
                node.walk(&mut |node| {
                    if let Some(problem) = node_problem(tree, path, node) {
                        problems.push(format!("{path}:{}: {problem}", node.line));
                    }
                });
            }
        }
        Err(problem) => problems.push(format!("{path}:{problem}")),
    }
}

/// Every path that leaves the repository among the strings of a project file.
fn check_json(path: &str, json: &Json, problems: &mut Vec<String>) {
    // The names of nets and sheets, which start with `/`, are only in these
    // settings and in the reasons of exclusions.
    let names = |key: &str| {
        matches!(
            key,
            "net_settings" | "component_class_settings" | "drc_exclusions" | "erc_exclusions"
        )
    };
    let mut open = vec![(json, false)];
    while let Some((value, in_names)) = open.pop() {
        match value {
            Json::String(_) if in_names => {}
            Json::String(text) if is_absolute(text) => {
                problems.push(format!("{path}: names a path on one machine: `{text}`"));
            }
            // KiCad keeps the places of the last exports.
            Json::String(text) if text.starts_with("../") && leaves(path, text) => {
                problems.push(format!(
                    "{path}: names a path outside the repository: `{text}`"
                ));
            }
            Json::Array(items) => open.extend(items.iter().map(|item| (item, in_names))),
            Json::Object(entries) => open.extend(
                entries
                    .iter()
                    .map(|(key, value)| (value, in_names || names(key))),
            ),
            _ => {}
        }
    }
}

/// What is wrong with one list of a KiCad file, apart from the lists inside it.
fn node_problem(tree: &Tree, path: &str, node: &Node) -> Option<String> {
    let name = node.name().unwrap_or_default();
    let argument = node.argument();
    let holds = |name: &str| node.items().iter().any(|item| item.name() == Some(name));
    let problem = match name {
        "uri" if LIBRARY_TABLES.contains(&file_name(path)) => {
            library_problem(tree, path, argument.unwrap_or_default())
        }
        "model" if matches!(kind(path).as_deref(), Some("kicad_pcb" | "kicad_mod")) => {
            model_problem(tree, path, argument.unwrap_or_default())
        }
        "embedded_files" if holds("file") => Some("has another file embedded in it".to_string()),
        "image" if holds("data") => Some("has an image embedded in it".to_string()),
        "outputdirectory" | "sheetfile" => relative_problem(path, argument?),
        "property" if matches!(argument, Some("Sheetfile" | "Sim.Library")) => {
            relative_problem(path, node.items().get(2)?.text()?)
        }
        "property" if argument == Some("Sheetname") => return None,
        name if NAMES.contains(&name) => return None,
        _ => None,
    };
    problem.or_else(|| {
        node.items()
            .iter()
            .filter_map(Node::text)
            .find(|text| is_local(text))
            .map(|text| format!("names a path on one machine: `{text}`"))
    })
}

/// Whether `text` starts like a path on one machine.
fn is_local(text: &str) -> bool {
    let drive =
        matches!(text.as_bytes(), [letter, b':', b'/' | b'\\', ..] if letter.is_ascii_alphabetic());
    let below_root = text.starts_with('/')
        && text
            .trim_start_matches('/')
            .split_once('/')
            .is_some_and(|(first, _)| LOCAL_ROOTS.contains(&first));
    drive || below_root || LOCAL_STARTS.iter().any(|start| text.starts_with(start))
}

/// Whether `text`, read as a path, does not start from the project.
fn is_absolute(text: &str) -> bool {
    is_local(text) || text.starts_with(['/', '\\'])
}

/// Whether `target`, relative to the file at `path`, lies outside the
/// repository.
fn leaves(path: &str, target: &str) -> bool {
    repo::join(repo::parent(path), target).is_none()
}

/// What is wrong with the path `target`, relative to the file at `path`.
fn relative_problem(path: &str, target: &str) -> Option<String> {
    if below_variable(target, "KICAD10_SYMBOL_DIR").is_some() {
        return None;
    }
    let relative = below_project(target).unwrap_or(target);
    let problem = if is_absolute(target) {
        "a path that is not relative"
    } else if relative.starts_with('$') {
        "a path through a variable"
    } else if leaves(path, relative) {
        "a path outside the repository"
    } else {
        return None;
    };
    Some(format!("names {problem}: `{target}`"))
}

/// The rest of `target` after `${KIPRJMOD}/`, when it holds neither another
/// variable nor a backslash.
fn below_project(target: &str) -> Option<&str> {
    target
        .strip_prefix("${KIPRJMOD}/")
        .filter(|rest| !rest.is_empty() && !rest.contains(['$', '\\']))
}

/// The rest of `target` after the variable `name`, when it stays below the
/// directory that the variable names.
fn below_variable<'a>(target: &'a str, name: &str) -> Option<&'a str> {
    let rest = target.strip_prefix(&format!("${{{name}}}/"))?;
    let stays = rest
        .strip_suffix('/')
        .unwrap_or(rest)
        .split('/')
        .all(|part| !matches!(part, "" | "." | "..") && !part.contains(['$', '\\']));
    stays.then_some(rest)
}

/// What is wrong with the address of a library in the table at `path`.
fn library_problem(tree: &Tree, path: &str, uri: &str) -> Option<String> {
    let variable = if file_name(path) == "sym-lib-table" {
        "KICAD10_SYMBOL_DIR"
    } else {
        "KICAD10_FOOTPRINT_DIR"
    };
    if below_variable(uri, variable).is_some() {
        return None;
    }
    let Some(rest) = below_project(uri) else {
        return Some(format!(
            "names the library `{uri}`; a library lies at a plain path below `${{KIPRJMOD}}/` or `${{{variable}}}/`"
        ));
    };
    tracked_problem(tree, path, rest).map(|problem| format!("the library `{uri}` {problem}"))
}

/// What is wrong with the 3D model `target` that a footprint in the file at
/// `path` names. The variable of the project stands for the directory of the
/// board that uses the footprint, so only a board tells where the model lies.
fn model_problem(tree: &Tree, path: &str, target: &str) -> Option<String> {
    if below_variable(target, "KICAD10_3DMODEL_DIR").is_some() {
        return None;
    }
    let Some(rest) = below_project(target) else {
        return Some(format!(
            "names the 3D model `{target}`; a model lies at a plain path below `${{KIPRJMOD}}/` or `${{KICAD10_3DMODEL_DIR}}/`"
        ));
    };
    if kind(path).as_deref() != Some("kicad_pcb") {
        return None;
    }
    tracked_problem(tree, path, rest).map(|problem| format!("the 3D model `{target}` {problem}"))
}

/// Why the repository does not hold `target`, relative to the file at `path`,
/// if it does not.
fn tracked_problem(tree: &Tree, path: &str, target: &str) -> Option<String> {
    match repo::join(repo::parent(path), target) {
        None => Some("lies outside the repository".to_string()),
        Some(target) if tree.exists(&target) => None,
        Some(target) => Some(format!("is {target}, which is not tracked")),
    }
}

/// The third-party models that are tracked as rule 5 allows, and every problem
/// of the register.
fn third_party_models(tree: &Tree) -> (BTreeSet<String>, Vec<String>) {
    let mut models = BTreeSet::new();
    let mut problems = Vec::new();
    let Some(text) = tree.text(REGISTER) else {
        if tree.get(REGISTER).is_some() {
            problems.push(format!("{REGISTER}: is not a text file"));
        }
        return (models, problems);
    };
    match register_entries(text) {
        Ok(entries) => {
            for (index, entry) in entries.iter().enumerate() {
                match register_file(tree, entry) {
                    Ok(None) => {}
                    Ok(Some(file)) => {
                        if !models.insert(file.clone()) {
                            problems.push(format!("{REGISTER}: lists `{file}` twice"));
                        }
                    }
                    Err(problem) => {
                        problems.push(format!("{REGISTER}: model {}: {problem}", index + 1));
                    }
                }
            }
        }
        Err(problem) => problems.push(format!("{REGISTER}: {problem}")),
    }
    (models, problems)
}

/// The `[[model]]` tables of the register.
fn register_entries(text: &str) -> Result<Vec<Table>, String> {
    let mut register = text.parse::<Table>().map_err(|error| error.to_string())?;
    let models = register.remove("model");
    if let Some(key) = register.keys().next() {
        return Err(format!("`{key}` is not a key of the register"));
    }
    let Some(models) = models else {
        return Ok(Vec::new());
    };
    let Toml::Array(models) = models else {
        return Err("`model` is not a list of tables".to_string());
    };
    models
        .into_iter()
        .map(|model| match model {
            Toml::Table(model) => Ok(model),
            _ => Err("`model` is not a list of tables".to_string()),
        })
        .collect()
}

/// Checks one entry of the register and gives the path of the copy that the
/// repository holds, if there is one.
fn register_file(tree: &Tree, entry: &Table) -> Result<Option<String>, String> {
    let mut fields = Fields::of(entry)?;
    for key in ["name", "maker", "revision"] {
        fields.required(key)?;
    }
    if !is_https(&fields.required("url")?) {
        return Err("`url` is not an https address".to_string());
    }
    if !is_sha256(&fields.required("sha256")?) {
        return Err("`sha256` is not a SHA-256 digest".to_string());
    }
    if fields
        .required("license")?
        .trim()
        .eq_ignore_ascii_case(UNCHECKED)
    {
        return match fields.finish() {
            Ok(()) => Ok(None),
            Err(problem) => Err(format!(
                "the license is `{UNCHECKED}`, so only the download is registered: {problem}"
            )),
        };
    }
    if !is_https(&fields.required("license-source")?) {
        return Err("`license-source` is not an https address".to_string());
    }
    let Some(file) = fields.optional("file") else {
        return fields.finish().map(|()| None);
    };
    let digest = fields.required("file-sha256")?;
    fields.finish()?;
    let model = kind(&file).is_some_and(|kind| MODELS.contains(&kind.as_str()));
    if !in_design(&file) || !model {
        return Err(format!("`{file}` is not a 3D model in a design directory"));
    }
    let Some(Entry::File(bytes)) = tree.get(&file) else {
        return Err(format!("`{file}` is not a tracked regular file"));
    };
    if sha256(bytes) != digest {
        return Err(format!("`file-sha256` is not the digest of `{file}`"));
    }
    Ok(Some(file))
}

/// Whether `address` is an https address with a host.
fn is_https(address: &str) -> bool {
    address
        .strip_prefix("https://")
        .is_some_and(|rest| !rest.starts_with('/') && !rest.is_empty())
}

/// The SHA-256 digest of `bytes` in lower-case hexadecimal.
fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn problems(files: &[(&str, &str)]) -> Vec<String> {
        check(&Tree::from_files(files))
    }

    /// Checks that `path` with `text` has exactly one problem, which contains
    /// `expected`.
    fn assert_one(path: &str, text: &str, expected: &str) {
        let found = problems(&[(path, text)]);
        assert_eq!(found.len(), 1, "{path}: {found:?}");
        assert!(
            found[0].starts_with(path) && found[0].contains(expected),
            "{path}: {found:?}"
        );
    }

    #[test]
    fn a_design_with_its_library_passes() {
        let symbols = "(sym_lib_table\n  (version 7)\n  (lib (name \"own\") (type \"KiCad\") (uri \"${KIPRJMOD}/../lib/own.kicad_sym\") (options \"\") (descr \"\"))\n  (lib (name \"Device\") (type \"KiCad\") (uri \"${KICAD10_SYMBOL_DIR}/Device.kicad_sym\") (options \"\") (descr \"\"))\n)\n";
        let footprints = "(fp_lib_table\n  (lib (name \"own\") (type \"KiCad\") (uri \"${KIPRJMOD}/../lib/own.pretty\") (options \"\") (descr \"\"))\n  (lib (name \"Resistor_SMD\") (type \"KiCad\") (uri \"${KICAD10_FOOTPRINT_DIR}/Resistor_SMD.pretty/\") (options \"\") (descr \"\"))\n)\n";
        let board = "(kicad_pcb\n  (setup (pcbplotparams (outputdirectory \"out/${PROJECTNAME}\")))\n  (net_class \"USB\" (add_net \"/home/USB_P\"))\n  (zone (net_name \"/home/USB_P\"))\n  (footprint \"own:part\"\n    (path \"/6d1c\")\n    (sheetname \"/home/keys/\")\n    (sheetfile \"board.kicad_sch\")\n    (pad \"1\" smd rect (net \"/home/KEY_ROW\"))\n    (generated (last_netname \"/media/PAIR_N\"))\n    (embedded_fonts no)\n    (model \"${KICAD10_3DMODEL_DIR}/Resistor_SMD.3dshapes/R_0402_1005Metric.step\")\n    (model \"${KIPRJMOD}/../lib/part/part.step\"))\n)\n";
        let part = "electrical/lib/part/part.step";
        let models = register("MIT", &format!("{SOURCE}{}", copy_at(part, "solid")));
        let project = "{\"erc\": {\"erc_exclusions\": [[\"pin_not_driven|1|2\", \"/home/SIG has a pull-up\"]]}, \"last_paths\": {\"step\": \"\", \"plot\": \"../out/\"}, \"component_class_settings\": {\"sheet\": \"/\"}, \"net_settings\": {\"netclass_patterns\": [{\"netclass\": \"USB\", \"pattern\": \"/home/USB_*\"}]}}";
        assert_eq!(
            problems(&[
                ("README.md", ""),
                ("electrical/README.md", ""),
                ("electrical/board/README.md", ""),
                ("electrical/board/bom.csv", ""),
                ("electrical/board/board.kicad_pcb", board),
                ("electrical/board/board.kicad_pro", project),
                (
                    "electrical/board/board.kicad_sch",
                    "(kicad_sch (property \"Datasheet\" \"https://example.org/home/x\") (property \"Sheetname\" \"/home/keys\") (property \"Sheetfile\" \"sub.kicad_sch\") (property \"Sheetfile\" \"../lib/sub.kicad_sch\") (property \"Sheetfile\" \"${KIPRJMOD}/sub.kicad_sch\") (property \"Sim.Library\" \"${KICAD10_SYMBOL_DIR}/Simulation_SPICE.sp\"))"
                ),
                ("electrical/board/fp-lib-table", footprints),
                ("electrical/board/sym-lib-table", symbols),
                ("electrical/lib/own.kicad_sym", "(kicad_symbol_lib)"),
                (part, "solid"),
                (REGISTER, &models),
                (
                    "electrical/lib/own.pretty/part.kicad_mod",
                    "(footprint \"part\" (model \"${KIPRJMOD}/../lib/part.step\"))"
                ),
                ("mechanical/shared/tray/tray.py", ""),
                (
                    "xtask/design/check-board/check-board.kicad_pcb",
                    "(kicad_pcb)"
                ),
                ("mockups/landscape/a/layout.svg", ""),
                (
                    "bench/adapter/adapter.kicad_dru",
                    "(version 1)\n# a rule\n(rule a (condition \"A.NetClass == 'USB'\"))\n"
                ),
            ]),
            Vec::<String>::new()
        );
    }

    #[test]
    fn the_payloads_recordings_and_tables_of_the_bench_tool_pass() {
        assert_eq!(
            problems(&[
                ("tools/examples/payload/echo/kernel.img", ""),
                ("tools/examples/payload/echo/bcm2712-rpi-5-b.dtb", ""),
                ("tools/examples/payload/echo/overlays/bcm2712d0.dtbo", ""),
                (
                    "tools/kyto-bench/tests/data/recorded/fallback-to-sd.bin",
                    ""
                ),
                ("tools/kyto-bench/tests/data/corpus/receipts/run.json", ""),
                ("tools/injector/artifacts.toml", ""),
                ("tools/self-test/kernel_2712.img", ""),
            ]),
            Vec::<String>::new()
        );
    }

    #[test]
    fn this_repository_passes() {
        let tree = Tree::load(&repo::root()).expect("the repository is a Git working copy");
        assert_eq!(check(&tree), Vec::<String>::new());
    }

    // Rule 1.

    #[test]
    fn rejects_a_file_in_the_wrong_directory() {
        assert_one(
            "hardware/notes.md",
            "",
            "`hardware` is not a directory of this repository",
        );
        for path in [
            "board.kicad_pcb",
            "docs/board.kicad_pcb",
            "docs/.kicad_pcb",
            "tools/sym-lib-table",
        ] {
            assert_one(path, "", "is a KiCad file outside the design directories");
        }
        assert_one(
            "electrical/board.kicad_sch",
            "",
            "lies directly in `electrical`",
        );
    }

    #[test]
    fn rejects_an_entry_that_may_stand_for_another_directory() {
        for (path, entry, problem) in [
            ("libs", Entry::Submodule, "is a submodule"),
            ("docs/vendor", Entry::Submodule, "is a submodule"),
            ("electrical/lib", Entry::Submodule, "is a submodule"),
            ("hardware", Entry::Symlink, "is a symbolic link at the root"),
            (
                "electrical",
                Entry::Symlink,
                "is a symbolic link at the root",
            ),
            (
                "mechanical/shared/part.py",
                Entry::Symlink,
                "is not a regular file",
            ),
        ] {
            let found = check(&Tree::default().with(path, entry));
            assert!(
                found.iter().any(|found| found.contains(problem)),
                "{path}: {found:?}"
            );
        }
        let link = Tree::default().with("docs/link.md", Entry::Symlink);
        assert_eq!(check(&link), Vec::<String>::new());
    }

    // Rule 2.

    #[test]
    fn rejects_the_kinds_of_file_that_are_not_tracked() {
        for path in [
            "electrical/board/board.kicad_prl",
            "electrical/board/fp-info-cache",
            "electrical/board/_autosave-board.kicad_pcb",
            "electrical/board/.history/a.md",
            "electrical/board/board-backups/a.md",
            "electrical/board/~board.kicad_pcb.lck",
            "electrical/board/board.kicad_pcb-bak",
            "mechanical/shared/__pycache__/a.md",
            "mechanical/shared/.venv/a.md",
            "tools/a.pyc",
        ] {
            assert_one(path, "", "is a file that a design tool keeps for itself");
        }
        for path in [
            "electrical/board/board.step",
            "mechanical/shared/tray/tray.STL",
            "mechanical/shared/tray/tray.3mf",
            "docs/part.stp",
            "docs/board.glb",
        ] {
            assert_one(path, "", "is a 3D model that");
        }
        for path in [
            "electrical/board/board-F_Cu.gbr",
            "docs/board-F_Cu.gtl",
            "docs/board-In1_Cu.g1",
            "docs/board-Edge_Cuts.gm1",
            "tools/outline.dxf",
        ] {
            assert_one(path, "", "is an output generated from a source");
        }
        for path in [
            "docs/photo.jpg",
            "mockups/landscape/a/a.png",
            "docs/a.pdf",
            "docs/photo.avif",
            "docs/.png",
            "tools/a.zip",
            "tools/a.tgz",
        ] {
            assert_one(path, "", "which a text search cannot read");
        }
        for path in [
            "electrical/board/notes.docx",
            "electrical/board/Makefile",
            "electrical/board/table.CSV",
        ] {
            assert_one(path, "", "is not a kind of design file");
        }
    }

    #[test]
    fn only_the_tools_hold_a_file_that_is_not_text() {
        let bytes = || Entry::File(b"\x89\xff".to_vec());
        for path in ["docs/photo.raw", "xtask/data.bin", "photo"] {
            let found = check(&Tree::default().with(path, bytes()));
            assert_eq!(
                found,
                [format!(
                    "{path}: is not UTF-8 text; only `tools/` holds other files"
                )]
            );
        }
        let recording = Tree::default().with("tools/recording.bin", bytes());
        assert_eq!(check(&recording), Vec::<String>::new());
    }

    // Rule 3.

    #[test]
    fn rejects_a_file_over_the_largest_size() {
        let at_limit = "x".repeat(MAX_SIZE);
        assert_eq!(
            problems(&[("docs/large.md", &at_limit)]),
            Vec::<String>::new()
        );
        assert_one(
            "docs/large.md",
            &format!("{at_limit}x"),
            "holds 10485761 bytes; the largest file may hold 10485760",
        );
    }

    // Rule 4.

    #[test]
    fn rejects_a_library_that_another_machine_does_not_have() {
        let table =
            |uri: &str| format!("(sym_lib_table\n  (lib (name \"own\") (uri \"{uri}\")))\n");
        let path = "electrical/board/sym-lib-table";
        for (uri, problem) in [
            ("/home/someone/own.kicad_sym", "names the library"),
            ("../lib/own.kicad_sym", "names the library"),
            ("${HOME}/own.kicad_sym", "names the library"),
            ("${KICAD10_FOOTPRINT_DIR}/own.pretty", "names the library"),
            (
                "${KICAD10_SYMBOL_DIR}/../own.kicad_sym",
                "names the library",
            ),
            (
                "${KICAD10_SYMBOL_DIR}/${OWN}/own.kicad_sym",
                "names the library",
            ),
            ("${KIPRJMOD}/${OWN}/own.kicad_sym", "names the library"),
            ("${KIPRJMOD}/", "names the library"),
            (
                "${KIPRJMOD}/../../../own.kicad_sym",
                "lies outside the repository",
            ),
            (
                "${KIPRJMOD}/../lib/own.kicad_sym",
                "is electrical/lib/own.kicad_sym, which is not tracked",
            ),
        ] {
            let found = problems(&[(path, &table(uri))]);
            assert!(
                found
                    .iter()
                    .any(|found| found.starts_with(&format!("{path}:2: "))
                        && found.contains(problem)),
                "{uri}: {found:?}"
            );
        }
    }

    #[test]
    fn rejects_a_3d_model_that_another_machine_does_not_have() {
        let part = |model: &str| format!("(footprint \"part\"\n  (model \"{model}\"))\n");
        let footprint = "electrical/lib/own.pretty/part.kicad_mod";
        for model in [
            "part.step",
            "kicad-embed://part.step",
            "${KICAD9_3DMODEL_DIR}/part.step",
            "${KICAD10_3DMODEL_DIR}/../part.step",
            "${KIPRJMOD}/..\\\\part.step",
            "${KIPRJMOD}/${HOME}/part.step",
        ] {
            assert_one(footprint, &part(model), ":2: names the 3D model");
        }
        for (model, problem) in [
            (
                "${KIPRJMOD}/../../../part.step",
                "lies outside the repository",
            ),
            (
                "${KIPRJMOD}/../lib/part.step",
                "is electrical/lib/part.step, which is not tracked",
            ),
        ] {
            assert_one(
                "electrical/board/board.kicad_pcb",
                &part(model),
                &format!(":2: the 3D model `{model}` {problem}"),
            );
        }
    }

    #[test]
    fn rejects_a_path_below_every_local_root() {
        for root in LOCAL_ROOTS {
            let text = format!("(kicad_pcb (gr_text \"/{root}/board\") (gr_text \"/{root}\"))");
            let problem = format!("names a path on one machine: `/{root}/board`");
            assert_one("electrical/board/board.kicad_pcb", &text, &problem);
        }
    }

    #[test]
    fn rejects_a_path_on_one_machine_and_an_embedded_file() {
        for (path, text, problem) in [
            (
                "electrical/board/board.kicad_pcb",
                "(kicad_pcb (gr_text \"/home/someone/board\"))",
                "names a path on one machine: `/home/someone/board`",
            ),
            (
                "electrical/board/board.kicad_sch",
                "(kicad_sch (property \"Datasheet\" \"C:\\\\parts\\\\a.html\"))",
                "names a path on one machine: `C:\\parts\\a.html`",
            ),
            (
                "electrical/board/board.kicad_pcb",
                "(kicad_pcb (setup (pcbplotparams (outputdirectory \"/out/plots\"))))",
                "names a path that is not relative: `/out/plots`",
            ),
            (
                "electrical/board/board.kicad_sch",
                "(kicad_sch (sheet (property \"Sheetfile\" \"/sheets/sub.kicad_sch\")))",
                "names a path that is not relative: `/sheets/sub.kicad_sch`",
            ),
            (
                "electrical/board/board.kicad_sch",
                "(kicad_sch (sheet (property \"Sheetfile\" \"../../../sub.kicad_sch\")))",
                "names a path outside the repository: `../../../sub.kicad_sch`",
            ),
            (
                "electrical/board/board.kicad_pcb",
                "(kicad_pcb (footprint \"part\" (sheetfile \"/sheets/sub.kicad_sch\")))",
                "names a path that is not relative: `/sheets/sub.kicad_sch`",
            ),
            (
                "electrical/board/board.kicad_sch",
                "(kicad_sch (property \"Sim.Library\" \"/models/a.lib\"))",
                "names a path that is not relative: `/models/a.lib`",
            ),
            (
                "electrical/board/board.kicad_sch",
                "(kicad_sch (property \"Datasheet\" \"\\\\\\\\server\\\\a.pdf\"))",
                "names a path on one machine: `\\\\server\\a.pdf`",
            ),
            (
                "electrical/board/board.kicad_sch",
                "(kicad_sch (property \"Datasheet\" \"file:///a.pdf\"))",
                "names a path on one machine: `file:///a.pdf`",
            ),
            (
                "electrical/board/board.kicad_sch",
                "(kicad_sch (property \"Datasheet\" \"~/a.pdf\"))",
                "names a path on one machine: `~/a.pdf`",
            ),
            (
                "electrical/board/board.kicad_sch",
                "(kicad_sch (property \"Datasheet\" \"${HOME}/a.pdf\"))",
                "names a path on one machine: `${HOME}/a.pdf`",
            ),
            (
                "electrical/board/board.kicad_sch",
                "(kicad_sch (image (at 1 1) (data \"iVBORw0KGgo=\")))",
                "has an image embedded in it",
            ),
            (
                "electrical/board/board.kicad_pro",
                "{\"pcbnew\": {\"last_paths\": {\"step\": \"/out/board.step\"}}}",
                "names a path on one machine: `/out/board.step`",
            ),
            (
                "electrical/board/board.kicad_pro",
                "{\"pcbnew\": {\"last_paths\": {\"step\": \"\\\\board.step\"}}}",
                "names a path on one machine: `\\board.step`",
            ),
            (
                "electrical/board/board.kicad_pro",
                "{\"pcbnew\": {\"last_paths\": {\"step\": \"../../../a/board.step\"}}}",
                "names a path outside the repository: `../../../a/board.step`",
            ),
            (
                "electrical/board/.kicad_pcb",
                "(kicad_pcb (gr_text \"//home/someone/board\"))",
                "names a path on one machine: `//home/someone/board`",
            ),
            (
                "electrical/board/board.kicad_pcb",
                "(kicad_pcb (setup (pcbplotparams (outputdirectory \"${OUT}/plots\"))))",
                "names a path through a variable: `${OUT}/plots`",
            ),
            (
                "electrical/lib/own.pretty/part.kicad_mod",
                "(footprint \"part\" (embedded_files (file (name \"part.step\") (data |KLUv/Q|))))",
                "has another file embedded in it",
            ),
        ] {
            assert_one(path, text, problem);
        }
    }

    #[test]
    fn rejects_a_kicad_file_that_cannot_be_read() {
        assert_one(
            "electrical/board/board.kicad_pcb",
            "(kicad_pcb",
            ":1: the list is not closed",
        );
        assert_one("electrical/board/board.kicad_pro", "{", "is not valid JSON");
        let bytes = Entry::File(b"(kicad_pcb \"\xff\")".to_vec());
        let found = check(&Tree::default().with("electrical/board/board.kicad_pcb", bytes));
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].contains("is not UTF-8 text"), "{found:?}");
    }

    // Rule 5.

    const MODEL: &str = "mechanical/shared/module/module.step";

    /// A register with one entry that has the license `license` and the lines
    /// `more`.
    fn register(license: &str, more: &str) -> String {
        format!(
            "[[model]]\nname = \"Module\"\nmaker = \"Maker\"\nrevision = \"1\"\nurl = \"https://example.org/module.zip\"\nsha256 = \"{}\"\nlicense = \"{license}\"\n{more}",
            "0".repeat(64)
        )
    }

    /// The lines that name the copy at `path` with the content `content`.
    fn copy_at(path: &str, content: &str) -> String {
        format!(
            "file = \"{path}\"\nfile-sha256 = \"{}\"\n",
            sha256(content.as_bytes())
        )
    }

    /// The lines that name [`MODEL`] with the content `content`.
    fn copy(content: &str) -> String {
        copy_at(MODEL, content)
    }

    const SOURCE: &str = "license-source = \"https://example.org/license\"\n";

    #[test]
    fn a_model_with_a_checked_license_may_be_tracked() {
        let text = register("MIT", &format!("{SOURCE}{}", copy("solid")));
        assert_eq!(
            problems(&[(REGISTER, &text), (MODEL, "solid")]),
            Vec::<String>::new()
        );
        // A model need not be text.
        let bytes = b"\x89\xff";
        let text = format!(
            "{}{SOURCE}file = \"{MODEL}\"\nfile-sha256 = \"{}\"\n",
            register("MIT", ""),
            sha256(bytes)
        );
        let tree = Tree::from_files(&[(REGISTER, &text)]).with(MODEL, Entry::File(bytes.to_vec()));
        assert_eq!(check(&tree), Vec::<String>::new());
        // Without a copy, a license may be registered all the same.
        for text in [
            register("MIT", SOURCE),
            register(UNCHECKED, ""),
            register(" Unchecked ", ""),
        ] {
            assert_eq!(problems(&[(REGISTER, &text)]), Vec::<String>::new());
        }
    }

    #[test]
    fn a_model_whose_license_is_unchecked_is_not_tracked() {
        let text = register(UNCHECKED, &copy("solid"));
        let found = problems(&[(REGISTER, &text), (MODEL, "solid")]);
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(
            found[0].starts_with(&format!(
                "{REGISTER}: model 1: the license is `unchecked`, so only the download is registered"
            )),
            "{found:?}"
        );
        assert!(
            found[1].starts_with(&format!("{MODEL}: is a 3D model that")),
            "{found:?}"
        );
    }

    #[test]
    fn rejects_a_register_entry_that_does_not_hold_together() {
        let digest = "0".repeat(64);
        let valid = register("MIT", &format!("{SOURCE}{}", copy("solid")));
        for (text, problem) in [
            (register("MIT", ""), "has no `license-source`"),
            (
                register("MIT", &format!("{SOURCE}{}", copy("other"))),
                "`file-sha256` is not the digest of",
            ),
            (
                register("MIT", &format!("{SOURCE}file = \"{MODEL}\"\n")),
                "has no `file-sha256`",
            ),
            (
                valid.replace(MODEL, "mechanical/shared/module/other.step"),
                "`mechanical/shared/module/other.step` is not a tracked regular file",
            ),
            (
                register(UNCHECKED, "").replace("license = \"unchecked\"\n", ""),
                "has no `license`",
            ),
            (
                register(UNCHECKED, "").replace("https://", "http://"),
                "`url` is not an https address",
            ),
            (
                register("MIT", "license-source = \"https://\"\n"),
                "`license-source` is not an https address",
            ),
            (
                valid.replace(MODEL, "tools/module.step"),
                "`tools/module.step` is not a 3D model in a design directory",
            ),
            (
                register(UNCHECKED, "").replace(&digest, "0"),
                "`sha256` is not a SHA-256 digest",
            ),
            (
                register(UNCHECKED, "note = \"x\"\n"),
                "`note` is not a key of this table",
            ),
            (
                "[models]\n".to_string(),
                "`models` is not a key of the register",
            ),
            (
                "model = \"x\"\n".to_string(),
                "`model` is not a list of tables",
            ),
            (format!("{valid}{valid}"), "twice"),
        ] {
            let found = problems(&[(REGISTER, &text), (MODEL, "solid")]);
            assert!(
                found
                    .iter()
                    .any(|found| found.starts_with(REGISTER) && found.contains(problem)),
                "{problem}: {found:?}"
            );
        }
    }
}
