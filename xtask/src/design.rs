//! `cargo xtask design`: the checks that run the design tools on every KiCad
//! project of the repository, and that try the export of a model.
//!
//! The tools are those that `xtask/design-tools.toml` registers: KiCad runs in
//! its container image, named by its digest and without a network, and the
//! Python packages are installed from [`LOCK`] into a virtual environment.
//! Every step works on copies of the tracked files, so the tools change
//! nothing in the working tree. The reports and the exports of a run stay in
//! [`RESULTS`].
//!
//! The project in [`CHECK_BOARD`] belongs to the checks: it is a small board
//! that holds one instance of what they judge, and the negative cases break
//! copies of it.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::thread;
use std::time::Duration;

use crate::check::{Action, Facts, Step};
use crate::design_tools::{LOCK, Tools};
use crate::exports::{self, Files, Geometry};
use crate::files::{CHECK_FILES, DESIGN};
use crate::kicad::{self, Report, Violation};
use crate::repo::{Entry, Tree};

/// The directory of the reports and the exports, which CI uploads.
const RESULTS: &str = "artifacts/design";

/// The directory of the copies that the tools work on and of the virtual
/// environment.
const WORK: &str = "xtask/target/design";

/// The project that the negative cases change.
const CHECK_BOARD: Project = Project::fixed("xtask/design/check-board", "check-board");

/// The program that measures STEP files.
const MEASURE: &str = "xtask/design/measure_step.py";

/// The program that writes the model of the check block.
const BLOCK: &str = "xtask/design/block.py";

/// The layers besides copper that a manufacturer needs, of those that a board
/// uses.
const LAYERS: [&str; 7] = [
    "F.Mask",
    "B.Mask",
    "F.Paste",
    "B.Paste",
    "F.SilkS",
    "B.SilkS",
    "Edge.Cuts",
];

/// The columns of a bill of materials. The part and its manufacturer come from
/// the fields of the same names in the schematic.
const COLUMNS: &str = "Reference,Value,Footprint,Manufacturer,MPN,${QUANTITY},${DNP}";

/// The columns that parts on one line of a bill of materials have in common.
const GROUPS: &str = "Value,Footprint,Manufacturer,MPN,${DNP}";

/// How often the container image is asked for: a registry may not answer once.
const PULLS: u32 = 3;

/// The exit status of a rule check that found an error or a warning.
const VIOLATIONS: i32 = 5;

/// The steps of `cargo xtask design`, in the order they run.
pub fn steps() -> Vec<Step> {
    let step = |name, check: fn(&Path, &mut Facts) -> Result<(), String>| Step {
        name,
        action: Action::Internal(Box::new(check)),
    };
    vec![
        step("tools", install_tools),
        step("rules", check_rules),
        step("negative-cases", check_negative_cases),
        step("exports", check_exports),
        step("board-models", check_board_models),
        step("part-models", check_part_models),
    ]
}

/// A KiCad project: a schematic, a board, its rules and its settings, with one
/// name in one directory.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Project {
    /// The repository-relative directory.
    dir: std::borrow::Cow<'static, str>,
    /// The name of the files without their extension.
    name: std::borrow::Cow<'static, str>,
}

impl Project {
    const fn fixed(dir: &'static str, name: &'static str) -> Project {
        Project {
            dir: std::borrow::Cow::Borrowed(dir),
            name: std::borrow::Cow::Borrowed(name),
        }
    }

    /// The repository-relative path of the file with `extension`.
    fn file(&self, extension: &str) -> String {
        format!("{}/{}.{extension}", self.dir, self.name)
    }
}

