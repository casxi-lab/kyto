//! The files step: where the files of the repository lie, which kinds of file
//! it holds, how large a file may be and which paths a KiCad file may name.
//!
//! # Rules
//!
//! 1. **Directories.** A tracked entry lies at the root or below one of
//!    [`DIRECTORIES`]; the license of a file follows from its directory, so a
//!    new directory is added there on purpose. The [`DESIGN`] directories hold
//!    the design files, each module or part in a directory of its own, and only
//!    regular files. KiCad files lie nowhere else but in [`CHECK_FILES`].
//! 2. **Kinds.** Files that a design tool keeps for itself, exports, images,
//!    PDF files and archives are not tracked. A design directory holds only
//!    the kinds in [`SOURCES`].
//! 3. **Size.** A file holds at most [`MAX_SIZE`] bytes.
//! 4. **Paths.** A library table names a library in the repository, relative
//!    to the project as `${KIPRJMOD}/...`, or one of KiCad's own libraries
//!    through the variable of its container image. A footprint names its 3D
//!    model in the same two ways. No string of a KiCad file is a path on one
//!    machine, and no KiCad file has another file embedded in it.
//! 5. **Third-party models.** A model from another maker is tracked only when
//!    [`REGISTER`] lists it with its digest and a license that was checked.
//!    While the license is [`UNCHECKED`], the register holds only where the
//!    model was downloaded from and the digest of the download.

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
pub const DIRECTORIES: [&str; 10] = [
    ".cargo",
    ".githooks",
    ".github",
    "bench",
    "docs",
    "electrical",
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

/// The names of KiCad's library tables.
const LIBRARY_TABLES: [&str; 2] = ["fp-lib-table", "sym-lib-table"];

/// The kinds of 3D model, tracked only as rule 5 allows.
const MODELS: [&str; 8] = ["3mf", "brep", "iges", "igs", "step", "stl", "stp", "wrl"];

/// The kinds of manufacturing output that nothing else in the repository uses.
const OUTPUTS: [&str; 3] = ["drl", "gbr", "gbrjob"];

/// The kinds of file whose content a text search cannot read.
const OPAQUE: [&str; 17] = [
    "7z", "bmp", "gif", "gz", "heic", "heif", "jpeg", "jpg", "pdf", "png", "tar", "tif", "tiff",
    "webp", "xz", "zip", "zst",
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
const LOCAL_ROOTS: [&str; 10] = [
    "Users", "Volumes", "home", "media", "mnt", "opt", "private", "root", "tmp", "var",
];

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
            kind_problem(path, &models),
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
        {
            match std::str::from_utf8(bytes) {
                Ok(text) => check_kicad_file(tree, path, text, &mut problems),
                Err(_) => problems.push(format!("{path}: is not UTF-8")),
            }
        }
    }
    problems
}

/// The last component of `path`.
fn file_name(path: &str) -> &str {
    path.rsplit_once('/').map_or(path, |(_, name)| name)
}

