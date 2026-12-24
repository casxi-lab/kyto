//! The scripts that run on a board: `bash` can read them, they name the
//! environment and the kernel of the manifest, and they have no command that
//! writes the eMMC, the bootloader's EEPROM or one-time-programmable memory.
//! The tests read the scripts; they do not run them.

// The test runs `bash -n`, which reads a script without running it.
#![allow(clippy::disallowed_types)]

use std::path::Path;
use std::process::Command;

use kyto_reference_environment::{Manifest, disk_file};

const SCRIPTS: [&str; 2] = ["install.sh", "load.sh"];

/// What a command that writes such a memory, or any disk, would contain.
const WRITES: [&str; 21] = [
    "mmc",
    "nvme",
    "flashrom",
    "rpi-eeprom-config",
    "rpi-eeprom-ab",
    "rpi-update",
    "raspi-config",
    "vcmailbox",
    "otp",
    "pieeprom.bin",
    "bootloader_update",
    "mkfs",
    "wipefs",
    "blkdiscard",
    "fstrim",
    "sfdisk",
    "parted",
    "of=",
    "write",
    "trim",
    "allow_mounted",
];

/// The lines of a script without its comments.
fn code(script: &str) -> Vec<&'static str> {
    disk_file(script)
        .unwrap()
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .collect()
}

#[test]
fn bash_reads_every_script() {
    for script in SCRIPTS {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("disk")
            .join(script);
        let output = Command::new("bash").arg("-n").arg(&path).output().unwrap();
        assert!(
            output.status.success() && output.stderr.is_empty(),
            "{script}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
fn no_script_writes_the_emmc_the_eeprom_or_otp_memory() {
    for script in SCRIPTS {
        for line in code(script) {
            let lower = line.to_lowercase();
            for write in WRITES {
                assert!(!lower.contains(write), "{script}: `{write}` in `{line}`");
            }
        }
    }
}

#[test]
fn the_disk_load_only_reads() {
    let code = code("load.sh");
    let fio: Vec<&&str> = code
        .iter()
        .filter(|line| line.starts_with("fio "))
        .collect();
    let [fio] = fio.as_slice() else {
        panic!("{} lines run fio", fio.len());
    };
    assert!(fio.contains(" --readonly ") && fio.contains(" --rw=read "));
    assert!(code.iter().any(|line| line.contains("*/usb*/*")));
}

#[test]
fn the_scripts_name_the_environment_of_the_manifest() {
    let manifest = Manifest::registered().unwrap();
    for script in SCRIPTS {
        let line = format!("environment={}", manifest.version);
        assert!(code(script).contains(&line.as_str()), "{script}");
    }
    let line = format!("kernel={}", manifest.image.kernel);
    assert!(code("install.sh").contains(&line.as_str()));
}

#[test]
fn the_installation_checks_the_mask_before_it_changes_anything() {
    let code = code("install.sh");
    let position = |part: &str| {
        code.iter()
            .position(|line| line.contains(part))
            .unwrap_or_else(|| panic!("{part} is missing"))
    };
    let mask = position("--property=LoadState --value \"$service\") == masked");
    let digests = position("sha256sum --check --strict");
    let before = position("record before");
    let install = position("dpkg --install");
    let after = position("record after");
    assert!(mask < digests && digests < before && before < install && install < after);
    assert!(code.contains(&"service=rpi-eeprom-update.service"));
}