/// Every project among the tracked files. A KiCad file that belongs to no
/// project would not be checked, so a board needs one of its name, and a
/// schematic, which may be a sheet of another, one in its directory or above.
fn projects(tree: &Tree) -> Result<Vec<Project>, String> {
    let named = |extension: &'static str| {
        tree.entries().filter_map(move |(path, _)| {
            let (dir, file) = path.rsplit_once('/')?;
            let name = file.strip_suffix(extension)?.strip_suffix('.')?;
            Some(Project {
                dir: dir.to_string().into(),
                name: name.to_string().into(),
            })
        })
    };
    let projects: Vec<Project> = named("kicad_pro").collect();
    let mut problems = Vec::new();
    for project in &projects {
        for (extension, why) in [
            ("kicad_sch", "without which KiCad skips checks"),
            ("kicad_pcb", "without which KiCad skips checks"),
            ("kicad_dru", "which may be empty"),
        ] {
            let path = project.file(extension);
            if tree.text(&path).is_none() {
                problems.push(format!(
                    "{}: has no {path}, {why}",
                    project.file("kicad_pro")
                ));
            }
        }
    }
    for board in named("kicad_pcb").filter(|board| !projects.contains(board)) {
        problems.push(format!(
            "{}: is the board of no project",
            board.file("kicad_pcb")
        ));
    }
    let above = |sheet: &Project| {
        projects
            .iter()
            .any(|project| format!("{}/", sheet.dir).starts_with(&format!("{}/", project.dir)))
    };
    for sheet in named("kicad_sch").filter(|sheet| !above(sheet)) {
        problems.push(format!(
            "{}: is a schematic of no project",
            sheet.file("kicad_sch")
        ));
    }
    if problems.is_empty() {
        Ok(projects)
    } else {
        Err(problems.join("\n"))
    }
}

/// What a step works with.
struct Session {
    root: PathBuf,
    tree: Tree,
    tools: Tools,
    projects: Vec<Project>,
}

impl Session {
    fn open(root: &Path) -> Result<Session, String> {
        let tree = Tree::load(root)?;
        Ok(Session {
            root: root.to_path_buf(),
            tools: Tools::load(&tree)?,
            projects: projects(&tree)?,
            tree,
        })
    }

    /// The Python of the virtual environment.
    fn python(&self) -> PathBuf {
        self.root.join(WORK).join("python/bin/python")
    }

    /// A new copy of the tracked design files and the files of the checks,
    /// which the user of the container can read and write.
    fn copy(&self, name: &str) -> Result<Copy<'_>, String> {
        let dir = self.root.join(WORK).join(name);
        if dir.exists() {
            fs::remove_dir_all(&dir)
                .map_err(|error| format!("cannot remove {}: {error}", dir.display()))?;
        }
        let copy = Copy { session: self, dir };
        copy.make_dir("")?;
        for (path, entry) in self.tree.entries() {
            let design = path.starts_with(CHECK_FILES)
                || path
                    .split_once('/')
                    .is_some_and(|(first, _)| DESIGN.contains(&first));
            if let Entry::File(content) = entry
                && design
            {
                copy.write(path, content)?;
            }
        }
        Ok(copy)
    }

    /// Keeps `content` as `name` among the results, for the design in `dir`.
    fn keep(&self, dir: &str, name: &str, content: &[u8]) -> Result<(), String> {
        let path = self.root.join(RESULTS).join(dir).join(name);
        path.parent()
            .map_or(Ok(()), fs::create_dir_all)
            .and_then(|()| fs::write(&path, content))
            .map_err(|error| format!("cannot write {}: {error}", path.display()))
    }
}

/// A copy of the design files that the tools may change.
struct Copy<'a> {
    session: &'a Session,
    dir: PathBuf,
}