/// The extension of `path` in lower case.
fn kind(path: &str) -> Option<String> {
    let (stem, extension) = file_name(path).rsplit_once('.')?;
    (!stem.is_empty()).then(|| extension.to_ascii_lowercase())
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
    // A link or a submodule at the root may stand for a directory.
    let regular = matches!(entry, Entry::File(_));
    if !regular && (in_design(path) || DESIGN.contains(&first)) {
        return Some("is not a regular file; a design directory holds only those".to_string());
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
    if local_directory || is(&["kicad_prl", "lck", "pyc"]) || file_name(path) == "fp-info-cache" {
        return Some("is a file that a design tool keeps for itself, not a source".to_string());
    }
    if is(&MODELS) {
        return (!models.contains(path)).then(|| {
            format!("is a 3D model that {REGISTER} does not list as a file with a checked license; exports are not tracked")
        });
    }
    if is(&OUTPUTS) {
        return Some("is an output generated from a source, which is not tracked".to_string());
    }
    if is(&OPAQUE) {
        return Some(
            "is an image, a PDF file or an archive, which a text search cannot read; draw in SVG"
                .to_string(),
        );
    }
    // The extension counts as it is written here.
    let source = SOURCES
        .iter()
        .any(|source| path.ends_with(&format!(".{source}")))
        || LIBRARY_TABLES.contains(&file_name(path));
    (in_design(path) && !source).then(|| "is not a kind of design file".to_string())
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

/// Every path on one machine among the strings of a project file.
fn check_json(path: &str, json: &Json, problems: &mut Vec<String>) {
    // The names of nets and sheets, which start with `/`, are only in these
    // two settings.
    let names = |key: &str| matches!(key, "net_settings" | "component_class_settings");
    let mut open = vec![(json, false)];
    while let Some((value, in_names)) = open.pop() {
        match value {
            Json::String(text) if is_local(text) || (!in_names && is_absolute(text)) => {
                problems.push(format!("{path}: names a path on one machine: `{text}`"));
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

/// What is wrong with one element of a KiCad file, apart from the elements
/// inside it.
fn node_problem(tree: &Tree, path: &str, node: &Node) -> Option<String> {
    if let Some(text) = node.text() {
        return is_local(text).then(|| format!("names a path on one machine: `{text}`"));
    }
    let argument = node.argument();
    match node.name()? {
        "uri" if LIBRARY_TABLES.contains(&file_name(path)) => {
            library_problem(tree, path, argument.unwrap_or_default())
        }
        "model" if matches!(kind(path).as_deref(), Some("kicad_pcb" | "kicad_mod")) => {
            model_problem(path, argument.unwrap_or_default())
        }
        "embedded_files" if node.items().iter().any(|item| item.name() == Some("file")) => {
            Some("has another file embedded in it".to_string())
        }
        "outputdirectory" | "sheetfile" => relative_problem(argument?),
        "property" if argument == Some("Sheetfile") => {
            relative_problem(node.items().get(2)?.text()?)
        }
        _ => None,
    }
}

/// Whether `text` starts like a path on one machine.
fn is_local(text: &str) -> bool {
    let drive =
        matches!(text.as_bytes(), [letter, b':', b'/' | b'\\', ..] if letter.is_ascii_alphabetic());
    let below_root = text
        .strip_prefix('/')
        .and_then(|rest| rest.split_once('/'))
        .is_some_and(|(first, _)| LOCAL_ROOTS.contains(&first));
    drive || below_root || text.starts_with("file:") || text.starts_with("~/")
}

/// Whether `text`, read as a path, does not start from the project.
fn is_absolute(text: &str) -> bool {
    is_local(text) || text.starts_with(['/', '\\'])
}

fn relative_problem(target: &str) -> Option<String> {
    is_absolute(target).then(|| format!("names a path that is not relative: `{target}`"))
}

/// The rest of `target` after the variable `name`, when it stays below the
/// directory that the variable names.
fn below_variable<'a>(target: &'a str, name: &str) -> Option<&'a str> {
    let rest = target.strip_prefix(&format!("${{{name}}}/"))?;
    let stays = rest
        .split(['/', '\\'])
        .all(|part| !matches!(part, "" | "." | ".."));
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
    let Some(rest) = uri.strip_prefix("${KIPRJMOD}/") else {
        return Some(format!(
            "names the library `{uri}`; a library starts with `${{KIPRJMOD}}/` or `${{{variable}}}/`"
        ));
    };
    match repo::join(repo::parent(path), rest) {
        None => Some(format!("the library `{uri}` lies outside the repository")),
        Some(target) if tree.exists(&target) => None,
        Some(target) => Some(format!(
            "the library `{uri}` is {target}, which is not tracked"
        )),
    }
}

/// What is wrong with the 3D model `target` that a footprint in the file at
/// `path` names. The variable of the project stands for the directory of the
/// board that uses the footprint, so only a board tells where the model lies.
fn model_problem(path: &str, target: &str) -> Option<String> {
    if below_variable(target, "KICAD10_3DMODEL_DIR").is_some() {
        return None;
    }
    let Some(rest) = target.strip_prefix("${KIPRJMOD}/") else {
        return Some(format!(
            "names the 3D model `{target}`; a model starts with `${{KIPRJMOD}}/` or `${{KICAD10_3DMODEL_DIR}}/`"
        ));
    };
    let outside = path.ends_with(".kicad_pcb") && repo::join(repo::parent(path), rest).is_none();
    outside.then(|| format!("the 3D model `{target}` lies outside the repository"))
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
    if !fields.required("url")?.starts_with("https://") {
        return Err("`url` is not an https address".to_string());
    }
    if !is_sha256(&fields.required("sha256")?) {
        return Err("`sha256` is not a SHA-256 digest".to_string());
    }
    if fields.required("license")? == UNCHECKED {
        return match fields.finish() {
            Ok(()) => Ok(None),
            Err(problem) => Err(format!(
                "the license is `{UNCHECKED}`, so only the download is registered: {problem}"
            )),
        };
    }
    if !fields.required("license-source")?.starts_with("https://") {
        return Err("`license-source` is not an https address".to_string());
    }
    let Some(file) = fields.optional("file") else {
        return fields.finish().map(|()| None);
    };
    let digest = fields.required("file-sha256")?;
    fields.finish()?;
    let Some(Entry::File(bytes)) = tree.get(&file) else {
        return Err(format!("`{file}` is not a tracked regular file"));
    };
    if sha256(bytes) != digest {
        return Err(format!("`file-sha256` is not the digest of `{file}`"));
    }
    Ok(Some(file))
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
        let footprints = "(fp_lib_table\n  (lib (name \"own\") (type \"KiCad\") (uri \"${KIPRJMOD}/../lib/own.pretty\") (options \"\") (descr \"\"))\n  (lib (name \"Resistor_SMD\") (type \"KiCad\") (uri \"${KICAD10_FOOTPRINT_DIR}/Resistor_SMD.pretty\") (options \"\") (descr \"\"))\n)\n";
        let board = "(kicad_pcb\n  (setup (pcbplotparams (outputdirectory \"\")))\n  (footprint \"own:part\"\n    (path \"/6d1c\")\n    (sheetfile \"board.kicad_sch\")\n    (pad \"1\" smd rect (net \"/KEY_ROW\"))\n    (embedded_fonts no)\n    (model \"${KICAD10_3DMODEL_DIR}/Resistor_SMD.3dshapes/R_0402_1005Metric.step\")\n    (model \"${KIPRJMOD}/../lib/part.step\"))\n)\n";
        let project = "{\"last_paths\": {\"step\": \"\", \"plot\": \"out/\"}, \"net_settings\": {\"netclass_patterns\": [{\"netclass\": \"USB\", \"pattern\": \"/USB_*\"}]}}";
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
                    "(kicad_sch (property \"Datasheet\" \"https://example.org/home/x\") (property \"Sheetfile\" \"sub.kicad_sch\"))"
                ),
                ("electrical/board/fp-lib-table", footprints),
                ("electrical/board/sym-lib-table", symbols),
                ("electrical/lib/own.kicad_sym", "(kicad_symbol_lib)"),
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
    fn a_design_directory_holds_only_regular_files() {
        for (path, entry) in [
            ("electrical", Entry::Symlink),
            ("electrical/lib", Entry::Submodule),
            ("mechanical/shared/part.py", Entry::Symlink),
        ] {
            let found = check(&Tree::default().with(path, entry));
            assert!(
                found
                    .iter()
                    .any(|problem| problem.contains("is not a regular file")),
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
            "electrical/board/.history/a.md",
            "electrical/board/board-backups/a.md",
            "electrical/board/~board.kicad_pcb.lck",
            "mechanical/shared/__pycache__/a.md",
        ] {
            assert_one(path, "", "is a file that a design tool keeps for itself");
        }
        for path in [
            "electrical/board/board.step",
            "mechanical/shared/tray/tray.STL",
            "mechanical/shared/tray/tray.3mf",
            "docs/part.stp",
        ] {
            assert_one(path, "", "is a 3D model that");
        }
        assert_one(
            "electrical/board/board-F_Cu.gbr",
            "",
            "is an output generated from a source",
        );
        for path in [
            "docs/photo.jpg",
            "mockups/landscape/a/a.png",
            "docs/a.pdf",
            "tools/a.zip",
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
        ] {
            assert_one(footprint, &part(model), ":2: names the 3D model");
        }
        assert_one(
            "electrical/board/board.kicad_pcb",
            &part("${KIPRJMOD}/../../../part.step"),
            ":2: the 3D model `${KIPRJMOD}/../../../part.step` lies outside the repository",
        );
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
                "(kicad_pcb (setup (pcbplotparams (outputdirectory \"/srv/out\"))))",
                "names a path that is not relative: `/srv/out`",
            ),
            (
                "electrical/board/board.kicad_sch",
                "(kicad_sch (sheet (property \"Sheetfile\" \"/srv/sub.kicad_sch\")))",
                "names a path that is not relative: `/srv/sub.kicad_sch`",
            ),
            (
                "electrical/board/board.kicad_pro",
                "{\"pcbnew\": {\"last_paths\": {\"step\": \"/srv/board.step\"}}}",
                "names a path on one machine: `/srv/board.step`",
            ),
            (
                "electrical/board/board.kicad_pro",
                "{\"net_settings\": {\"a\": \"/home/someone\"}}",
                "names a path on one machine: `/home/someone`",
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
        assert_eq!(found, ["electrical/board/board.kicad_pcb: is not UTF-8"]);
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

    /// The lines that name [`MODEL`] with the content `content`.
    fn copy(content: &str) -> String {
        format!(
            "file = \"{MODEL}\"\nfile-sha256 = \"{}\"\n",
            sha256(content.as_bytes())
        )
    }

    const SOURCE: &str = "license-source = \"https://example.org/license\"\n";

    #[test]
    fn a_model_with_a_checked_license_may_be_tracked() {
        let text = register("MIT", &format!("{SOURCE}{}", copy("solid")));
        assert_eq!(
            problems(&[(REGISTER, &text), (MODEL, "solid")]),
            Vec::<String>::new()
        );
        // Without a copy, a license may be registered all the same.
        for text in [register("MIT", SOURCE), register(UNCHECKED, "")] {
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
