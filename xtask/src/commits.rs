//! The commits step: the header of every commit message on the branch keeps
//! to the rules of `.githooks/commit-msg`.
//!
//! # Range
//!
//! The step checks the commits that `HEAD` reaches and the base does not,
//! `<base>..HEAD`, merge commits included. The base is the commit that the
//! [`BASE_VARIABLE`] environment variable names. When the variable is unset,
//! empty or all zeros, as GitHub gives for the commit before a push that
//! creates a branch, the base is the merge base of [`MAIN`] and `HEAD`.
//!
//! # Rules
//!
//! The step reads a message as Git stores it, so a line that starts with `#`
//! is a line like any other: Git has already removed the comments that it
//! writes for the editor. The header is the first line that is not blank. A
//! header that starts as Git writes one, with `Merge `, `Revert `, `Reapply `,
//! `fixup! `, `squash! ` or `amend! `, passes, whatever follows it. Any other
//! header has the form `<type>[(<scope>)][!]: <description>`, where the type
//! is one of [`TYPES`], the scope is one or more of `a`-`z`, `0`-`9`, `.`, `_`,
//! `/` and `-`, and the description starts with a character that is not white
//! space. The header is at most [`MAX_HEADER`] characters long, and the line
//! after it, if there is one, is blank, because Git reads the whole first
//! paragraph as the subject. A message that is not UTF-8 fails.

use std::path::Path;

use crate::check::Facts;
use crate::repo;

/// The environment variable that names the base commit.
pub const BASE_VARIABLE: &str = "CHECK_BASE";

/// The branch whose merge base with `HEAD` is the base otherwise.
pub const MAIN: &str = "origin/main";

/// The accepted commit types.
pub const TYPES: [&str; 11] = [
    "feat", "fix", "docs", "style", "refactor", "perf", "test", "build", "ci", "chore", "revert",
];

/// The header prefixes that pass without further checks.
const EXEMPT: [&str; 6] = [
    "Merge ", "Revert ", "Reapply ", "fixup! ", "squash! ", "amend! ",
];

/// The longest accepted header, in characters.
pub const MAX_HEADER: usize = 72;

/// The commits step, with the base taken from [`BASE_VARIABLE`]. The base,
/// where it came from and the number of commits checked become facts.
pub fn run(root: &Path, facts: &mut Facts) -> Result<(), String> {
    let given = std::env::var(BASE_VARIABLE).ok();
    check_range(root, given.as_deref(), facts)
}

/// Where the base of the range comes from.
#[derive(Debug, PartialEq, Eq)]
enum Base<'a> {
    /// The commit that the variable names.
    Given(&'a str),
    /// The merge base of [`MAIN`] and `HEAD`.
    MergeBase,
}

fn base(given: Option<&str>) -> Base<'_> {
    match given {
        Some(value) if !value.is_empty() && !value.bytes().all(|byte| byte == b'0') => {
            Base::Given(value)
        }
        _ => Base::MergeBase,
    }
}

/// Checks the commits after the base that `given` selects.
fn check_range(root: &Path, given: Option<&str>, facts: &mut Facts) -> Result<(), String> {
    let base = match base(given) {
        Base::Given(value) => {
            facts.push(("base_from".to_string(), BASE_VARIABLE.to_string()));
            let spec = format!("{value}^{{commit}}");
            git(root, &["rev-parse", "--verify", "--quiet", &spec]).map_err(|_| {
                format!("{BASE_VARIABLE}=`{value}` does not name a commit in this repository")
            })?
        }
        Base::MergeBase => {
            facts.push((
                "base_from".to_string(),
                format!("merge base of {MAIN} and HEAD"),
            ));
            git(root, &["merge-base", MAIN, "HEAD"]).map_err(|error| {
                format!(
                    "cannot find the merge base of {MAIN} and HEAD ({error}); fetch {MAIN} or set {BASE_VARIABLE} to the commit to check from"
                )
            })?
        }
    };
    let base = String::from_utf8_lossy(&base).trim().to_string();
    facts.push(("base".to_string(), base.clone()));
    let range = format!("{base}..HEAD");
    let log = git(root, &["log", "-z", "--reverse", "--format=%H%n%B", &range])?;
    let commits = parse_log(&log)?;
    facts.push(("commits".to_string(), commits.len().to_string()));
    println!("commits: {} in {range}", commits.len());
    let problems: Vec<String> = commits
        .iter()
        .filter_map(|commit| {
            let problem = match commit.message {
                Some(message) => problem(message)?,
                None => "the message is not UTF-8".to_string(),
            };
            Some(format!("commit {}: {problem}", short(commit.id)))
        })
        .collect();
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems.join("\n"))
    }
}