impl Copy<'_> {
    /// Makes the directory `path` with every directory above it in the copy.
    fn make_dir(&self, path: &str) -> Result<(), String> {
        let mut dir = self.dir.clone();
        let parts = std::iter::once("").chain(path.split('/').filter(|part| !part.is_empty()));
        for part in parts {
            if !part.is_empty() {
                dir.push(part);
            }
            if !dir.exists() {
                fs::create_dir_all(&dir)
                    .and_then(|()| open(&dir, 0o777))
                    .map_err(|error| format!("cannot make {}: {error}", dir.display()))?;
            }
        }
        Ok(())
    }

    fn write(&self, path: &str, content: &[u8]) -> Result<(), String> {
        self.make_dir(crate::repo::parent(path))?;
        let target = self.dir.join(path);
        fs::write(&target, content)
            .and_then(|()| open(&target, 0o666))
            .map_err(|error| format!("cannot write {}: {error}", target.display()))
    }

    fn read(&self, path: &str) -> Result<String, String> {
        fs::read_to_string(self.dir.join(path))
            .map_err(|error| format!("cannot read {path} after the tool ran: {error}"))
    }

    /// `kicad-cli` with `args` in the container, in the copy.
    fn command(&self, args: &[&str]) -> Command {
        println!("$ kicad-cli {}", args.join(" "));
        let mut command = Command::new("docker");
        command
            .args(["run", "--rm", "--network", "none", "--workdir", "/work"])
            .args(["--platform", &self.session.tools.platform])
            .arg("--volume")
            .arg(format!("{}:/work", self.dir.display()))
            .arg(self.session.tools.container())
            .arg("kicad-cli")
            .args(args);
        command
    }

    /// Runs `kicad-cli` with `args`, which must exit with status 0, and gives
    /// its standard output.
    fn kicad(&self, args: &[&str]) -> Result<String, String> {
        output_of(&mut self.command(args))
    }

    /// Whether the rule check `args` exits with status 0 when it is asked to
    /// tell by its status whether it found an error or a warning.
    fn passes(&self, args: &[&str]) -> Result<bool, String> {
        let args = [args, &["--exit-code-violations"]].concat();
        let status = self
            .command(&args)
            .stdout(Stdio::null())
            .status()
            .map_err(|error| format!("cannot run docker: {error}"))?;
        match status.code() {
            Some(0) => Ok(true),
            Some(VIOLATIONS) => Ok(false),
            _ => Err(format!("kicad-cli {} exited with {status}", args.join(" "))),
        }
    }

    /// Runs the rule check `args`, which writes its report to `path`, and
    /// gives its standard output and the report. KiCad does not say when it
    /// cannot write a report, so an older one is removed first.
    fn report(&self, args: &[&str], path: &str) -> Result<(String, String), String> {
        let file = self.dir.join(path);
        if file.exists() {
            fs::remove_file(&file).map_err(|error| format!("cannot remove {path}: {error}"))?;
        }
        let args = [
            args,
            &["--format", "json", "--severity-all", "--output", path],
        ]
        .concat();
        let output = self.kicad(&args)?;
        Ok((output, self.read(path)?))
    }

    /// Runs the electrical rule check of `project` and reads its report.
    fn electrical(&self, project: &Project) -> Result<(Report, String), String> {
        let args = ["sch", "erc", &project.file("kicad_sch")];
        let (_, text) = self.report(&args, &project.file("erc.json"))?;
        Ok((Report::electrical(&text)?, text))
    }

    /// Runs the design rule check of `project`, with its comparison with the
    /// schematic, and reads its report. With `refill`, KiCad first fills the
    /// zones and afterwards saves the board.
    fn design(&self, project: &Project, refill: bool) -> Result<(Report, String), String> {
        let board = project.file("kicad_pcb");
        let mut args = vec!["pcb", "drc", &board, "--schematic-parity"];
        if refill {
            args.extend(["--refill-zones", "--save-board"]);
        }
        let (output, text) = self.report(&args, &project.file("drc.json"))?;
        if !kicad::compared_with_schematic(&output) {
            return Err(format!(
                "KiCad did not compare {board} with its schematic:\n{output}"
            ));
        }
        Ok((Report::design(&text)?, text))
    }
}

/// Sets the mode of `path`, whatever the umask is.
fn open(path: &Path, mode: u32) -> std::io::Result<()> {
    fs::set_permissions(path, fs::Permissions::from_mode(mode))
}

/// Runs `command`, which must exit with status 0, and gives its standard
/// output.
fn output_of(command: &mut Command) -> Result<String, String> {
    let program = command.get_program().to_string_lossy().into_owned();
    let Output {
        status,
        stdout,
        stderr,
    } = command
        .output()
        .map_err(|error| format!("cannot run {program}: {error}"))?;
    let stdout = String::from_utf8_lossy(&stdout).into_owned();
    let stderr = String::from_utf8_lossy(&stderr);
    if status.success() {
        if !stderr.trim().is_empty() {
            println!("{}", stderr.trim_end());
        }
        Ok(stdout)
    } else {
        Err(format!("{program} exited with {status}\n{stdout}{stderr}"))
    }
}

