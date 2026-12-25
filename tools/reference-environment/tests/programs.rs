//! The programs: the scripts that run on a board and the check program.
//!
//! `bash` can read the scripts, they name the environment and the kernel of
//! the manifest, and none of their words is that of a command that writes the
//! eMMC, the bootloader's EEPROM, one-time-programmable memory or a disk.
//! Looking for words finds a mistake, not every way to write. On Linux
//! `load.sh` also runs with stand-ins for the files and tools of a board, to
//! see how a state ends. The check program is run on files that it refuses,
//! for its exit status and its command line.

// The tests run `bash -n`, which reads a script without running it, `load.sh`
// with stand-ins, and the check program that Cargo built for them.
#![allow(clippy::disallowed_types)]

use std::fs;
use std::path::Path;
use std::process::Command;

use kyto_reference_environment::{DISK_FILES, Manifest, disk_file};

/// Commands that write such a memory or a disk, or can.
const WRITERS: [&str; 24] = [
    "badblocks",
    "blkdiscard",
    "cp",
    "dd",
    "flashrom",
    "fstrim",
    "mkswap",
    "mmc",
    "mount",
    "mv",
    "nvme",
    "parted",
    "raspi-config",
    "rpi-eeprom-ab",
    "rpi-eeprom-config",
    "rpi-eeprom-digest",
    "rpi-eeprom-update",
    "rpi-update",
    "sfdisk",
    "sgdisk",
    "shred",
    "tee",
    "vcmailbox",
    "wipefs",
];

/// Parts of a line that ask a command to write such a memory or a disk.
const WRITES: [&str; 8] = [
    "mkfs",
    "mmcblk",
    "of=",
    "otp",
    "randwrite",
    "rw=write",
    "allow_mounted",
    "bootloader_update",
];

/// What the scripts may ask of `systemctl`.
const SYSTEMCTL: [&str; 3] = ["show", "mask", "poweroff"];

/// The names of the scripts of a disk.
fn scripts() -> Vec<&'static str> {
    let scripts: Vec<&str> = DISK_FILES
        .iter()
        .map(|(name, _)| *name)
        .filter(|name| name.ends_with(".sh"))
        .collect();
    assert_eq!(scripts, ["install.sh", "load.sh"]);
    scripts
}

/// The lines of a script without its comments.
fn code(script: &str) -> Vec<&'static str> {
    disk_file(script)
        .unwrap()
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .collect()
}

/// The words of a line, as the names of commands are written.
fn words(line: &str) -> Vec<&str> {
    line.split(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '_')
        .filter(|word| !word.is_empty())
        .collect()
}

/// What in a line of a script would write such a memory or a disk.
fn writes(line: &str) -> Option<String> {
    // The scripts ask for the state of this service, and mask it.
    let line = line.replace("rpi-eeprom-update.service", "service");
    let words = words(&line);
    if let Some(writer) = WRITERS.iter().find(|writer| words.contains(writer)) {
        return Some((*writer).to_string());
    }
    if let Some(part) = WRITES.iter().find(|part| line.contains(**part)) {
        return Some((*part).to_string());
    }
    for (index, word) in words.iter().enumerate() {
        if *word == "systemctl"
            && !words
                .get(index + 1)
                .is_some_and(|next| SYSTEMCTL.contains(next))
        {
            return Some("systemctl".to_string());
        }
        if *word == "fio" && !line.starts_with("fio --readonly ") {
            return Some("fio".to_string());
        }
    }
    for redirection in line.split('>').skip(1) {
        let target = redirection.trim_start_matches(['|', ' ', '"', '\'']);
        if let Some(device) = target.strip_prefix("/dev/")
            && !device.starts_with("null")
            && !device.starts_with("kmsg")
        {
            return Some(">/dev/".to_string());
        }
    }
    None
}

