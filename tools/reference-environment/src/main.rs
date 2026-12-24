//! `kyto-reference-environment` checks an image, the stored packages or the
//! boot partition of a disk of the reference environment. Its exit status is 0
//! when everything is as registered, 1 when something is not, and 2 for a
//! usage error or when it could not read what it was to check.

use std::io::{self, Write as _};
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Arg, ArgAction, ArgMatches, Command, value_parser};
use kyto_reference_environment::{
    Configuration, Manifest, Moment, check_disk, check_image, check_packages,
};

fn main() -> ExitCode {
    let matches = match command().try_get_matches() {
        Ok(matches) => matches,
        Err(error) => {
            let _ = error.print();
            return ExitCode::from(if error.use_stderr() { 2 } else { 0 });
        }
    };
    let manifest = match Manifest::registered() {
        Ok(manifest) => manifest,
        Err(error) => {
            let _ = writeln!(io::stderr(), "manifest.toml: {error}");
            return ExitCode::from(2);
        }
    };
    match check(&manifest, &matches) {
        Ok(problems) if problems.is_empty() => {
            let _ = writeln!(
                io::stdout(),
                "as registered: reference environment {}",
                manifest.version
            );
            ExitCode::SUCCESS
        }
        Ok(problems) => {
            for problem in &problems {
                let _ = writeln!(io::stderr(), "{problem}");
            }
            let _ = writeln!(io::stderr(), "refused; problems: {}", problems.len());
            ExitCode::from(1)
        }
        Err(error) => {
            let _ = writeln!(io::stderr(), "cannot check: {error}");
            ExitCode::from(2)
        }
    }
}

/// The command line.
fn command() -> Command {
    let path = |name: &'static str, help: &'static str| {
        Arg::new(name)
            .value_name(name)
            .help(help)
            .required(true)
            .value_parser(value_parser!(PathBuf))
    };
    Command::new("kyto-reference-environment")
        .about("Checks the disks that carry the reference environment of measurements")
        .subcommand_required(true)
        .subcommand(
            Command::new("image")
                .about("Checks the downloaded image, still compressed")
                .arg(path("FILE", "The image")),
        )
        .subcommand(
            Command::new("packages")
                .about("Checks the stored packages")
                .arg(path("DIRECTORY", "The directory that holds them")),
        )
        .subcommand(
            Command::new("disk")
                .about("Checks the boot partition of a disk")
                .arg(
                    Arg::new("configuration")
                        .long("configuration")
                        .value_name("NAME")
                        .help("What the disk is for")
                        .required(true)
                        .value_parser(Configuration::ALL.map(Configuration::name)),
                )
                .arg(
                    Arg::new("started")
                        .long("started")
                        .help("The disk has started a board since its files were copied")
                        .action(ArgAction::SetTrue),
                )
                .arg(path("BOOT", "Where the boot partition is mounted")),
        )
}

/// Runs the check that the command line names.
fn check(manifest: &Manifest, matches: &ArgMatches) -> io::Result<Vec<String>> {
    let path = |matches: &ArgMatches, name: &str| {
        matches
            .get_one::<PathBuf>(name)
            .cloned()
            .unwrap_or_default()
    };
    match matches.subcommand() {
        Some(("image", matches)) => check_image(manifest, &path(matches, "FILE")),
        Some(("packages", matches)) => check_packages(manifest, &path(matches, "DIRECTORY")),
        Some(("disk", matches)) => {
            let name = matches.get_one::<String>("configuration");
            let configuration = Configuration::ALL
                .into_iter()
                .find(|configuration| name.is_some_and(|name| name == configuration.name()))
                .ok_or_else(|| io::Error::other("no such configuration"))?;
            let moment = if matches.get_flag("started") {
                Moment::AfterAStart
            } else {
                Moment::BeforeFirstStart
            };
            check_disk(manifest, configuration, moment, &path(matches, "BOOT"))
        }
        _ => Err(io::Error::other("no such check")),
    }
}