/// The step `tools`: gets the registered tools and asks them for their
/// versions.
fn install_tools(root: &Path, facts: &mut Facts) -> Result<(), String> {
    let session = Session::open(root)?;
    // What an earlier run left would look like results of this one.
    let results = root.join(RESULTS);
    if results.exists() {
        fs::remove_dir_all(&results)
            .map_err(|error| format!("cannot remove {}: {error}", results.display()))?;
    }
    let container = session.tools.container();
    pull(&container, &session.tools.platform)?;
    let copy = session.copy("tools")?;
    let kicad = copy.kicad(&["version"])?.trim().to_string();
    facts.push(("kicad".to_string(), kicad.clone()));
    facts.push(("container".to_string(), container));
    if kicad != session.tools.kicad {
        return Err(format!(
            "the container holds KiCad {kicad}, not {}",
            session.tools.kicad
        ));
    }

    let environment = root.join(WORK).join("python");
    let python = format!("python{}", session.tools.python);
    println!("$ {python} -m venv {}", environment.display());
    output_of(
        Command::new(&python)
            .args(["-m", "venv", "--clear"])
            .arg(&environment),
    )?;
    println!("$ python -m pip install --requirement {LOCK}");
    output_of(
        Command::new(session.python())
            .args([
                "-m",
                "pip",
                "install",
                "--quiet",
                "--disable-pip-version-check",
                "--no-deps",
                "--only-binary",
                ":all:",
                "--require-hashes",
                "--requirement",
            ])
            .arg(root.join(LOCK)),
    )?;
    let build123d = output_of(Command::new(session.python()).args([
        "-I",
        "-c",
        "from importlib.metadata import version; print(version('build123d'))",
    ]))?;
    facts.push(("build123d".to_string(), build123d.trim().to_string()));
    if build123d.trim() != session.tools.build123d {
        return Err(format!(
            "the environment holds build123d {}, not {}",
            build123d.trim(),
            session.tools.build123d
        ));
    }
    Ok(())
}

/// Gets the container image `container`.
fn pull(container: &str, platform: &str) -> Result<(), String> {
    let mut problem = String::new();
    for attempt in 1..=PULLS {
        println!("$ docker pull --platform {platform} {container}");
        let args = ["pull", "--quiet", "--platform", platform, container];
        match output_of(Command::new("docker").args(args)) {
            Ok(_) => return Ok(()),
            Err(error) => problem = error,
        }
        if attempt < PULLS {
            println!("{problem}");
            thread::sleep(Duration::from_secs(10));
        }
    }
    Err(problem)
}

/// The step `rules`: every project passes the electrical and the design rule
/// checks, and passes the latter again after KiCad filled the zones and saved
/// the board.
fn check_rules(root: &Path, facts: &mut Facts) -> Result<(), String> {
    let session = Session::open(root)?;
    let mut problems = Vec::new();
    for project in &session.projects {
        let copy = session.copy("rules")?;
        let (found, exclusions) = rule_problems(&copy, project)?;
        facts.push((
            project.dir.to_string(),
            format!(
                "{} problems, {exclusions} exclusions with a reason",
                found.len()
            ),
        ));
        problems.extend(
            found
                .into_iter()
                .map(|problem| format!("{}: {problem}", project.dir)),
        );
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems.join("\n"))
    }
}