#[test]
fn bash_reads_every_script() {
    for script in scripts() {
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
    for script in scripts() {
        for line in code(script) {
            assert_eq!(writes(line), None, "{script}: {line}");
        }
    }
}

#[test]
fn the_search_finds_a_command_that_writes() {
    for line in [
        "rpi-eeprom-update -a",
        "systemctl unmask rpi-eeprom-update.service",
        "systemctl start rpi-eeprom-update.service",
        "flashrom -p linux_spi:dev=/dev/spidev10.0 -w image",
        "mmc extcsd write 167 1 /dev/mmcblk0",
        "cat image >\"/dev/$disk\"",
        "cat image > /dev/sda",
        "cat image | tee \"/dev/$disk\"",
        "dd if=image >\"/dev/$disk\"",
        "cp image \"/dev/$disk\"",
        "mkfs.ext4 \"/dev/$disk\"",
        "exec fio --name=usb --rw=rw",
        "fio --name=usb --filename=/dev/sda --rw=read",
        "vcmailbox 0x00038021 12 12",
    ] {
        assert!(writes(line).is_some(), "{line}");
    }
}

#[test]
fn the_disk_load_only_reads() {
    let code = code("load.sh");
    let fio: Vec<&&str> = code
        .iter()
        .filter(|line| words(line).contains(&"fio"))
        .collect();
    let [fio] = fio.as_slice() else {
        panic!("{} lines run fio", fio.len());
    };
    assert!(fio.starts_with("fio --readonly ") && fio.contains(" --rw=read "));
    assert!(code.iter().any(|line| line.contains("*/usb*/*")));
}

#[test]
fn the_scripts_name_the_environment_of_the_manifest() {
    let manifest = Manifest::registered().unwrap();
    for script in scripts() {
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

/// Runs the check program; its exit status and what it reports.
fn check(arguments: &[&str]) -> (i32, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_kyto-reference-environment"))
        .args(arguments)
        .output()
        .unwrap();
    (
        output.status.code().unwrap(),
        String::from_utf8(output.stderr).unwrap(),
    )
}

#[test]
fn the_exit_status_tells_a_refusal_from_an_error() {
    let directory = Path::new(env!("CARGO_TARGET_TMPDIR")).join("programs");
    let _ = fs::remove_dir_all(&directory);
    fs::create_dir_all(&directory).unwrap();
    let boot = directory.to_str().unwrap();
    let image = directory.join("cmdline.txt");
    fs::write(&image, disk_file("cmdline.txt").unwrap()).unwrap();
    let image = image.to_str().unwrap();

    let (status, report) = check(&["image", image]);
    assert_eq!(status, 1, "{report}");
    assert!(report.starts_with("the image: its SHA-256 is "), "{report}");
    let (status, report) = check(&["packages", boot]);
    assert_eq!(status, 1, "{report}");
    assert!(report.contains(".deb: missing\n"), "{report}");

    // The registered command line passes before the first start and not after.
    let line = "cmdline.txt: `resize` does not belong there\n";
    let (status, report) = check(&["disk", "--configuration", "cm5", boot]);
    assert_eq!(status, 1, "{report}");
    assert!(report.contains("config.txt: missing\n"), "{report}");
    assert!(!report.contains("cmdline.txt"), "{report}");
    let (status, report) = check(&["disk", "--started", "--configuration", "cm5", boot]);
    assert_eq!(status, 1, "{report}");
    assert!(report.contains(line), "{report}");

    let absent = directory.join("absent");
    let absent = absent.to_str().unwrap();
    for arguments in [
        &["image", absent][..],
        &["packages", absent],
        &["disk", "--configuration", "cm5", absent],
        &["disk", boot],
        &["disk", "--configuration", "cm4", boot],
        &["disc"],
        &[],
    ] {
        let (status, report) = check(arguments);
        assert_eq!(status, 2, "{arguments:?}: {report}");
        assert!(!report.is_empty(), "{arguments:?}");
    }
    assert_eq!(check(&["--help"]).0, 0);
}

/// `load.sh` with a directory of the test in place of the files of a board and
/// with functions in place of its tools. It needs the bash of a Linux system.
#[cfg(target_os = "linux")]
mod states {
    use std::fs;
    use std::os::unix::process::CommandExt as _;
    use std::path::Path;
    use std::process::Command;

    use kyto_reference_environment::disk_file;

    /// What a run of the script left.
    struct Run {
        status: Option<i32>,
        errors: String,
        log: Vec<String>,
        table: String,
        seconds: f64,
    }

    /// The seconds since the start of this computer.
    fn uptime() -> f64 {
        let text = fs::read_to_string("/proc/uptime").unwrap();
        text.split(' ').next().unwrap().parse().unwrap()
    }

    /// Runs the script in a process group of its own, which a signal of a
    /// stand-in does not leave.
    fn run(name: &str, tools: &str, arguments: &[&str]) -> Run {
        let directory = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("states")
            .join(name);
        let _ = fs::remove_dir_all(&directory);
        for (file, text) in [
            ("class/thermal/thermal_zone0/temp", "51200\n"),
            ("class/drm/card0-HDMI-A-2/status", "connected\n"),
            ("class/drm/card1-HDMI-A-1/status", "connected\n"),
        ] {
            let path = directory.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        let root = directory.to_str().unwrap();
        let mut script = disk_file("load.sh").unwrap().to_string();
        for (from, to) in [
            (
                "set -euo pipefail\n",
                format!("set -euo pipefail\nvcgencmd() {{ echo x=0x0; }}\n{tools}\n"),
            ),
            (
                "[[ $EUID -eq 0 ]] || fail \"it needs root\"\n",
                String::new(),
            ),
            (">/dev/kmsg", format!(">>{root}/kmsg")),
            ("/sys/class/", format!("{root}/class/")),
            ("/var/log/", format!("{root}/log/")),
        ] {
            assert!(script.contains(from), "{from}");
            script = script.replace(from, &to);
        }
        let before = uptime();
        let output = Command::new("bash")
            .args(["-c", &script, "load.sh"])
            .args(arguments)
            .process_group(0)
            .output()
            .unwrap();
        let seconds = uptime() - before;
        let table = fs::read_dir(directory.join("log/reference-environment"))
            .unwrap()
            .next()
            .unwrap()
            .unwrap();
        Run {
            status: output.status.code(),
            errors: String::from_utf8(output.stderr).unwrap(),
            log: fs::read_to_string(directory.join("kmsg"))
                .unwrap()
                .lines()
                .map(str::to_string)
                .collect(),
            table: fs::read_to_string(table.path()).unwrap(),
            seconds,
        }
    }

    #[test]
    fn a_state_that_lasted_its_time_is_marked_and_passes() {
        let run = run("idle", "", &["idle", "1"]);
        assert_eq!(run.status, Some(0), "{}", run.errors);
        let [begin, end] = run.log.as_slice() else {
            panic!("{:?}", run.log);
        };
        assert!(begin.ends_with(": begin idle, 1 s"), "{begin}");
        assert!(end.contains(": end idle after "), "{end}");
        assert!(end.ends_with(" s, status 0"), "{end}");
        assert!(run.table.starts_with("uptime_s\t"), "{}", run.table);
        assert!(
            run.table.contains("\t51200\t0x0\t0x0\t-\n"),
            "{}",
            run.table
        );
    }

    #[test]
    fn a_state_that_ended_early_is_marked_and_does_not_pass() {
        // Ctrl-C reaches every process of the terminal: `stress-ng` then stops
        // its work and ends as usual, and `kmstest` is killed. A display that
        // cannot show the picture ends `kmstest` at once.
        for (name, state, tools, status) in [
            (
                "stopped-cpu",
                "cpu",
                "stress-ng() { bash -c 'trap \"exit 0\" INT; kill -INT 0; sleep 9'; }",
                0,
            ),
            (
                "stopped-hdmi",
                "hdmi",
                "kmstest() { bash -c 'kill -INT 0; sleep 9'; }",
                130,
            ),
            (
                "failed-hdmi",
                "hdmi",
                "kmstest() { [[ $1 != --device=/dev/dri/card1 ]] || return 3; }",
                3,
            ),
        ] {
            let run = run(name, tools, &[state, "60"]);
            assert_eq!(run.status, Some(1), "{name}: {}", run.errors);
            let reason = format!(" s of 60 with status {status}\n");
            assert!(run.errors.ends_with(&reason), "{name}: {}", run.errors);
            assert_eq!(run.log.len(), 2, "{name}: {:?}", run.log);
            let end = format!(" s, status {status}");
            assert!(run.log[1].ends_with(&end), "{name}: {:?}", run.log);
            // A process that was left would keep the error output open.
            assert!(run.seconds < 40.0, "{name}: {} s", run.seconds);
        }
    }
}