/// Runs git in `root` and returns its standard output, or its standard
/// error as the error.
fn git(root: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    let output = repo::git(root)
        .args(args)
        .output()
        .map_err(|error| format!("cannot run git: {error}"))?;
    if output.status.success() {
        Ok(output.stdout)
    } else {
        Err(format!(
            "git {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        ))
    }
}

/// A commit and its message; `None` when the message is not UTF-8.
#[derive(Debug, PartialEq, Eq)]
struct Commit<'a> {
    id: &'a str,
    message: Option<&'a str>,
}

/// The commits of `git log -z --format=%H%n%B` output.
fn parse_log(log: &[u8]) -> Result<Vec<Commit<'_>>, String> {
    log.split(|&byte| byte == 0)
        .filter(|record| !record.is_empty())
        .map(|record| {
            let (id, message) = match record.iter().position(|&byte| byte == b'\n') {
                Some(at) => (&record[..at], &record[at + 1..]),
                None => (record, &[][..]),
            };
            let id = std::str::from_utf8(id)
                .ok()
                .filter(|id| !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_hexdigit()))
                .ok_or_else(|| {
                    format!(
                        "unexpected git log record `{}`",
                        String::from_utf8_lossy(record)
                    )
                })?;
            Ok(Commit {
                id,
                message: std::str::from_utf8(message).ok(),
            })
        })
        .collect()
}

/// The first twelve digits of a commit id.
fn short(id: &str) -> &str {
    id.get(..12).unwrap_or(id)
}

/// White space as the POSIX `space` class of the C locale defines it.
fn is_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\u{b}' | '\u{c}' | '\r')
}

/// Whether Git reads `line` as blank: it is empty or holds only spaces, tabs
/// and carriage returns.
fn is_blank(line: &str) -> bool {
    line.chars().all(|c| matches!(c, ' ' | '\t' | '\r'))
}

/// The header of a commit message, its first line that is not blank, and the
/// line after it.
fn header(message: &str) -> Option<(&str, Option<&str>)> {
    let mut lines = message.split('\n').skip_while(|line| is_blank(line));
    lines.next().map(|header| (header, lines.next()))
}

/// Why the header of `message`, or the line after it, breaks the rules, if one
/// does.
pub fn problem(message: &str) -> Option<String> {
    let Some((header, next)) = header(message) else {
        return Some("the message has no header".to_string());
    };
    if EXEMPT.iter().any(|prefix| header.starts_with(prefix)) {
        return None;
    }
    if !TYPES
        .iter()
        .any(|kind| header.strip_prefix(kind).is_some_and(follows_the_type))
    {
        return Some(format!(
            "header `{header}` does not follow Conventional Commits: expected `<type>[(scope)][!]: <description>` with a type of {}",
            TYPES.join(", ")
        ));
    }
    let length = header.chars().count();
    if length > MAX_HEADER {
        return Some(format!(
            "header `{header}` is {length} characters; keep it at most {MAX_HEADER}"
        ));
    }
    next.filter(|next| !is_blank(next))
        .map(|next| format!("the line after the header `{header}` is not blank: `{next}`"))
}

