//! Repository tasks for kyto, run from the repository root as
//! `cargo xtask <command>`.

mod check;
mod commits;
mod crates;
mod design;
mod design_tools;
mod docs;
mod elf;
mod exports;
mod fields;
mod files;
mod firmware;
mod kicad;
mod receipt;
mod repo;
mod sexpr;
mod traces;
mod uf2;
mod workflows;

use std::path::PathBuf;
use std::process::ExitCode;

/// A command of `cargo xtask`.
struct Command {
    name: &'static str,
    about: &'static str,
}

/// Every command that `cargo xtask` provides.
const COMMANDS: &[Command] = &[
    Command {
        name: "check",
        about: "Run the format, Clippy, test, documentation, file, design tool version, commit message and workflow checks and the checks and builds of the firmware; with --receipt <path>, also write a JSON receipt of the run",
    },
    Command {
        name: "design",
        about: "Run KiCad and build123d on the design files, in the versions of xtask/design-tools.toml: rule checks, their negative cases and repeated exports, also of a model that only tries the export; needs Docker; with --receipt <path>, also write a JSON receipt of the run",
    },
    Command {
        name: "help",
        about: "List the commands",
    },
];

fn print_help() {
    println!("Usage: cargo xtask <command>\n\nCommands:");
    for command in COMMANDS {
        println!("  {:<8} {}", command.name, command.about);
    }
}

/// Runs the steps of the command `name`.
fn run(name: &str, receipt: Option<&str>) -> ExitCode {
    let steps = match name {
        "design" => design::steps(),
        _ => check::steps(),
    };
    check::run(name, &steps, repo::root(), receipt.map(PathBuf::from))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        ["check"] => run("check", None),
        ["check", "--receipt", path] => run("check", Some(path)),
        ["design"] => run("design", None),
        ["design", "--receipt", path] => run("design", Some(path)),
        [] | ["help"] => {
            print_help();
            ExitCode::SUCCESS
        }
        _ => {
            eprintln!("unknown command: cargo xtask {}\n", args.join(" "));
            print_help();
            ExitCode::from(2)
        }
    }
}