/// Every problem that the rule checks find in `project`, and the number of
/// exclusions.
fn rule_problems(copy: &Copy, project: &Project) -> Result<(Vec<String>, usize), String> {
    let session = copy.session;
    let version = &session.tools.kicad;
    let settings = project.file("kicad_pro");
    let rules = project.file("kicad_dru");

    let [design_exclusions, electrical_exclusions] = kicad::exclusions(&copy.read(&settings)?)
        .map_err(|problem| format!("{settings}: {problem}"))?;
    let mut problems = Vec::new();
    let rules_text = copy.read(&rules)?;
    if let Some(problem) = kicad::rules_problem(&rules_text) {
        problems.push(format!("{rules}:{problem}"));
    }

    let (electrical, text) = copy.electrical(project)?;
    session.keep(&project.dir, "erc.json", text.as_bytes())?;
    problems.extend(electrical.problems(version));
    if !copy.passes(&["sch", "erc", &project.file("kicad_sch")])? {
        problems.push("the electrical rule check exits with violations".to_string());
    }

    let problems_of = |report: &Report| {
        let mut problems = report.problems(version);
        for problem in report.stale(&design_exclusions) {
            problems.push(format!("{settings}: {problem}"));
        }
        problems
    };
    let (design, text) = copy.design(project, true)?;
    session.keep(&project.dir, "drc.json", text.as_bytes())?;
    let before = problems_of(&design);

    // The same check of the board that KiCad saved. An excluded violation may
    // name other objects in the second report, so only the problems count.
    let (saved, text) = copy.design(project, false)?;
    session.keep(&project.dir, "drc-saved.json", text.as_bytes())?;
    let after = problems_of(&saved);
    if after != before {
        problems.push("the saved board has other violations than before it was saved".to_string());
        for problem in after.iter().filter(|problem| !before.contains(problem)) {
            problems.push(format!("only in the saved board: {problem}"));
        }
    }
    problems.extend(before);
    let board = project.file("kicad_pcb");
    if !copy.passes(&["pcb", "drc", &board, "--schematic-parity"])? {
        problems.push("the design rule check of the saved board exits with violations".to_string());
    }

    // Once more, with one more rule that every footprint breaks.
    copy.write(&rules, kicad::with_canary(&rules_text).as_bytes())?;
    let (with_canary, _) = copy.design(project, false)?;
    if !with_canary.violations.iter().any(Violation::is_canary) {
        problems.push(format!(
            "{rules}: KiCad did not read this file; the custom rules in the board setup show where its error is"
        ));
    }
    Ok((
        problems,
        design_exclusions.len() + electrical_exclusions.len(),
    ))
}

/// A change of the check board.
struct Change {
    name: &'static str,
    /// The extension of the file that changes.
    file: &'static str,
    /// What is replaced, how often it occurs, and by what.
    from: &'static str,
    count: usize,
    to: &'static str,
}

impl Change {
    /// The file `text` with the change.
    fn apply(&self, text: &str) -> Result<String, String> {
        let count = text.matches(self.from).count();
        if count == self.count {
            Ok(text.replace(self.from, self.to))
        } else {
            Err(format!(
                "{}: the check board holds `{}` {count} times, not {}",
                self.name, self.from, self.count
            ))
        }
    }

    /// Makes the change in `copy`.
    fn make(&self, copy: &Copy) -> Result<(), String> {
        let path = CHECK_BOARD.file(self.file);
        let changed = self.apply(&copy.read(&path)?)?;
        copy.write(&path, changed.as_bytes())
    }
}

/// A change that the design rule check must find.
struct NegativeCase {
    change: Change,
    /// The kind of the violation, and a part of the problem that names it.
    kind: &'static str,
    problem: &'static str,
}

impl NegativeCase {
    fn is_found(&self, report: &Report, problems: &[String]) -> bool {
        report
            .violations
            .iter()
            .any(|violation| violation.kind == self.kind)
            && problems.iter().any(|found| found.contains(self.problem))
    }
}

/// The negative cases of the design rule check. Each leaves the rest of the
/// board as it is.
const NEGATIVE_CASES: [NegativeCase; 4] = [
    NegativeCase {
        change: Change {
            name: "a broken track",
            file: "kicad_pcb",
            from: "(end 111.175 106)",
            count: 1,
            to: "(end 109.5 106)",
        },
        kind: "unconnected_items",
        problem: "unconnected_items: ",
    },
    NegativeCase {
        change: Change {
            name: "two vias too close to each other",
            file: "kicad_pcb",
            from: " 109 103)",
            count: 2,
            to: " 108.2 103)",
        },
        kind: "clearance",
        problem: "clearance: ",
    },
    NegativeCase {
        change: Change {
            name: "an exclusion without a reason",
            file: "kicad_pro",
            from: "\"test point: the via is probed from the back of the board\"",
            count: 1,
            to: "\"\"",
        },
        kind: "via_dangling",
        problem: "excluded without a reason: via_dangling: ",
    },
    NegativeCase {
        change: Change {
            name: "a track that breaks a rule on its way between two pads",
            file: "kicad_pcb",
            from: "(width 0.3)",
            count: 2,
            to: "(width 0.25)",
        },
        kind: "track_width",
        problem: "(rule 'signal from J1 to R1' min width 0.3000 mm; actual 0.2500 mm)",
    },
];

/// The negative case of the STEP export.
const MISSING_MODEL: Change = Change {
    name: "a footprint whose 3D model is missing",
    file: "kicad_pcb",
    from: "R_0603_1608Metric.step",
    count: 1,
    to: "missing.step",
};

