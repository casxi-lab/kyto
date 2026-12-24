//! The checks on made-up images, packages and disks: a disk with the
//! registered files passes, and one with a wrong digest, without the mask of
//! the EEPROM update, with a setting that its board must not have, with a
//! placeholder left or with a file too many is refused.
//!
//! The files of the image and the packages are not in kyto, so the tests put
//! short texts in their place and those texts' digests in the manifest.

use std::fs;
use std::path::{Path, PathBuf};

use kyto_reference_environment::{
    CONFIGURATIONS, Manifest, Moment, check_disk, check_image, check_packages, digest, disk_file,
};

const PASSWORD_HASH: &str =
    "$6$examplesalt$0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ./";
const SSH_PUBLIC_KEY: &str = "ssh-ed25519 AAAAexamplekey operator@example.org";

/// An empty scratch directory of the test `name`.
fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("disk")
        .join(name);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// Writes a file and the directories above it.
fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

/// The registered text of `user-data` with its placeholders filled in.
fn filled_in() -> String {
    disk_file("user-data")
        .unwrap()
        .replace("@USER_NAME@", "operator")
        .replace("@PASSWORD_HASH@", PASSWORD_HASH)
        .replace("@SSH_PUBLIC_KEY@", SSH_PUBLIC_KEY)
}

/// The registered command line as the first start leaves it.
fn started_command_line() -> String {
    disk_file("cmdline.txt")
        .unwrap()
        .replace("2cbb566d", "0a1b2c3d")
        .replace(" resize", "")
}

/// A disk that passes the check, and the manifest that it is checked with.
fn disk(name: &str, configuration: &str) -> (Manifest, PathBuf) {
    let boot = scratch(name);
    let mut manifest = Manifest::registered().unwrap();
    for file in &mut manifest.image_file {
        let path = boot.join(&file.file);
        write(&path, &format!("made-up {}", file.file));
        file.sha256 = digest(&path).unwrap();
    }
    for package in &mut manifest.package {
        let path = boot
            .join("reference-environment/packages")
            .join(&package.file);
        write(&path, &format!("made-up {}", package.file));
        package.sha256 = digest(&path).unwrap();
    }
    for file in &manifest.disk_file {
        let on_disk = file
            .configurations
            .as_ref()
            .is_none_or(|names| names.iter().any(|name| name == configuration));
        if on_disk {
            write(&boot.join(&file.target), disk_file(&file.source).unwrap());
        }
    }
    write(&boot.join("user-data"), &filled_in());
    (manifest, boot)
}

/// What the check before the first start finds.
fn found(manifest: &Manifest, configuration: &str, boot: &Path) -> Vec<String> {
    check_disk(manifest, configuration, Moment::BeforeFirstStart, boot).unwrap()
}

/// Replaces a text that a file of the disk has.
fn change(boot: &Path, file: &str, from: &str, to: &str) {
    let path = boot.join(file);
    let text = fs::read_to_string(&path).unwrap();
    assert!(text.contains(from), "{file} has {from}");
    fs::write(&path, text.replace(from, to)).unwrap();
}

#[test]
fn an_image_with_another_digest_is_refused() {
    let mut manifest = Manifest::registered().unwrap();
    let image = scratch("image").join(&manifest.image.file);
    write(&image, "not the image");
    let problems = check_image(&manifest, &image).unwrap();
    assert_eq!(problems.len(), 1);
    assert!(problems[0].contains(&manifest.image.sha256), "{problems:?}");

    manifest.image.sha256 = digest(&image).unwrap();
    assert!(check_image(&manifest, &image).unwrap().is_empty());
}

#[test]
fn a_disk_of_each_configuration_passes() {
    for configuration in CONFIGURATIONS {
        let (manifest, boot) = disk(&format!("passes-{configuration}"), configuration);
        // macOS leaves these on every disk that it mounts.
        write(&boot.join(".fseventsd/fseventsd-uuid"), "");
        write(&boot.join("._config.txt"), "");
        assert_eq!(
            found(&manifest, configuration, &boot),
            Vec::<String>::new(),
            "{configuration}"
        );
    }
}

