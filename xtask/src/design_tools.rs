//! The design-tools step: the versions of the design tools and their digests
//! are registered in one place, [`TABLE`], and what else names a tool agrees
//! with it.
//!
//! # Rules
//!
//! 1. [`TABLE`] holds the keys that [`Tools::parse`] reads and no others. A
//!    version is three numbers with dots between them. The macOS disk image and
//!    the tag of the container image are those of the version of KiCad, and
//!    both digests are SHA-256 in lower-case hexadecimal.
//! 2. A workflow names the container image of KiCad only by the digest of the
//!    table, as `<image>@<digest>`; a tag is not enough. It names no disk image
//!    of KiCad but that of the table, and it gives pip no version of build123d
//!    but `build123d==<version>`.
//! 3. [`LOCK`] gives every Python package one exact version and at least one
//!    SHA-256 digest, and build123d the version of the table.
//! 4. In the workflows and in the pages [`PAGES`], a version that follows
//!    `KiCad` or `build123d` is that of the table. Only three numbers make a
//!    version, so `KiCad 10` may stand for a release series.

use std::path::Path;

use toml::Table;

use crate::check::Facts;
use crate::fields::{Fields, is_sha256};
use crate::repo::Tree;
use crate::workflows;

/// The table of the tools.
pub const TABLE: &str = "xtask/design-tools.toml";

/// The Python packages that build123d runs with, as a requirements file.
pub const LOCK: &str = "xtask/design/requirements.txt";

/// The pages that state the versions of the tools.
pub const PAGES: [&str; 4] = ["AGENTS.md", "CONTRIBUTING.md", "README.md", "docs/scope.md"];

/// The design-tools step. The versions become facts.
pub fn run(root: &Path, facts: &mut Facts) -> Result<(), String> {
    let tree = Tree::load(root)?;
    let tools = Tools::load(&tree)?;
    facts.push(("kicad".to_string(), tools.kicad.clone()));
    facts.push(("build123d".to_string(), tools.build123d.clone()));
    let problems = check(&tree, &tools);
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems.join("\n"))
    }
}

/// What [`TABLE`] registers and the checks compare.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tools {
    /// The version of KiCad.
    pub kicad: String,
    /// The file name of KiCad's disk image for macOS.
    pub disk_image: String,
    /// The name of KiCad's container image, without a registry.
    pub image: String,
    /// The digest of the manifest of the image, with its `sha256:` prefix.
    pub digest: String,
    /// The version of build123d.
    pub build123d: String,
    /// The minor version of Python that runs it, such as `3.12`.
    pub python: String,
}

impl Tools {
    /// Reads the table of `tree`.
    pub fn load(tree: &Tree) -> Result<Tools, String> {
        let text = tree
            .text(TABLE)
            .ok_or_else(|| format!("{TABLE}: is not a tracked text file"))?;
        Tools::parse(text).map_err(|problem| format!("{TABLE}: {problem}"))
    }

    fn parse(text: &str) -> Result<Tools, String> {
        let table = text.parse::<Table>().map_err(|error| error.to_string())?;
        let mut fields = Fields::of(&table)?;
        let mut version = |key: &str| {
            let version = fields.required(key)?;
            if version_at_start(&version) == Some(version.as_str()) {
                Ok(version)
            } else {
                Err(format!("`{key}` is not a version of three numbers"))
            }
        };
        let kicad = version("kicad.version")?;
        let build123d = version("build123d.version")?;
        let url = fields.required("kicad.macos.url")?;
        let disk_image = url.rsplit('/').next().unwrap_or_default().to_string();
        if !url.starts_with("https://") || !disk_image.ends_with(&format!("-{kicad}.dmg")) {
            return Err(format!(
                "`kicad.macos.url` is not the https address of a disk image of {kicad}"
            ));
        }
        let sha256 = fields.required("kicad.macos.sha256")?;
        if !is_sha256(&sha256) {
            return Err("`kicad.macos.sha256` is not a SHA-256 digest".to_string());
        }
        let image = fields.required("kicad.container.image")?;
        let tag = fields.required("kicad.container.tag")?;
        if tag != kicad && !tag.starts_with(&format!("{kicad}-")) {
            return Err(format!("`kicad.container.tag` is not a tag of {kicad}"));
        }
        let platform = fields.required("kicad.container.platform")?;
        if platform != "linux/amd64" {
            return Err("`kicad.container.platform` is not `linux/amd64`".to_string());
        }
        let python = fields.required("python.version")?;
        if !python
            .strip_prefix("3.")
            .is_some_and(|minor| minor.parse::<u8>().is_ok())
        {
            return Err("`python.version` is not a minor version of Python 3".to_string());
        }
        let digest = fields.required("kicad.container.digest")?;
        if !digest.strip_prefix("sha256:").is_some_and(is_sha256) {
            return Err("`kicad.container.digest` is not a SHA-256 digest".to_string());
        }
        fields.finish()?;
        Ok(Tools {
            kicad,
            disk_image,
            image,
            digest,
            build123d,
            python,
        })
    }