/// The step `negative-cases`: the design rule check finds what each of
/// [`NEGATIVE_CASES`] breaks.
fn check_negative_cases(root: &Path, facts: &mut Facts) -> Result<(), String> {
    let session = Session::open(root)?;
    let mut missed = Vec::new();
    for case in &NEGATIVE_CASES {
        let name = case.change.name;
        let copy = session.copy("negative-case")?;
        case.change.make(&copy)?;
        let (report, _) = copy.design(&CHECK_BOARD, true)?;
        let problems = report.problems(&session.tools.kicad);
        println!("{name}:\n  {}", problems.join("\n  "));
        facts.push((name.to_string(), problems.join("; ")));
        if !case.is_found(&report, &problems) {
            missed.push(format!("{name}: KiCad did not report `{}`", case.problem));
        }
    }
    if missed.is_empty() {
        Ok(())
    } else {
        Err(missed.join("\n"))
    }
}

/// The step `exports`: two exports of the manufacturing files of a project are
/// the same. The first one stays among the results, and so does the second when
/// they differ.
fn check_exports(root: &Path, facts: &mut Facts) -> Result<(), String> {
    let session = Session::open(root)?;
    let mut problems = Vec::new();
    for project in &session.projects {
        let copy = session.copy("exports")?;
        copy.design(project, true)?;
        let first = export(&copy, project, "export-1")?;
        let second = export(&copy, project, "export-2")?;
        for (name, content) in &first {
            session.keep(&project.dir, &format!("export/{name}"), content)?;
        }
        facts.push((project.dir.to_string(), format!("{} files", first.len())));
        let differences = exports::differences(&first, &second)?;
        if !differences.is_empty() {
            for (name, content) in &second {
                session.keep(&project.dir, &format!("export-2/{name}"), content)?;
            }
        }
        problems.extend(
            differences
                .into_iter()
                .map(|problem| format!("{}: {problem}", project.dir)),
        );
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems.join("\n"))
    }
}

/// Writes the manufacturing files of `project` into the new directory `name`
/// of the copy and reads them.
fn export(copy: &Copy, project: &Project, name: &str) -> Result<Files, String> {
    copy.make_dir(name)?;
    let board = project.file("kicad_pcb");
    let schematic = project.file("kicad_sch");
    let layers = kicad::layers(&copy.read(&board)?, &LAYERS)
        .map_err(|problem| format!("{board}: {problem}"))?;
    let dir = format!("{name}/");
    let bill = format!("{name}/{}-bom.csv", project.name);
    let positions = format!("{name}/{}-pos.csv", project.name);
    copy.kicad(&[
        "pcb",
        "export",
        "gerbers",
        "--no-protel-ext",
        "--layers",
        &layers.join(","),
        "--output",
        &dir,
        &board,
    ])?;
    copy.kicad(&[
        "pcb",
        "export",
        "drill",
        "--format",
        "excellon",
        "--excellon-min-header",
        "--excellon-separate-th",
        "--output",
        &dir,
        &board,
    ])?;
    copy.kicad(&[
        "pcb", "export", "pos", "--format", "csv", "--units", "mm", "--output", &positions, &board,
    ])?;
    copy.kicad(&[
        "sch",
        "export",
        "bom",
        "--fields",
        COLUMNS,
        "--group-by",
        GROUPS,
        "--output",
        &bill,
        &schematic,
    ])?;

    let files = read_files(copy, name)?;
    let count = |extension: &str| {
        files
            .keys()
            .filter(|file| file.ends_with(extension))
            .count()
    };
    let expected = [
        (".gbr", layers.len()),
        (".gbrjob", 1),
        (".drl", 2),
        ("-pos.csv", 1),
        ("-bom.csv", 1),
    ];
    for (extension, least) in expected {
        if count(extension) < least {
            return Err(format!(
                "the export of {} has {} files `*{extension}`, fewer than {least}",
                project.dir,
                count(extension)
            ));
        }
    }
    Ok(files)
}