#[test]
fn a_disk_that_does_not_mask_the_eeprom_update_is_refused() {
    let (manifest, boot) = disk("mask", "cm5");
    change(
        &boot,
        "cmdline.txt",
        " systemd.mask=rpi-eeprom-update.service",
        "",
    );
    let missing = "cmdline.txt: `systemd.mask=rpi-eeprom-update.service` is missing";
    assert_eq!(found(&manifest, "cm5", &boot), [missing]);

    write(
        &boot.join("cmdline.txt"),
        &started_command_line().replace(" systemd.mask=rpi-eeprom-update.service", ""),
    );
    let problems = check_disk(&manifest, "cm5", Moment::AfterAStart, &boot).unwrap();
    assert_eq!(problems, [missing]);
}

#[test]
fn a_card_of_a_raspberry_pi_5_that_switches_the_sd_controller_off_is_refused() {
    let (manifest, boot) = disk("sd-off", "pi5");
    let path = boot.join("config.txt");
    let text = fs::read_to_string(&path).unwrap();
    fs::write(&path, format!("{text}dtparam=sd=off\n")).unwrap();
    assert_eq!(
        found(&manifest, "pi5", &boot),
        ["config.txt: `dtparam=sd=off` does not belong there"]
    );
}

#[test]
fn a_disk_with_the_other_configuration_is_refused() {
    let (manifest, boot) = disk("other", "cm5-write-test");
    assert_eq!(
        found(&manifest, "cm5", &boot),
        [
            "config.txt: `dtparam=sd=off` is missing",
            "config.txt: `dtparam=sd_cqe=0` does not belong there",
            "config.txt: `dtparam=sd_poll_once` does not belong there",
        ]
    );
}

#[test]
fn a_placeholder_left_in_is_named() {
    let (manifest, boot) = disk("placeholder", "cm5");
    write(&boot.join("user-data"), disk_file("user-data").unwrap());
    let problems = found(&manifest, "cm5", &boot);
    assert_eq!(problems.len(), 3, "{problems:?}");
    for (problem, name) in problems
        .iter()
        .zip(["USER_NAME", "PASSWORD_HASH", "SSH_PUBLIC_KEY"])
    {
        assert!(
            problem.ends_with(&format!("the placeholder {name} is not filled in")),
            "{problem}"
        );
    }
}

#[test]
fn no_problem_shows_what_was_filled_in() {
    for (index, (from, to)) in [
        (PASSWORD_HASH, "a password in clear"),
        ("ssh-ed25519 AAAA", "BEGIN OPENSSH PRIVATE KEY "),
        ("name: \"operator\"", "name: \"Operator One\""),
        ("package_upgrade: false", "package_upgrade: true"),
        ("lock_passwd: false", "lock-passwd: false"),
    ]
    .into_iter()
    .enumerate()
    {
        let (manifest, boot) = disk(&format!("shows-{index}"), "cm5");
        change(&boot, "user-data", from, to);
        let problems = found(&manifest, "cm5", &boot);
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(problems[0].starts_with("user-data: line "), "{problems:?}");
        for value in [to, "operator", "examplesalt", "examplekey"] {
            assert!(!problems[0].contains(value), "{problems:?}");
        }
    }
}

#[test]
fn a_file_that_nothing_registers_is_refused() {
    for (index, name) in [
        "pieeprom.upd",
        "recovery.bin",
        "firstrun.sh",
        "autoboot.txt",
        "reference-environment/more.sh",
    ]
    .into_iter()
    .enumerate()
    {
        let (manifest, boot) = disk(&format!("more-{index}"), "pi5");
        write(&boot.join(name), "");
        let problems = found(&manifest, "pi5", &boot);
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(
            problems[0].starts_with(&format!("{name}: ")),
            "{problems:?}"
        );
    }
}

