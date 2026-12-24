//! The files of the reference environment that kyto holds: they have the
//! digests of the manifest, the list of packages on a disk is the manifest's,
//! and the three configurations differ from the image and from each other in
//! the settings listed here and in nothing else.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use kyto_reference_environment::{Configuration, DISK_FILES, Manifest, digest, disk_file};

/// The settings of the image's own `config.txt`, without its comments.
const IMAGE_SETTINGS: [&str; 17] = [
    "dtparam=audio=on",
    "camera_auto_detect=1",
    "display_auto_detect=1",
    "auto_initramfs=1",
    "dtoverlay=vc4-kms-v3d",
    "max_framebuffers=2",
    "disable_fw_kms_setup=1",
    "arm_64bit=1",
    "disable_overscan=1",
    "arm_boost=1",
    "[cm4]",
    "otg_mode=1",
    "[cm5]",
    "dtoverlay=dwc2,dr_mode=host",
    "[pi5]",
    "dtoverlay=nospi10",
    "[all]",
];

/// What each configuration adds to them.
const ADDED: [(Configuration, &[&str]); 3] = [
    (Configuration::Pi5, &[]),
    (
        Configuration::Cm5,
        &["usb_max_current_enable=1", "dtparam=sd=off"],
    ),
    (
        Configuration::Cm5WriteTest,
        &[
            "usb_max_current_enable=1",
            "dtparam=sd_cqe=0",
            "dtparam=sd_poll_once",
        ],
    ),
];

/// The command line of the image, to which the environment adds one word.
const IMAGE_COMMAND_LINE: &str = "console=serial0,115200 console=tty1 \
    root=PARTUUID=2cbb566d-02 rootfstype=ext4 fsck.repair=yes rootwait resize";

fn manifest() -> Manifest {
    Manifest::registered().unwrap()
}

#[test]
fn the_steps_compare_with_the_digests_of_the_manifest() {
    let steps = include_str!("../README.md");
    let image = manifest().image;
    for text in [
        &image.url,
        &image.file,
        &image.unpacked.sha256,
        &image.system_partition.sha256,
    ] {
        assert!(steps.contains(text), "{text}");
    }
}

#[test]
fn the_image_is_the_chosen_one() {
    let manifest = manifest();
    assert_eq!(manifest.format, 1);
    assert_eq!(
        manifest.image.file,
        "2026-12-22-raspios-trixie-arm64-lite.img.xz"
    );
    assert!(manifest.image.url.ends_with(&manifest.image.file));
    assert_eq!(
        manifest.image.sha256,
        "3b8aa46f9bbac4bbcf38aeda827e2856c610b293deb283e71a9ed07bcaf592dc"
    );
}

#[test]
fn the_files_of_a_disk_have_their_registered_digests() {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("disk");
    let manifest = manifest();
    let mut registered = BTreeSet::new();
    for file in &manifest.disk_file {
        let path = directory.join(&file.source);
        assert_eq!(digest(&path).unwrap(), file.sha256, "{}", file.source);
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            disk_file(&file.source).unwrap()
        );
        registered.insert(file.source.clone());
    }
    let held: BTreeSet<String> = fs::read_dir(&directory)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| name != ".DS_Store")
        .collect();
    assert_eq!(held, registered, "the files of disk/");
    let embedded: BTreeSet<String> = DISK_FILES
        .iter()
        .map(|(name, _)| name.to_string())
        .collect();
    assert_eq!(embedded, registered, "the files in the program");
}

#[test]
fn each_configuration_has_one_config_txt_of_its_own() {
    let manifest = manifest();
    for configuration in Configuration::ALL {
        let sources: Vec<&str> = manifest
            .disk_file
            .iter()
            .filter(|file| file.target == "config.txt" && file.is_on(configuration))
            .map(|file| file.source.as_str())
            .collect();
        assert_eq!(sources, [format!("config-{}.txt", configuration.name())]);
    }
}

#[test]
fn a_configuration_adds_only_its_settings_to_those_of_the_image() {
    for (configuration, added) in ADDED {
        let text = disk_file(&format!("config-{}.txt", configuration.name())).unwrap();
        let settings: Vec<&str> = text
            .lines()
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
            .collect();
        let expected: Vec<&str> = IMAGE_SETTINGS.iter().chain(added).copied().collect();
        assert_eq!(settings, expected, "{}", configuration.name());
    }
}

#[test]
fn the_command_line_adds_the_mask_to_that_of_the_image() {
    assert_eq!(
        disk_file("cmdline.txt").unwrap(),
        format!("{IMAGE_COMMAND_LINE} systemd.mask=rpi-eeprom-update.service\n")
    );
}

#[test]
fn the_list_on_the_disk_is_the_manifest_s() {
    let manifest = manifest();
    let list: String = manifest
        .package
        .iter()
        .map(|package| format!("{}  packages/{}\n", package.sha256, package.file))
        .collect();
    assert_eq!(disk_file("packages.sha256").unwrap(), list);
}

#[test]
fn a_package_s_file_and_address_say_what_it_is() {
    let manifest = manifest();
    let mut names = BTreeSet::new();
    for package in &manifest.package {
        // The name of a file leaves out the epoch of a version.
        let version = package
            .version
            .split_once(':')
            .map_or(package.version.as_str(), |(_, version)| version);
        assert_eq!(
            package.file,
            format!("{}_{version}_{}.deb", package.name, package.architecture)
        );
        assert!(["arm64", "all"].contains(&package.architecture.as_str()));
        assert!(package.url.ends_with(&format!("/{}", package.file)));
        assert_eq!(package.sha256.len(), 64);
        assert!(names.insert(package.name.clone()), "{} twice", package.name);
    }
    for tool in [
        "evtest",
        "fio",
        "i2c-tools",
        "iperf3",
        "libdrm-tests",
        "mmc-utils",
        "stress-ng",
        "trace-cmd",
    ] {
        assert!(names.contains(tool), "{tool}");
    }
}