    /// The container image of KiCad, named by its digest.
    pub fn container(&self) -> String {
        format!("{}@{}", self.image, self.digest)
    }
}

/// Every place in the workflows and the pages of `tree` that does not agree
/// with `tools`.
pub fn check(tree: &Tree, tools: &Tools) -> Vec<String> {
    let mut problems = Vec::new();
    for (path, text) in tree.texts() {
        let workflow = workflows::is_workflow(path);
        if workflow {
            check_workflow(path, text, tools, &mut problems);
        }
        if workflow || PAGES.contains(&path) {
            check_versions(path, text, tools, &mut problems);
        }
    }
    match tree.text(LOCK) {
        Some(text) => problems.extend(lock_problems(text, tools)),
        None => problems.push(format!("{LOCK}: is not a tracked text file")),
    }
    problems
}

/// Rule 3 on the requirements file `text`, whose entries may go on over
/// several lines that end in a backslash.
fn lock_problems(text: &str, tools: &Tools) -> Vec<String> {
    let mut problems = Vec::new();
    let mut locked = None;
    for entry in text.replace("\\\n", " ").lines() {
        let entry = entry.trim();
        if entry.is_empty() || entry.starts_with('#') {
            continue;
        }
        let mut words = entry.split_whitespace();
        let requirement = words.next().unwrap_or_default();
        let hashes: Vec<&str> = words.collect();
        let hashed = !hashes.is_empty()
            && hashes
                .iter()
                .all(|hash| hash.strip_prefix("--hash=sha256:").is_some_and(is_sha256));
        let exact = requirement.split_once("==").filter(|(name, version)| {
            let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.');
            !name.is_empty()
                && !version.is_empty()
                && name.chars().all(plain)
                && version.chars().all(plain)
        });
        match exact {
            Some(("build123d", version)) if hashed => locked = Some(version.to_string()),
            Some(_) if hashed => {}
            _ => problems.push(format!(
                "{LOCK}: `{requirement}` is not one exact version with its SHA-256 digests"
            )),
        }
    }
    if locked.as_ref() != Some(&tools.build123d) {
        problems.push(format!(
            "{LOCK}: does not hold build123d=={}, which {TABLE} registers",
            tools.build123d
        ));
    }
    problems
}

/// Rule 2 on one workflow file.
fn check_workflow(path: &str, text: &str, tools: &Tools, problems: &mut Vec<String>) {
    let mut report = |at: usize, problem: String| {
        problems.push(format!("{path}:{}: {problem}", line_of(text, at)));
    };
    let by_digest = tools.container();
    for (at, _) in text.match_indices(&tools.image) {
        let named = text[at..].strip_prefix(&by_digest);
        if !named.is_some_and(|rest| !rest.starts_with(|c: char| c.is_ascii_alphanumeric())) {
            report(
                at,
                format!(
                    "names the image `{}` other than as `{by_digest}`",
                    tools.image
                ),
            );
        }
    }
    for (at, _) in text.match_indices(".dmg") {
        let name = text[..at + 4]
            .rsplit(|c: char| c.is_whitespace() || matches!(c, '/' | '"' | '\'' | '='))
            .next()
            .unwrap_or_default();
        if name.to_ascii_lowercase().contains("kicad") && name != tools.disk_image {
            report(
                at,
                format!("names the disk image `{name}`, not `{}`", tools.disk_image),
            );
        }
    }
    let pinned = format!("=={}", tools.build123d);
    for (at, name) in text.match_indices("build123d") {
        let rest = &text[at + name.len()..];
        let constraint = rest.trim_start_matches([' ', '\t']);
        if constraint.starts_with(['=', '<', '>', '!', '~'])
            && !(constraint.starts_with(&pinned)
                && version_at_start(&constraint[2..]) == Some(tools.build123d.as_str()))
        {
            report(
                at,
                format!("gives build123d a version other than `{pinned}`"),
            );
        }
    }
}

/// Rule 3 on one file.
fn check_versions(path: &str, text: &str, tools: &Tools, problems: &mut Vec<String>) {
    for (name, expected) in [("KiCad", &tools.kicad), ("build123d", &tools.build123d)] {
        for (at, _) in text.match_indices(name) {
            let rest = &text[at + name.len()..];
            let after = rest.trim_start();
            if after.len() == rest.len() {
                continue;
            }
            if let Some(version) = version_at_start(after)
                && version != expected
            {
                problems.push(format!(
                    "{path}:{}: states {name} {version}, but {TABLE} registers {expected}",
                    line_of(text, at)
                ));
            }
        }
    }
}