#[test]
fn a_missing_or_changed_file_is_refused() {
    for (index, name) in [
        "kernel_2712.img",
        "meta-data",
        "cmdline.txt",
        "reference-environment/load.sh",
        "reference-environment/packages.sha256",
    ]
    .into_iter()
    .enumerate()
    {
        let (manifest, boot) = disk(&format!("missing-{index}"), "cm5");
        fs::write(boot.join(name), "changed").unwrap();
        let problems = found(&manifest, "cm5", &boot);
        assert!(!problems.is_empty(), "{name}");
        assert!(
            problems.iter().all(|problem| problem.starts_with(name)),
            "{problems:?}"
        );
        fs::remove_file(boot.join(name)).unwrap();
        assert_eq!(found(&manifest, "cm5", &boot), [format!("{name}: missing")]);
    }
}

#[test]
fn the_order_of_the_settings_counts() {
    let (manifest, boot) = disk("order", "cm5");
    // A setting before the section filter applies to every board; after it, to
    // one kind of board only.
    change(
        &boot,
        "config.txt",
        "\n[pi5]\ndtoverlay=nospi10\n",
        "\ndtoverlay=nospi10\n[pi5]\n",
    );
    assert_eq!(
        found(&manifest, "cm5", &boot),
        ["config.txt: differs from the registered file in order, comments or line ends"]
    );
}

#[test]
fn packages_are_complete_and_no_more() {
    let (manifest, boot) = disk("packages", "cm5");
    let directory = boot.join("reference-environment/packages");
    let first = &manifest.package[0].file;
    fs::remove_file(directory.join(first)).unwrap();
    fs::write(directory.join(&manifest.package[1].file), "changed").unwrap();
    fs::write(directory.join("more_1_arm64.deb"), "").unwrap();
    let problems = check_packages(&manifest, &directory).unwrap();
    assert_eq!(problems.len(), 3, "{problems:?}");
    assert_eq!(problems[0], format!("{first}: missing"));
    assert!(problems[1].starts_with(&format!("{}: its SHA-256 is ", manifest.package[1].file)));
    assert_eq!(
        problems[2],
        "more_1_arm64.deb: not a package of the environment"
    );
    assert_eq!(found(&manifest, "cm5", &boot), problems);

    fs::remove_dir_all(&directory).unwrap();
    assert_eq!(
        found(&manifest, "cm5", &boot),
        ["reference-environment/packages: missing"]
    );
}

#[test]
fn a_start_may_change_two_words_of_the_command_line() {
    let (manifest, boot) = disk("started", "cm5");
    let check = |moment| check_disk(&manifest, "cm5", moment, &boot).unwrap();
    // A disk that has not started a board still has the word `resize`.
    assert_eq!(
        check(Moment::AfterAStart),
        ["cmdline.txt: `resize` does not belong there"]
    );

    write(&boot.join("cmdline.txt"), &started_command_line());
    assert!(check(Moment::AfterAStart).is_empty());
    let problems = check(Moment::BeforeFirstStart);
    assert!(problems.contains(&"cmdline.txt: `resize` is missing".to_string()));

    for (from, to) in [
        ("0a1b2c3d-02", "0a1b2c3d-01"),
        ("rootwait", "rootwait init=/bin/sh"),
        ("console=tty1", "console=tty1\n"),
    ] {
        write(
            &boot.join("cmdline.txt"),
            &started_command_line().replace(from, to),
        );
        assert!(!check(Moment::AfterAStart).is_empty(), "{to}");
    }
}

#[test]
fn a_directory_that_cannot_be_read_is_an_error() {
    let manifest = Manifest::registered().unwrap();
    let absent = scratch("absent").join("absent");
    assert!(check_disk(&manifest, "cm5", Moment::BeforeFirstStart, &absent).is_err());
    assert!(check_packages(&manifest, &absent).is_err());
}