/// Whether `rest`, the header after its type, is `[(<scope>)][!]: ` followed
/// by a description that does not start with white space.
fn follows_the_type(rest: &str) -> bool {
    let rest = match rest.strip_prefix('(') {
        Some(inner) => {
            let Some(close) = inner.find(')') else {
                return false;
            };
            let scope = &inner[..close];
            let valid = |c: char| {
                c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '/' | '-')
            };
            if scope.is_empty() || !scope.chars().all(valid) {
                return false;
            }
            &inner[close + 1..]
        }
        None => rest,
    };
    let rest = rest.strip_prefix('!').unwrap_or(rest);
    rest.strip_prefix(": ")
        .and_then(|description| description.chars().next())
        .is_some_and(|first| !is_space(first))
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io::Write;
    use std::path::PathBuf;
    use std::process::{Command, Stdio};

    use super::*;
    use crate::receipt::GitState;
    use crate::repo::Tree;

    #[test]
    fn accepts_conventional_headers() {
        for message in [
            "docs: describe the graph view",
            "feat(parser): support exact decimal literals\n\nBody text.\n",
            "fix(a.b_c/d-9)!: change the result contract",
            "refactor!: drop the old view model",
            "revert: undo the layout change",
            "ci: x",
        ] {
            assert_eq!(problem(message), None, "{message}");
        }
        for kind in TYPES {
            assert_eq!(problem(&format!("{kind}: do it")), None, "{kind}");
        }
    }

    #[test]
    fn exempt_headers_pass_as_in_the_hook() {
        for message in [
            "Merge pull request #2 from someone/branch",
            "Merge branch 'main' into topic",
            "Revert \"feat: add a view\"",
            "Reapply \"feat: add a view\"",
            "amend! docs: describe the graph view\n\ndocs: describe it",
            "fixup! docs: describe the graph view",
            "squash! anything at all, even longer than the limit of seventy-two characters",
        ] {
            assert_eq!(problem(message), None, "{message}");
        }
        assert!(problem("Merged the branch").is_some());
        assert!(problem("fixup!docs: no space").is_some());
    }

    #[test]
    fn skips_blank_lines_before_the_header() {
        let message = "\n \t\r\ndocs: describe it\n";
        assert_eq!(header(message), Some(("docs: describe it", Some(""))));
        assert_eq!(problem(message), None);
        for message in ["", "\n \n"] {
            assert_eq!(
                problem(message),
                Some("the message has no header".to_string())
            );
        }
        // Git has stored the message, so `#` starts no comment in it.
        assert!(problem("# Heading of the message\n\ndocs: x").is_some());
    }

    #[test]
    fn rejects_headers_that_do_not_follow_the_form() {
        for message in [
            "Add a view",
            "feature: add a view",
            "Docs: capitalized type",
            "docs:missing space",
            "docs:  two spaces",
            "docs: ",
            "docs()",
            "docs(): empty scope",
            "docs(Scope): upper case scope",
            "docs(scope: unclosed",
            "docs(a b): space in scope",
            "docs!!: twice",
            "docs (scope): space before scope",
            "docs\u{b}: vertical tab",
            "docs: \tdescription starting with a tab",
        ] {
            let found = problem(message).unwrap_or_default();
            assert!(
                found.contains("does not follow Conventional Commits"),
                "{message}: {found}"
            );
        }
    }

    #[test]
    fn limits_the_header_to_72_characters() {
        let at_limit = format!("docs: {}", "x".repeat(MAX_HEADER - 6));
        assert_eq!(at_limit.chars().count(), MAX_HEADER);
        assert_eq!(problem(&at_limit), None);
        let over = format!("{at_limit}y");
        assert!(
            problem(&over).is_some_and(|found| found.contains("is 73 characters")),
            "{over}"
        );
        // Characters are counted, not bytes.
        let wide = format!("docs: {}", "\u{3be}".repeat(MAX_HEADER - 6));
        assert_eq!(problem(&wide), None);
        // Only the header counts.
        assert_eq!(problem(&format!("docs: x\n\n{}", "y".repeat(200))), None);
    }

    /// The directory of the hooks of this repository.
    fn hooks() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../.githooks")
    }

    /// Whether `.githooks/commit-msg` passes `message`, which `editor` says
    /// that Git let the user edit. Checks that the locale makes no difference;
    /// a locale that the machine lacks counts as `C`.
    fn hook_passes(name: &str, message: &str, editor: bool) -> bool {
        let target = Path::new(env!("CARGO_MANIFEST_DIR")).join("target");
        fs::create_dir_all(&target).unwrap();
        let file = target.join(format!("commits-test-hook-{name}-{}", std::process::id()));
        fs::write(&file, message).unwrap();
        let passes = ["C", "C.UTF-8", "en_US.UTF-8"].map(|locale| {
            Command::new("sh")
                .arg(hooks().join("commit-msg"))
                .arg(&file)
                .env("LC_ALL", locale)
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_CONFIG_COUNT", "2")
                .env("GIT_CONFIG_KEY_0", "core.commentChar")
                .env("GIT_CONFIG_VALUE_0", "#")
                .env("GIT_CONFIG_KEY_1", "commit.cleanup")
                .env("GIT_CONFIG_VALUE_1", "default")
                .env("GIT_EDITOR", if editor { "editor" } else { ":" })
                .stderr(Stdio::null())
                .status()
                .unwrap()
                .success()
        });
        fs::remove_file(&file).unwrap();
        assert!(passes.iter().all(|&pass| pass == passes[0]), "{name}");
        passes[0]
    }

    #[test]
    fn the_hook_counts_characters_as_the_step_does() {
        // Characters of one to four bytes in UTF-8. The `sh` of the hosted
        // runner gives the length of a variable in bytes, and so do other
        // shells in the C locale.
        for (name, character) in [("one", "a"), ("two", "ξ"), ("three", "中"), ("four", "𝑥")] {
            for (length, passes) in [(MAX_HEADER, true), (MAX_HEADER + 1, false)] {
                let message = format!("docs: {}\n", character.repeat(length - 6));
                assert_eq!(problem(&message).is_none(), passes, "{name} {length}");
                let hook = hook_passes(&format!("{name}-{length}"), &message, false);
                assert_eq!(hook, passes, "hook: {name} {length}");
            }
        }
    }

    #[test]
    fn a_blank_line_follows_the_header_as_in_the_hook() {
        for (name, message) in [
            ("no-body", "docs: x\n"),
            ("no-line-end", "docs: x"),
            ("body", "docs: x\n\nBody.\n"),
            ("white-space", "docs: x\n \t\nBody.\n"),
            ("carriage-returns", "docs: x\r\n\r\nBody.\r\n"),
            ("hash-in-the-body", "docs: x\n\n#29 is the reason.\n"),
            ("merge", "Merge branch 'main' into topic\nConflicts: a\n"),
            ("revert", "Revert \"feat: x\"\nThis reverts a commit.\n"),
            ("reapply", "Reapply \"feat: x\"\nThis reverts a commit.\n"),
            ("fixup", "fixup! docs: x\nBody.\n"),
            ("amend", "amend! docs: x\n\ndocs: y\n"),
        ] {
            assert_eq!(problem(message), None, "{name}");
            assert!(hook_passes(name, message, false), "hook: {name}");
        }
        for (name, message) in [
            ("body-at-once", "docs: x\nBody.\n"),
            ("body-at-once-no-line-end", "docs: x\nBody."),
            ("carriage-return-at-once", "docs: x\r\nBody.\r\n"),
            ("hash-at-once", "docs: x\n#29 is the reason.\n"),
            ("no-break-space", "docs: x\n\u{a0}\nBody.\n"),
            ("form-feed", "docs: x\n\u{c}\nBody.\n"),
        ] {
            let found = problem(message).unwrap_or_default();
            assert!(found.contains("is not blank"), "{name}: {found}");
            assert!(!hook_passes(name, message, false), "hook: {name}");
        }
    }

    #[test]
    fn the_hook_reads_an_edited_message_without_its_comments() {
        let scissors =
            "# ------------------------ >8 ------------------------\ndiff --git a/x b/x\n";
        for (name, message, passes) in [
            ("comment", "docs: x\n# comment\n\nBody.\n".to_string(), true),
            ("comment-first", "# comment\ndocs: x\n".to_string(), true),
            ("scissors", format!("docs: x\n\n{scissors}"), true),
            ("scissors-at-once", format!("docs: x\n{scissors}"), true),
            (
                "comment-between",
                "docs: x\n# comment\nBody.\n".to_string(),
                false,
            ),
            (
                "indented-hash",
                "docs: x\n  # not a comment\n".to_string(),
                false,
            ),
            ("only-comments", "# comment\n".to_string(), false),
        ] {
            let edited = hook_passes(&format!("edited-{name}"), &message, true);
            assert_eq!(edited, passes, "{name}");
        }
    }

    #[test]
    fn the_hook_judges_the_message_that_git_stores() {
        let scratch = Scratch::new("hook");
        // An editor that writes `lines` above what Git put into the file.
        let above = |lines: &str| {
            format!(
                "f() {{ {{ printf '{lines}'; cat \"$1\"; }} >\"$1.new\" && mv \"$1.new\" \"$1\"; }}; f"
            )
        };
        // The last value is the verdict when no setting changes what Git does.
        let ways = [
            (
                vec!["-m", "docs: x\n\n#29 is why"],
                "false".to_string(),
                true,
            ),
            (vec!["-m", "docs: x\n#29 is why"], "false".into(), false),
            (vec!["-m", "# Heading\n\ndocs: x"], "false".into(), false),
            (vec!["-em", "docs: x\n#29 is why"], "true".into(), true),
            (vec!["-em", "docs: x\nBody."], "true".into(), false),
            (vec![], above("docs: x\n"), true),
            (vec![], above("docs: x\n#29 is why\n"), true),
            (vec!["--verbose"], above("docs: x"), true),
            (vec!["--verbose"], above("docs: x\nBody.\n"), false),
        ];
        // Every commit changes a file, so that `--verbose` has a change to show.
        let file = scratch.dir.join("file.txt");
        fs::write(&file, "0\n").unwrap();
        scratch.git(&["add", "file.txt"], None);
        let mut commits = 0;
        let mut commit = |settings: &[String], args: &[&str], editor: &str| {
            commits += 1;
            fs::write(&file, format!("{commits}\n")).unwrap();
            let mut command = scratch.command(&[]);
            for setting in settings {
                command.args(["-c", setting]);
            }
            command
                .args(["commit", "--all", "--quiet", "--no-gpg-sign"])
                .args(args)
                .env("GIT_EDITOR", editor)
                .stderr(Stdio::null());
            command.status().unwrap().success()
        };
        for character in ["#", ";", "auto"] {
            for cleanup in ["default", "strip", "whitespace", "verbatim", "scissors"] {
                for (args, editor, usual) in &ways {
                    // Versions of Git differ in what they strip here.
                    if (character, cleanup, editor.as_str()) == ("auto", "strip", "false") {
                        continue;
                    }
                    let case = format!("{character} {cleanup} {args:?} {editor}");
                    let mut settings = vec![
                        format!("core.commentChar={character}"),
                        format!("commit.cleanup={cleanup}"),
                        "core.hooksPath=/dev/null".to_string(),
                    ];
                    assert!(commit(&settings, args, editor), "{case}");
                    let stored = scratch.git(&["log", "-1", "--format=%B"], None);
                    settings[2] = format!("core.hooksPath={}", hooks().display());
                    let passes = commit(&settings, args, editor);
                    assert_eq!(passes, problem(&stored).is_none(), "{case}: {stored}");
                    if (character, cleanup) == ("#", "default") {
                        assert_eq!(passes, *usual, "{case}: {stored}");
                    }
                }
            }
        }
    }

    #[test]
    fn the_base_comes_from_the_variable_unless_it_is_unset_or_zero() {
        assert_eq!(base(Some("abc123")), Base::Given("abc123"));
        assert_eq!(base(None), Base::MergeBase);
        assert_eq!(base(Some("")), Base::MergeBase);
        assert_eq!(base(Some(&"0".repeat(40))), Base::MergeBase);
        assert_eq!(base(Some("0001")), Base::Given("0001"));
    }

    #[test]
    fn parses_git_log_records() {
        let log = b"aa11\ndocs: one\n\nbody\n\0bb22\nfeat: two\xff\n\0cc33\0";
        assert_eq!(
            parse_log(log).unwrap(),
            [
                Commit {
                    id: "aa11",
                    message: Some("docs: one\n\nbody\n"),
                },
                Commit {
                    id: "bb22",
                    message: None,
                },
                Commit {
                    id: "cc33",
                    message: Some(""),
                },
            ]
        );
        assert_eq!(parse_log(b"").unwrap(), []);
        assert!(parse_log(b"not an id\nx\0").is_err());
    }

    /// A Git repository in this crate's ignored build directory, with Git
    /// configuration from outside the repository turned off.
    struct Scratch {
        dir: PathBuf,
    }

    impl Scratch {
        fn new(name: &str) -> Scratch {
            let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("target")
                .join(format!("commits-test-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            let scratch = Scratch { dir };
            scratch.git(&["init", "--quiet"], None);
            scratch
        }

        /// A Git command with the arguments `args`.
        fn command(&self, args: &[&str]) -> Command {
            let mut command = repo::git(&self.dir);
            command
                .args(args)
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_AUTHOR_NAME", "Test")
                .env("GIT_AUTHOR_EMAIL", "test@example.org")
                .env("GIT_COMMITTER_NAME", "Test")
                .env("GIT_COMMITTER_EMAIL", "test@example.org");
            command
        }

        fn git(&self, args: &[&str], input: Option<&str>) -> String {
            let mut child = self
                .command(args)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            let mut stdin = child.stdin.take().unwrap();
            stdin
                .write_all(input.unwrap_or_default().as_bytes())
                .unwrap();
            drop(stdin);
            let output = child.wait_with_output().unwrap();
            assert!(output.status.success(), "git {args:?}");
            String::from_utf8(output.stdout).unwrap().trim().to_string()
        }

        /// Adds a commit with `message` on top of `parent` and moves the
        /// current branch to it. The hook does not run for plumbing commands.
        fn commit(&self, parent: Option<&str>, message: &str) -> String {
            let tree = self.git(&["write-tree"], None);
            let mut args = vec!["commit-tree", "--no-gpg-sign", tree.as_str()];
            if let Some(parent) = parent {
                args.extend(["-p", parent]);
            }
            let id = self.git(&args, Some(message));
            self.git(&["update-ref", "HEAD", &id], None);
            id
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }

    fn checked(scratch: &Scratch, given: Option<&str>) -> (Result<(), String>, Facts) {
        let mut facts = Facts::new();
        let result = check_range(&scratch.dir, given, &mut facts);
        (result, facts)
    }

    fn fact<'a>(facts: &'a Facts, key: &str) -> Option<&'a str> {
        facts
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.as_str())
    }

    #[test]
    fn checks_the_commits_after_the_base() {
        let scratch = Scratch::new("range");
        let first = scratch.commit(None, "docs: initialize the repository\n");
        scratch.git(&["update-ref", "refs/remotes/origin/main", &first], None);
        let good = scratch.commit(Some(&first), "feat(xtask): add a step\n");
        let bad = scratch.commit(Some(&good), "Add a step without a type\n");
        let merge = scratch.commit(Some(&bad), "Merge branch 'topic'\n");

        // Without a base, the range starts at the merge base with origin/main.
        let (result, facts) = checked(&scratch, None);
        let detail = result.expect_err("the bad header fails");
        assert_eq!(detail.lines().count(), 1, "{detail}");
        assert!(
            detail.starts_with(&format!("commit {}: header `Add a step", &bad[..12])),
            "{detail}"
        );
        assert_eq!(fact(&facts, "base"), Some(first.as_str()));
        assert_eq!(
            fact(&facts, "base_from"),
            Some("merge base of origin/main and HEAD")
        );
        assert_eq!(fact(&facts, "commits"), Some("3"));

        // An all-zero base also falls back to the merge base.
        let (result, _) = checked(&scratch, Some(&"0".repeat(40)));
        assert!(result.is_err());

        // A given base limits the range.
        let (result, facts) = checked(&scratch, Some(&bad));
        assert_eq!(result, Ok(()));
        assert_eq!(fact(&facts, "base"), Some(bad.as_str()));
        assert_eq!(fact(&facts, "base_from"), Some(BASE_VARIABLE));
        assert_eq!(fact(&facts, "commits"), Some("1"));

        // An empty range passes.
        let (result, facts) = checked(&scratch, Some(&merge));
        assert_eq!(result, Ok(()));
        assert_eq!(fact(&facts, "commits"), Some("0"));

        // The receipt and the tracked files are read from the same
        // repository.
        assert_eq!(GitState::read(&scratch.dir).commit, Some(merge));
        let tree = Tree::load(&scratch.dir).expect("the scratch repository is read");
        assert_eq!(tree.entries().count(), 0);
    }

    #[test]
    fn a_repository_named_in_the_environment_is_left_alone() {
        // Git names its own repository in the environment of a hook and of
        // the commands of a rebase. The test above runs once more in a process
        // that has another repository there, which holds one tracked file.
        let other = Scratch::new("environment");
        fs::write(other.dir.join("tracked.txt"), "tracked\n").unwrap();
        other.git(&["add", "tracked.txt"], None);
        other.commit(None, "docs: initialize the repository\n");
        let state = || {
            (
                other.git(&["for-each-ref"], None),
                other.git(&["rev-parse", "HEAD"], None),
                other.git(&["ls-files", "--stage"], None),
            )
        };
        let before = state();
        let git_dir = other.dir.join(".git");
        let run = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "commits::tests::checks_the_commits_after_the_base",
            ])
            .env("GIT_DIR", &git_dir)
            .env("GIT_WORK_TREE", &other.dir)
            .env("GIT_INDEX_FILE", git_dir.join("index"))
            // This setting would make `git init` fail.
            .env("GIT_CONFIG_PARAMETERS", "'core.bare'='neither'")
            .output()
            .unwrap();
        assert_eq!(state(), before, "the other repository changed");
        let text = String::from_utf8_lossy(&run.stdout);
        assert!(text.contains("test result: ok. 1 passed"), "{text}");
    }

    #[test]
    fn rejects_a_base_that_names_no_commit() {
        let scratch = Scratch::new("bad-base");
        scratch.commit(None, "docs: initialize the repository\n");
        let (result, _) = checked(&scratch, Some("no-such-ref"));
        assert_eq!(
            result,
            Err("CHECK_BASE=`no-such-ref` does not name a commit in this repository".to_string())
        );
        // Without origin/main there is no merge base either.
        let (result, facts) = checked(&scratch, None);
        let detail = result.expect_err("there is no merge base");
        assert!(
            detail.starts_with("cannot find the merge base of origin/main and HEAD"),
            "{detail}"
        );
        assert_eq!(fact(&facts, "base"), None);
    }
}