/// The version that `text` starts with: three numbers with dots between them,
/// followed by neither a letter, a digit nor a fourth number.
fn version_at_start(text: &str) -> Option<&str> {
    let end = text
        .find(|c: char| !c.is_ascii_alphanumeric() && c != '.')
        .unwrap_or(text.len());
    // A full stop after the version ends a sentence.
    let version = text[..end].trim_end_matches('.');
    let parts: Vec<&str> = version.split('.').collect();
    let numbers = parts
        .iter()
        .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()));
    (parts.len() == 3 && numbers).then_some(version)
}

/// The line number of the byte at `offset`.
fn line_of(text: &str, offset: usize) -> usize {
    text[..offset].matches('\n').count() + 1
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repo;

    const WORKFLOW: &str = ".github/workflows/check.yml";

    fn table() -> String {
        let tree = Tree::load(&repo::root()).expect("the repository is a Git working copy");
        tree.text(TABLE).expect("the table is tracked").to_string()
    }

    fn tools() -> Tools {
        Tools::parse(&table()).expect("the table is valid")
    }

    /// A requirements file that locks build123d as the table registers it.
    fn lock() -> String {
        format!(
            "# Packages.\n\nanytree==2.13.0 \\\n    --hash=sha256:{0}\nbuild123d=={1} \\\n    --hash=sha256:{0} \\\n    --hash=sha256:{0}\n",
            "0".repeat(64),
            tools().build123d
        )
    }

    fn problems(path: &str, text: &str) -> Vec<String> {
        check(
            &Tree::from_files(&[(LOCK, &lock()), (path, text)]),
            &tools(),
        )
    }

    #[test]
    fn a_locked_package_needs_a_version_and_its_digests() {
        let tools = tools();
        let lock = lock();
        assert_eq!(lock_problems(&lock, &tools), Vec::<String>::new());
        let hash = format!(" \\\n    --hash=sha256:{}", "0".repeat(64));
        for (from, to) in [
            (format!("2.13.0{hash}"), "2.13.0".to_string()),
            ("anytree==2.13.0".to_string(), "anytree>=2.13.0".to_string()),
            ("anytree==2.13.0".to_string(), "anytree==2.*".to_string()),
            (
                "anytree==2.13.0".to_string(),
                "https://example.org/a.whl".to_string(),
            ),
            ("--hash=sha256:0".to_string(), "--hash=sha256:".to_string()),
            ("--hash=sha256:".to_string(), "--hash=md5:".to_string()),
        ] {
            let changed = lock.replacen(&from, &to, 1);
            assert_ne!(changed, lock, "{from}");
            let found = lock_problems(&changed, &tools);
            assert_eq!(found.len(), 1, "{to}: {found:?}");
            assert!(found[0].contains("is not one exact version"), "{found:?}");
        }
        for other in [
            lock.replace(
                &format!("build123d=={}", tools.build123d),
                "build123d==0.12.0",
            ),
            String::new(),
        ] {
            let found = lock_problems(&other, &tools);
            assert_eq!(found.len(), 1, "{found:?}");
            assert!(found[0].contains("does not hold build123d=="), "{found:?}");
        }
        assert_eq!(
            check(&Tree::default(), &tools),
            [format!("{LOCK}: is not a tracked text file")]
        );
    }

    #[test]
    fn the_table_of_this_repository_is_valid() {
        let tools = tools();
        assert_eq!(tools.image, "kicad/kicad");
        assert_eq!(
            tools.disk_image,
            format!("kicad-unified-universal-{}.dmg", tools.kicad)
        );
    }

    #[test]
    fn rejects_a_table_that_does_not_hold_together() {
        let table = table();
        let version = tools().kicad;
        for (from, to, problem) in [
            (
                format!("version = \"{version}\""),
                "version = \"10.0\"".to_string(),
                "`kicad.version` is not a version of three numbers",
            ),
            // An upgrade that forgets the disk image or the container image.
            (
                format!("version = \"{version}\""),
                "version = \"10.0.99\"".to_string(),
                "`kicad.macos.url` is not the https address of a disk image of 10.0.99",
            ),
            (
                format!("tag = \"{version}-full\""),
                "tag = \"10.0-full\"".to_string(),
                "`kicad.container.tag` is not a tag of",
            ),
            (
                "digest = \"sha256:".to_string(),
                "digest = \"sha512:".to_string(),
                "`kicad.container.digest` is not a SHA-256 digest",
            ),
            (
                "sha256 = \"".to_string(),
                "sha256 = \"0".to_string(),
                "`kicad.macos.sha256` is not a SHA-256 digest",
            ),
            (
                "linux/amd64\"".to_string(),
                "linux/arm64\"".to_string(),
                "`kicad.container.platform` is not `linux/amd64`",
            ),
            (
                "[python]\nversion = \"3.".to_string(),
                "[python]\nversion = \"3.12.".to_string(),
                "`python.version` is not a minor version of Python 3",
            ),
            (
                "[build123d]".to_string(),
                "[build123d]\npython = \"3\"".to_string(),
                "`build123d.python` is not a key of this table",
            ),
            (
                "image = \"kicad/kicad\"\n".to_string(),
                String::new(),
                "has no `kicad.container.image`",
            ),
        ] {
            assert!(table.contains(&from), "{from}");
            let found = Tools::parse(&table.replacen(&from, &to, 1)).expect_err(problem);
            assert!(found.contains(problem), "{found}");
        }
        assert!(Tools::parse("[kicad").is_err());
        assert_eq!(
            Tools::load(&Tree::default()),
            Err(format!("{TABLE}: is not a tracked text file"))
        );
    }

    #[test]
    fn a_workflow_that_agrees_with_the_table_passes() {
        let tools = tools();
        let text = format!(
            "# KiCad {} and build123d {}.\nimage: docker.io/{}@{}\nrun: pip install build123d=={} # build123d, KiCad 10\nurl: https://example.org/{}\n",
            tools.kicad,
            tools.build123d,
            tools.image,
            tools.digest,
            tools.build123d,
            tools.disk_image
        );
        assert_eq!(problems(WORKFLOW, &text), Vec::<String>::new());
    }

    #[test]
    fn rejects_a_workflow_that_uses_another_tool_than_the_table() {
        let tools = tools();
        let digest = &tools.digest;
        let other = format!("sha256:{}", "0".repeat(64));
        for (line, problem) in [
            (
                format!("image: kicad/kicad@{other}"),
                "names the image `kicad/kicad` other than as",
            ),
            (
                format!("image: kicad/kicad:{}-full", tools.kicad),
                "names the image `kicad/kicad` other than as",
            ),
            (
                format!("image: kicad/kicad@{digest}0"),
                "names the image `kicad/kicad` other than as",
            ),
            (
                "url: https://example.org/kicad-unified-universal-10.0.8.dmg".to_string(),
                "names the disk image `kicad-unified-universal-10.0.8.dmg`, not",
            ),
            (
                "run: pip install build123d==0.12.0".to_string(),
                "gives build123d a version other than",
            ),
            (
                format!("run: pip install 'build123d=={}1'", tools.build123d),
                "gives build123d a version other than",
            ),
            (
                format!("run: pip install 'build123d >= {}'", tools.build123d),
                "gives build123d a version other than",
            ),
            (
                "# The image of KiCad 10.0.8.".to_string(),
                "states KiCad 10.0.8, but xtask/design-tools.toml registers",
            ),
        ] {
            let found = problems(WORKFLOW, &format!("name: check\n{line}\n"));
            assert_eq!(found.len(), 1, "{line}: {found:?}");
            assert!(
                found[0].starts_with(&format!("{WORKFLOW}:2: {problem}")),
                "{line}: {found:?}"
            );
            // Only workflows and the pages of the tools are compared.
            assert_eq!(problems("docs/other.md", &line), Vec::<String>::new());
        }
    }

    #[test]
    fn rejects_a_page_that_states_another_version() {
        let tools = tools();
        for page in PAGES {
            let text = format!(
                "Made with KiCad\n{}. Models use build123d {}.\n",
                tools.kicad, tools.build123d
            );
            assert_eq!(problems(page, &text), Vec::<String>::new());
            let found = problems(page, "Made with KiCad\n10.0.8, and build123d 0.12.0.\n");
            assert_eq!(
                found,
                [
                    format!(
                        "{page}:1: states KiCad 10.0.8, but {TABLE} registers {}",
                        tools.kicad
                    ),
                    format!(
                        "{page}:2: states build123d 0.12.0, but {TABLE} registers {}",
                        tools.build123d
                    ),
                ]
            );
        }
    }

    #[test]
    fn reads_a_version_of_three_numbers() {
        for (text, version) in [
            ("10.0.9", Some("10.0.9")),
            ("10.0.9. Next", Some("10.0.9")),
            ("0.13.0,", Some("0.13.0")),
            ("10", None),
            ("10.0", None),
            ("10.0.9.1", None),
            ("10.0.9rc1", None),
            ("10.0.9-full", Some("10.0.9")),
            ("v10.0.9", None),
            ("", None),
        ] {
            assert_eq!(version_at_start(text), version, "{text:?}");
        }
    }
}