/// Reads the files in the directory `name` of the copy, none of which may be
/// empty.
fn read_files(copy: &Copy, name: &str) -> Result<Files, String> {
    let mut files = Files::new();
    let dir = copy.dir.join(name);
    for entry in fs::read_dir(&dir).map_err(|error| format!("cannot list {name}: {error}"))? {
        let path = entry
            .map_err(|error| format!("cannot list {name}: {error}"))?
            .path();
        let content =
            fs::read(&path).map_err(|error| format!("cannot read {}: {error}", path.display()))?;
        if content.is_empty() {
            return Err(format!("{} is empty", path.display()));
        }
        let file = path.file_name().unwrap_or_default().to_string_lossy();
        files.insert(file.into_owned(), content);
    }
    Ok(files)
}

/// Exports the board of `project` as the STEP file `name` in the copy. KiCad
/// leaves out a 3D model that it does not find and exits with status 0, so the
/// problem is read from what it prints. It says nothing about a footprint that
/// names no 3D model.
fn export_model(copy: &Copy, project: &Project, name: &str) -> Result<Option<String>, String> {
    let board = project.file("kicad_pcb");
    let output = copy.kicad(&["pcb", "export", "step", "--output", name, &board])?;
    Ok(output
        .contains("Could not add 3D model")
        .then(|| format!("a footprint names a 3D model that is missing:\n{output}")))
}

/// The step `board-models`: two STEP exports of a board describe the same
/// shape, and the export of a board that names a missing 3D model is refused.
/// The first export stays among the results.
fn check_board_models(root: &Path, facts: &mut Facts) -> Result<(), String> {
    let session = Session::open(root)?;
    let mut problems = Vec::new();
    for project in &session.projects {
        let copy = session.copy("board-models")?;
        copy.design(project, true)?;
        let models = ["model-1.step", "model-2.step"];
        for model in models {
            if let Some(problem) = export_model(&copy, project, model)? {
                return Err(format!("{}: {problem}", project.dir));
            }
        }
        let output = output_of(
            Command::new(session.python())
                .arg("-I")
                .arg(root.join(MEASURE))
                .args(models)
                .current_dir(&copy.dir),
        )?;
        let [first, second] = Geometry::pair(&output)?;
        let content = fs::read(copy.dir.join(models[0]))
            .map_err(|error| format!("cannot read {}: {error}", models[0]))?;
        session.keep(&project.dir, &format!("{}.step", project.name), &content)?;
        facts.push((
            project.dir.to_string(),
            format!(
                "{} solids, {:.3} mm³, {}",
                first.solids,
                first.volume,
                first.size()
            ),
        ));
        if let Some(problem) = exports::geometry_problem(&first, &second) {
            problems.push(format!("{}: the STEP file {problem}", project.dir));
        }
    }

    let copy = session.copy("negative-case")?;
    MISSING_MODEL.make(&copy)?;
    match export_model(&copy, &CHECK_BOARD, "model.step")? {
        Some(problem) => facts.push((MISSING_MODEL.name.to_string(), problem)),
        None => problems.push(format!("{}: was not found", MISSING_MODEL.name)),
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems.join("\n"))
    }
}

/// The step `part-models`: two exports of the check block as STEP and STL are
/// the same byte for byte, and two of a block of random size are not. The
/// first export stays among the results, and with it the second one when they
/// differ.
fn check_part_models(root: &Path, facts: &mut Facts) -> Result<(), String> {
    let session = Session::open(root)?;
    let copy = session.copy("part-models")?;
    let expected = ["block.step", "block.stl"];
    let model = |name: &str, options: &[&str]| -> Result<Files, String> {
        copy.make_dir(name)?;
        println!(
            "$ python {BLOCK} {}",
            [&[name][..], options].concat().join(" ")
        );
        output_of(
            Command::new(session.python())
                .arg("-I")
                .arg(root.join(BLOCK))
                .arg(name)
                .args(options)
                .current_dir(&copy.dir),
        )?;
        let files = read_files(&copy, name)?;
        if files.keys().eq(expected) {
            Ok(files)
        } else {
            let names: Vec<&String> = files.keys().collect();
            Err(format!("{BLOCK} wrote {names:?} and not {expected:?}"))
        }
    };

    let first = model("block-1", &[])?;
    let second = model("block-2", &[])?;
    let dir = crate::repo::parent(BLOCK);
    for (name, content) in &first {
        session.keep(dir, name, content)?;
    }
    let mut problems = exports::differences(&first, &second)?;
    if !problems.is_empty() {
        for (name, content) in &second {
            session.keep(dir, &format!("block-2/{name}"), content)?;
        }
    }

    let random = ["--random-size"];
    let found = exports::differences(&model("random-1", &random)?, &model("random-2", &random)?)?;
    println!("a block of random size:\n  {}", found.join("\n  "));
    facts.push(("a block of random size".to_string(), found.join("; ")));
    for name in expected {
        if !found.contains(&format!("{name}: differs between two exports")) {
            problems.push(format!(
                "a block of random size: {name} does not differ between two exports"
            ));
        }
    }
    facts.push(("block".to_string(), format!("{} files", first.len())));
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems.join("\n"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repo;

    fn tree() -> Tree {
        Tree::load(&repo::root()).expect("the repository is a Git working copy")
    }

    #[test]
    fn the_check_board_is_a_project_of_this_repository() {
        assert!(
            projects(&tree())
                .expect("every project is complete")
                .contains(&CHECK_BOARD)
        );
    }

    #[test]
    fn every_negative_case_changes_the_check_board() {
        let tree = tree();
        let changes = NEGATIVE_CASES.iter().map(|case| &case.change);
        for change in changes.chain([&MISSING_MODEL]) {
            let path = CHECK_BOARD.file(change.file);
            let text = tree.text(&path).expect("the file is tracked");
            let changed = change.apply(text).expect("the case fits the check board");
            assert_ne!(changed, text, "{}", change.name);
        }
    }

    #[test]
    fn a_case_that_no_longer_fits_the_check_board_fails() {
        assert!(NEGATIVE_CASES[0].change.apply("(end 1 2)").is_err());
    }

    #[test]
    fn a_case_is_found_only_by_its_own_violation() {
        let case = &NEGATIVE_CASES[3];
        let report = |description: &str| {
            Report::design(&format!(
                r#"{{
                    "ignored_checks": [],
                    "included_severities": ["error", "warning", "exclusion"],
                    "kicad_version": "10.0.9",
                    "schematic_parity": [],
                    "unconnected_items": [],
                    "violations": [{{ "description": "{description}", "items": [], "type": "track_width" }}]
                }}"#
            ))
            .expect("the report is valid")
        };
        let found = |description: &str| {
            let report = report(description);
            case.is_found(&report, &report.problems("10.0.9"))
        };
        assert!(found(
            "Track width (rule 'signal from J1 to R1' min width 0.3000 mm; actual 0.2500 mm)"
        ));
        assert!(!found(
            "Track width (board setup constraints min width 0.3000 mm; actual 0.2500 mm)"
        ));
    }

    #[test]
    fn a_project_without_a_file_or_a_board_without_a_project_fails() {
        let complete = [
            ("electrical/a/a.kicad_pro", ""),
            ("electrical/a/a.kicad_sch", ""),
            ("electrical/a/a.kicad_pcb", ""),
            ("electrical/a/a.kicad_dru", ""),
        ];
        let found = projects(&Tree::from_files(&complete)).expect("the project is complete");
        assert_eq!(found, [Project::fixed("electrical/a", "a")]);
        for missing in 0..complete.len() {
            let mut files = complete.to_vec();
            files.remove(missing);
            let problem = projects(&Tree::from_files(&files)).expect_err("a file is missing");
            let expected = if missing == 0 {
                "is the board of no project"
            } else {
                complete[missing].0
            };
            assert!(problem.contains(expected), "{problem}");
        }
    }

    #[test]
    fn a_schematic_is_a_sheet_of_a_project() {
        let project = [
            ("electrical/a/a.kicad_pro", ""),
            ("electrical/a/a.kicad_sch", ""),
            ("electrical/a/a.kicad_pcb", ""),
            ("electrical/a/a.kicad_dru", ""),
        ];
        let with = |sheet| projects(&Tree::from_files(&[&project[..], &[(sheet, "")]].concat()));
        assert!(with("electrical/a/usb.kicad_sch").is_ok());
        assert!(with("electrical/a/sheets/usb.kicad_sch").is_ok());
        let problem = with("electrical/ab/usb.kicad_sch").expect_err("no project is there");
        assert!(
            problem.contains("is a schematic of no project"),
            "{problem}"
        );
    }
}
