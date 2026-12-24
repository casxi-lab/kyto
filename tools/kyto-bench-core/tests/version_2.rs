//! Version 2 of the four documents that people write: a set that uses every
//! new key, read and checked together; each rule of `docs/bench/formats.md`
//! with a document that breaks it; and version 1, which has none of the keys.

use kyto_bench_core::board::{Board, DeliveryMethod, Level, NETWORK, RASPBERRY_PI_5};
use kyto_bench_core::capability::{self, Capability};
use kyto_bench_core::document::Version;
use kyto_bench_core::identity::{Field, IdentityRecord};
use kyto_bench_core::instance::{Instance, Role, SetBy};
use kyto_bench_core::plan::{AfterFailedStep, RunPlan};
use kyto_bench_core::steps::{self, Comparison, Key, Keys};

const BOARD: &str = include_str!("../../kyto-bench/tests/data/version-2/board.toml");
const INSTANCE: &str = include_str!("../../kyto-bench/tests/data/version-2/instance.toml");
const PLAN: &str = include_str!("../../kyto-bench/tests/data/version-2/run-plan.toml");
const PLAN_1: &str = include_str!("../../examples/run-plan.toml");
const INSTANCE_1: &str = include_str!("../../examples/instance.toml");
const BOARD_1: &str = include_str!("../../kyto-bench/tests/data/synthetic-board.toml");

/// `text` with `from`, which occurs exactly once, replaced by `to`.
#[track_caller]
fn edited(text: &str, from: &str, to: &str) -> String {
    assert_eq!(text.matches(from).count(), 1, "{from:?} is there once");
    text.replacen(from, to, 1)
}

/// The identity record in the instance configuration, as a document.
fn record(instance: &str) -> String {
    let (_, record) = instance.split_once("\n[identity]\n").unwrap();
    let (record, _) = record.split_once("\n[").unwrap();
    record.to_string()
}

/// Reads and checks a set of documents as a run does before anything is
/// powered; the error is the message.
fn read(board: &str, instance: &str, plan: &str) -> Result<(), String> {
    let board = Board::parse(board).map_err(|error| error.to_string())?;
    let instance = Instance::parse(instance).map_err(|error| error.to_string())?;
    let checked = instance.check_board(&board);
    checked.map_err(|error| error.to_string())?;
    let plan = RunPlan::parse(plan).map_err(|error| error.to_string())?;
    let pins = &instance.parameters().pins;
    plan.check(&board, pins)
        .map_err(|error| error.to_string())?;
    plan.check_bench(&board, &instance)
        .map_err(|error| error.to_string())
}

/// Asserts that each edit `(from, to)` of one document of the set is refused
/// with a message that contains the text beside it.
#[track_caller]
fn refused(document: &str, edits: &[(&str, &str, &str)]) {
    for (from, to, message) in edits {
        let edit = |text: &str| match text == document {
            true => edited(text, from, to),
            false => text.to_string(),
        };
        let found = read(&edit(BOARD), &edit(INSTANCE), &edit(PLAN));
        let found = found.expect_err(&format!("{from:?} -> {to:?} is refused"));
        assert!(found.contains(message), "{to:?}: {found:?} has {message:?}");
    }
}

/// Asserts that each edit of one document of the set is taken.
#[track_caller]
fn taken(document: &str, edits: &[(&str, &str)]) {
    for (from, to) in edits {
        let edit = |text: &str| match text == document {
            true => edited(text, from, to),
            false => text.to_string(),
        };
        let found = read(&edit(BOARD), &edit(INSTANCE), &edit(PLAN));
        assert_eq!(found, Ok(()), "{from:?} -> {to:?}");
    }
}

#[test]
fn a_set_with_every_new_key_is_read_and_fits_together() {
    assert_eq!(read(BOARD, INSTANCE, PLAN), Ok(()));
    let board = Board::parse(BOARD).unwrap();
    let instance = Instance::parse(INSTANCE).unwrap();
    let plan = RunPlan::parse(PLAN).unwrap();
    let versions = [board.version(), instance.version(), plan.version()];
    assert_eq!(versions, [Version::V2; 3]);
    let parameters = instance.parameters();
    assert_eq!(parameters.identity.version(), Version::V2);
    let usb = board.boot_method("usb").unwrap();
    assert_eq!(
        (usb.delivery, usb.mode.as_deref(), &usb.release[..]),
        (DeliveryMethod::Usb, None, &["usb_boot".to_string()][..])
    );
    assert_eq!(board.identity.len(), Field::ALL.len() + 4);
    assert_eq!(parameters.board_state[0].set_by, SetBy::Tool);
    assert_eq!(parameters.meters.len(), 2);
    let capture = parameters.capture.as_ref().unwrap();
    assert!(capture.is_lossless() && capture.latency_max_ns == Some(38_000_000));
    assert!(Role::ALL.map(|role| instance.devices().device(role).is_some()) == [true; 8]);
    assert_eq!(instance.devices().meters[0].name, "core-rail");
    assert!(instance.local_meter("core-rail").is_some());

    let [entry] = &plan.entries[..] else {
        panic!("one entry");
    };
    let level = |name| entry.level(&board, name);
    // The level of the boot method, the one that every run needs, and the
    // entry's own.
    assert_eq!(level("usb_boot"), Some(Level::Low));
    assert_eq!(level("write_protect"), Some(Level::Low));
    assert_eq!(level("radio"), Some(Level::High));
    assert_eq!(entry.after_failed_step, AfterFailedStep::Continue);
    assert_eq!(entry.system_log.as_ref().unwrap().every_presses, 50);
    assert_eq!(
        (entry.measure[0].max_lost, entry.measure[1].max_lost),
        (0, 2)
    );
    let steps = entry.steps();
    assert_eq!((steps[2].wait_ms, steps[3].wait_ms), (17, 0));
    let key = Key {
        page: 0x0C,
        usage: 0x223,
    };
    assert_eq!(steps[5].inject().unwrap().keys, Keys::Hold { key, ms: 500 });
    // `since` names no key, the press before, and the key of a label.
    let keys: Vec<_> = (0..steps.len())
        .map(|step| steps::key_of(steps, step))
        .collect();
    assert_eq!(keys, [None, None, None, Some(2), None, None, Some(2), None]);
    let compared = &steps[6].expect_region().unwrap().comparison;
    assert!(matches!(compared, Comparison::Tolerance { picture, .. } if picture == "field-one"));
}

#[test]
fn capabilities_follow_from_the_documents() {
    let instance = Instance::parse(INSTANCE).unwrap();
    let board = Board::parse(BOARD).unwrap();
    let names = Capability::ALL.map(Capability::name);
    let listed = [
        "power_cycle",
        "serial_console",
        "network_boot",
        "usb_boot",
        "key_input",
        "display_capture",
        "display_exact",
        "display_rgb",
        "display_latency",
        "supply_measurement",
    ];
    assert_eq!((capability::VERSION, names), (1, listed));
    let all = Capability::ALL.to_vec();
    assert_eq!(capability::of_bench(&board, &instance), all);
    let entry = &RunPlan::parse(PLAN).unwrap().entries[0];
    let needed: Vec<_> = all
        .iter()
        .copied()
        .filter(|name| *name != Capability::NetworkBoot)
        .collect();
    assert_eq!(capability::of_entry(entry, &board), needed);

    // A signal that the hand ties to one level leaves one way of booting.
    let tied = "signal = \"usb_boot\"\nset_by = \"hand\"\nstated = \"high\"";
    let tied = edited(INSTANCE, "signal = \"usb_boot\"\nset_by = \"tool\"", tied);
    let held = capability::of_bench(&board, &Instance::parse(&tied).unwrap());
    assert!(held.contains(&Capability::NetworkBoot) && !held.contains(&Capability::UsbBoot));
    let error = read(BOARD, &tied, PLAN).unwrap_err();
    let lacks = "cannot do what the entry needs: usb_boot";
    assert!(error.contains(lacks), "{error}");

    // Without the loader, the bench hands over no payload over USB.
    let loader = "usb_loader = { kind = \"simulated\", model = \"simulated\", firmware = { version = \"simulated 1\" } }\n";
    let without = edited(INSTANCE, loader, "");
    let error = read(BOARD, &without, PLAN).unwrap_err();
    assert!(error.contains(lacks), "{error}");

    // The bench of version 1 does what it always did, and no more. A role
    // gives no way of booting that the board does not have.
    let first = Instance::parse(INSTANCE_1).unwrap();
    let pi5 = Board::parse(RASPBERRY_PI_5).unwrap();
    let basic = &all[..3];
    assert_eq!(capability::of_bench(&pi5, &first), basic);
    let held = capability::held(&pi5, first.parameters(), |_| true);
    assert!(!held.contains(&Capability::UsbBoot));
    for entry in &RunPlan::parse(PLAN_1).unwrap().entries {
        assert_eq!(capability::of_entry(entry, &pi5), basic);
    }
}

#[test]
fn documents_of_version_1_work_beside_those_of_version_2() {
    // A plan of version 1 on a bench of version 2 needs only what it did.
    let pi5 = Board::parse(RASPBERRY_PI_5).unwrap();
    assert_eq!(pi5.version(), Version::V1);
    assert_eq!(pi5.boot_methods.len(), 1);
    assert_eq!(pi5.boot_methods[0].name, NETWORK);
    let second = edited(
        INSTANCE_1,
        "format_version = 1\nboard = \"raspberry-pi-5\"\n\n",
        "format_version = 2\nboard = \"raspberry-pi-5\"\n\n",
    );
    for instance in [INSTANCE_1, &second] {
        assert_eq!(read(RASPBERRY_PI_5, instance, PLAN_1), Ok(()));
        let plan = PLAN_1.replace("format_version = 1", "format_version = 2");
        assert_eq!(read(RASPBERRY_PI_5, instance, &plan), Ok(()));
    }
    // An instance configuration of version 1 states no signal, so it serves
    // no board that lists one.
    let signal = "[[signals]]\nname = \"boot\"\nlow = \"USB\"\nhigh = \"The network\"\n";
    let module = RASPBERRY_PI_5.replacen("format_version = 1", "format_version = 2", 1);
    let module = format!("{module}\n{signal}");
    let error = read(&module, INSTANCE_1, PLAN_1).unwrap_err();
    assert!(
        error.contains("board_state.boot: the board has this signal"),
        "{error}"
    );
    // Its record is one of version 1, which serves no board that lists a
    // new field.
    let first = INSTANCE_1.replace("raspberry-pi-5", "synthetic-module");
    let error = read(BOARD, &first, PLAN).unwrap_err();
    assert!(error.contains("lists module"), "{error}");
    let header = "format = \"kyto-bench board identity\"\nformat_version = 1";
    let newer = header.replace('1', "2");
    let error = Instance::parse(&edited(INSTANCE_1, header, &newer)).unwrap_err();
    assert!(
        error.to_string().contains("a record of version 1"),
        "{error}"
    );
}

#[test]
fn version_1_has_none_of_the_new_keys_and_words() {
    for (text, line) in [
        (BOARD_1, "[[signals]]"),
        (BOARD_1, "[[boot_methods]]"),
        (BOARD_1, "[identity.module]\nread = []"),
    ] {
        let error = Board::parse(&format!("{text}\n{line}\n"))
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("version 1") || error.contains("no such field"),
            "{line}: {error}"
        );
    }
    let ordered = edited(BOARD_1, "\"publish\"", "\"publish\", \"set_signals\"");
    assert!(
        Board::parse(&ordered)
            .unwrap_err()
            .to_string()
            .contains("version 1 has no")
    );
    // A variant or a bound names a field that the description lists.
    let bound = "field = \"storage.emmc\"\nany_of = [\"absent\"]\nat_least = \"2026/01/01\"";
    let bound = format!("[[min_bootloader.bounds]]\n{bound}\nsource = \"s\"\n");
    for text in [
        edited(
            BOARD_1,
            "field = \"soc_stepping\"\nvalue = \"A\"",
            "field = \"storage.emmc\"\nvalue = \"absent\"",
        ),
        edited(
            BOARD_1,
            "[min_bootloader]\n",
            &format!("[min_bootloader]\n{bound}"),
        ),
    ] {
        let error = Board::parse(&text).unwrap_err().to_string();
        assert!(error.contains("no way of reading the field"), "{error}");
    }
    let recorded = edited(
        BOARD_1,
        "from = \"visual\", how = \"The marking on the network chip\"",
        "from = \"record\", how = \"A file\"",
    );
    assert!(
        Board::parse(&recorded)
            .unwrap_err()
            .to_string()
            .contains("version 1 has no")
    );

    for line in [
        "[capture]",
        "[input]",
        "[[meters]]",
        "[[board_state]]",
        "[local.input]",
        "[local.meters.a]",
        "[[devices.meters]]",
        "[devices.input]\nkind = \"simulated\"",
        "[devices.capture]\nkind = \"simulated\"",
        "[devices.boot_control]\nkind = \"simulated\"",
        "[devices.usb_loader]\nkind = \"simulated\"",
        "[local.capture]",
        "[local.boot_control]",
        "[local.usb_loader]",
        "[local.console.bind]",
    ] {
        let error = Instance::parse(&format!("{INSTANCE_1}\n{line}\n"))
            .unwrap_err()
            .to_string();
        assert!(error.contains("version 1 has no"), "{line}: {error}");
    }

    let console = "console = { kind = \"simulated\", model = \"simulated\" }";
    let firmware =
        "console = { kind = \"simulated\", model = \"simulated\", firmware = { version = \"1\" } }";
    let inventory = format!("{console}\ninventory_sha256 = \"\"");
    for (to, new) in [
        (firmware, "devices.console.firmware"),
        (inventory.as_str(), "devices.inventory_sha256"),
    ] {
        let error = Instance::parse(&edited(INSTANCE_1, console, to))
            .unwrap_err()
            .to_string();
        assert!(
            error.contains(&format!("version 1 has no {new}")),
            "{error}"
        );
    }

    let step = "steps = [{ after = \"ready\", ";
    for (from, to) in [
        (
            "[[entries]]\nname = \"echo\"",
            "[[pictures]]\n[[entries]]\nname = \"echo\"",
        ),
        (
            "name = \"echo\"",
            "name = \"echo\"\nboot_method = \"network\"",
        ),
        ("name = \"echo\"", "name = \"echo\"\nboard_state = {}"),
        ("name = \"echo\"", "name = \"echo\"\nregions = []"),
        (
            "name = \"echo\"",
            "name = \"echo\"\nafter_failed_step = \"end\"",
        ),
        ("name = \"echo\"", "name = \"echo\"\nsystem_log = {}"),
        ("name = \"echo\"", "name = \"echo\"\nmeasure = []"),
        (step, "steps = [{ after = \"ready\", wait_ms = 1, "),
        (
            step,
            "steps = [{ inject = \"release_all\", taken_within_ms = 1 }, { after = \"ready\", ",
        ),
        (
            step,
            "steps = [{ expect_region = \"a\" }, { after = \"ready\", ",
        ),
        (step, "steps = [{ "),
    ] {
        let error = RunPlan::parse(&edited(PLAN_1, from, to))
            .unwrap_err()
            .to_string();
        assert!(error.contains("version 1"), "{to}: {error}");
    }
    // The message names the place.
    for (to, place) in [
        ("steps = [{ ", "entries.echo, step 0: "),
        (
            "steps = [{ after = \"ready\", wait_ms = 1, ",
            "no entries[1].steps[0].wait_ms",
        ),
    ] {
        let error = RunPlan::parse(&edited(PLAN_1, step, to)).unwrap_err();
        assert!(error.to_string().contains(place), "{error}");
    }

    let record_1 = record(INSTANCE_1);
    let by_record = record_1.replacen("read = \"visual\"", "read = \"record\"", 1);
    assert!(
        IdentityRecord::parse(&by_record)
            .unwrap_err()
            .to_string()
            .contains("version 1 has no")
    );
    let module = format!("{record_1}\n[module.part]\nvalue = \"a\"\nread = \"visual\"\n");
    let error = IdentityRecord::parse(&module).unwrap_err().to_string();
    assert!(error.contains("module"), "{error}");
}

#[test]
fn a_version_that_the_tool_does_not_know_is_refused() {
    let other = "version 1 or 2";
    for (version, message) in [
        ("0", other),
        ("3", other),
        ("2.0", "floating point `2.0`"),
        ("\"2\"", "string \"2\""),
    ] {
        let to = format!("format_version = {version}\nboard = \"synthetic-module\"\n\n");
        let from = "format_version = 2\nboard = \"synthetic-module\"\n\n";
        refused(INSTANCE, &[(from, &to, message)]);
        refused(PLAN, &[(from, &to, message)]);
        let to = format!("format_version = {version}\nid");
        refused(BOARD, &[("format_version = 2\nid", &to, message)]);
        let text = record(INSTANCE);
        let text = text.replace("format_version = 2", &format!("format_version = {version}"));
        let error = IdentityRecord::parse(&text).unwrap_err().to_string();
        assert!(error.contains(message), "{version}: {error}");
    }
}

#[test]
fn a_board_description_that_breaks_a_rule_is_refused() {
    let network = "signals = { usb_boot = \"high\" }";
    let usb = "signals = { usb_boot = \"low\" }\nrelease = [\"usb_boot\"]";
    refused(
        BOARD,
        &[
            ("name = \"radio\"", "name = \"usb_boot\"", "used twice"),
            ("name = \"radio\"", "name = \"Radio\"", "a name is"),
            ("low = \"The radio is off\"", "low = \"\"", "lines of text"),
            ("low = \"The radio is off\"\n", "", "missing field"),
            (
                "required = \"low\"",
                "required = \"off\"",
                "unknown variant",
            ),
            (
                "\"set_signals\", \"open_console\", \"power_on\"",
                "\"open_console\", \"power_on\", \"set_signals\"",
                "cold_boot.order",
            ),
            (
                "\"set_signals\", ",
                "\"set_signals\", \"set_signals\", ",
                "cold_boot.order",
            ),
            ("\"open_console\", ", "", "cold_boot.order"),
            ("\"set_signals\", ", "", "no step that sets signals"),
            (
                "name = \"network\"\ndelivery = \"tftp\"",
                "name = \"net\"\ndelivery = \"tftp\"",
                "one method is network",
            ),
            (
                "delivery = \"tftp\"",
                "delivery = \"usb\"",
                "one method is network",
            ),
            (
                "marker = \"net\"\nmode",
                "marker = \"disk\"\nmode",
                "one method is network",
            ),
            ("mode = \"net\"\n", "", "one method is network"),
            (
                "name = \"usb\"\ndelivery",
                "name = \"network\"\ndelivery",
                "used twice",
            ),
            (
                "marker = \"usb\"\n",
                "marker = \"absent\"\n",
                "no marker absent",
            ),
            (
                "marker = \"usb\"\n",
                "marker = \"usb\"\nmode = \"usb\"\n",
                "boot mode lines of the mode",
            ),
            (network, "", "named by all"),
            (
                network,
                "signals = { usb_boot = \"high\", other = \"low\" }",
                "not listed in signals",
            ),
            (
                network,
                "signals = { usb_boot = \"high\" }\nrelease = [\"usb_boot\"]",
                "only a method that delivers over USB",
            ),
            (
                usb,
                "signals = { usb_boot = \"low\" }\nrelease = [\"radio\"]",
                "distinct signals of the method",
            ),
            (
                usb,
                "signals = { usb_boot = \"low\" }\nrelease = [\"usb_boot\", \"usb_boot\"]",
                "distinct signals of the method",
            ),
            (
                "from = \"visual\", how = \"Whether a cable is plugged into the module\"",
                "from = \"firmware_log\", line = '^syn antenna (?P<value>[a-z]+)$', example = 'syn antenna none'",
                "does not read antenna",
            ),
            (
                "from = \"record\", part = \"hmac_sha256\", how = \"The settings read back after the last write\"",
                "from = \"firmware_log\", part = \"hmac_sha256\", line = '^syn cfg (?P<value>[0-9a-f]+)$', example = 'syn cfg 0a'",
                "does not read eeprom_config",
            ),
            (
                "[identity.core]\nread = [{ from = \"record\", part = \"revision\", how = \"The revision in the build record of the carrier\" }]\n",
                "",
                "does not list core",
            ),
            (
                "field = \"soc_stepping\"\nvalue = \"A\"",
                "field = \"storage.sd\"\nvalue = \"empty\"",
                "no value of storage",
            ),
            (
                "high = \"The module boots over the network\"\nsources = [\"carrier\"]",
                "high = \"The module boots over the network\"\nsources = [\"other\"]",
                "other is not listed in sources",
            ),
            (
                "release = [\"usb_boot\"]\nsources = [\"carrier\"]",
                "release = [\"usb_boot\"]\nsources = [\"other\"]",
                "other is not listed in sources",
            ),
        ],
    );
    let bound = |value: &str| {
        format!(
            "[min_bootloader]\n[[min_bootloader.bounds]]\nfield = \"antenna\"\n\
             any_of = [\"{value}\"]\nat_least = \"2026/01/01\"\nsource = \"carrier\"\n"
        )
    };
    // A variant and a bound name no field that the description leaves out.
    let antenna = "[identity.antenna]\nread = [{ from = \"visual\", how = \"Whether a cable is plugged into the module\" }]\n";
    let without = edited(BOARD, antenna, "");
    for text in [
        edited(&without, "[min_bootloader]\n", &bound("external")),
        edited(
            &without,
            "field = \"soc_stepping\"\nvalue = \"A\"",
            "field = \"antenna\"\nvalue = \"none\"",
        ),
    ] {
        let error = Board::parse(&text).unwrap_err().to_string();
        assert!(error.contains("no way of reading the field"), "{error}");
    }
    refused(
        BOARD,
        &[(
            "[min_bootloader]\n",
            &bound("internal"),
            "no value of antenna",
        )],
    );
    taken(
        BOARD,
        &[
            (
                "field = \"soc_stepping\"\nvalue = \"A\"",
                "field = \"storage.emmc\"\nvalue = \"absent\"",
            ),
            ("[min_bootloader]\n", &bound("external")),
        ],
    );
}

#[test]
fn an_identity_record_that_breaks_a_rule_is_refused() {
    refused(
        INSTANCE,
        &[
            (
                "core.revision = { value = \"none\", read = \"record\" }\n",
                "",
                "the record lacks",
            ),
            (
                "carrier.revision = { value = \"1\", read = \"visual\" }\n",
                "",
                "carrier: missing field `revision`",
            ),
            (
                "antenna = { value = \"module\"",
                "antenna = { value = \"internal\"",
                "one of module, external, none, or unknown",
            ),
            (
                "storage.sd = { value = \"absent\"",
                "storage.sd = { value = \"empty\"",
                "one of present, absent, or unknown",
            ),
            (
                "eeprom_config.hmac_sha256 = { value = \"498b",
                "eeprom_config.hmac_sha256 = { value = \"498B",
                "64 lowercase hexadecimal digits",
            ),
            (
                "module.part = { value = \"SYN104032\", read = \"visual\" }",
                "module.part = { value = \"SYN104032\", read = \"record\" }",
                "module.part",
            ),
        ],
    );
    taken(
        INSTANCE,
        &[
            (
                "antenna = { value = \"module\"",
                "antenna = { value = \"unknown\"",
            ),
            (
                "eeprom_config.hmac_sha256 = { value = \"498b39e65032d7680b7f9bd1ea46e620643f844930b2e22baea1dc3eec655188\"",
                "eeprom_config.hmac_sha256 = { value = \"unknown\"",
            ),
        ],
    );
}

#[test]
fn an_instance_configuration_that_breaks_a_rule_is_refused() {
    let radio = "[[board_state]]\nsignal = \"radio\"\nset_by = \"hand\"\nstated = \"high\"\n";
    let ghost = [radio, &radio.replace("radio", "ghost")].concat();
    let rail =
        "[[devices.meters]]\nname = \"core-rail\"\nkind = \"simulated\"\nmodel = \"simulated\"\n";
    let rails = [rail, rail].concat();
    refused(
        INSTANCE,
        &[
            (radio, "", "say who sets it"),
            (radio, &ghost, "the board has no such signal"),
            (
                "signal = \"radio\"",
                "signal = \"write_protect\"",
                "distinct names",
            ),
            (
                "signal = \"radio\"",
                "signal = \"other\"",
                "say who sets it",
            ),
            (
                "set_by = \"tool\"",
                "set_by = \"hand\"",
                "exactly when the hand set it",
            ),
            (
                "set_by = \"tool\"",
                "set_by = \"tool\"\nstated = \"low\"",
                "exactly when the hand set it",
            ),
            (
                "stated = \"low\"",
                "stated = \"high\"",
                "ties write_protect to the other level",
            ),
            (
                "device = \"core-rail\"",
                "device = \"other\"",
                "no instrument other",
            ),
            (rail, &rails, "distinct names other than power_confirmation"),
            (
                "name = \"core\"\n",
                "name = \"running\"\n",
                "distinct names",
            ),
            (
                "at = \"the 3.3 V rail of the module\"",
                "at = \"\"",
                "a line of text",
            ),
            (
                "current_range_micro = 800000\n",
                "",
                "measures voltage, current or both",
            ),
            (
                "current_range_micro = 800000",
                "current_range_micro = 0",
                "at least 1",
            ),
            ("voltage_error_ppm = 500\n", "", "a _micro and a _ppm"),
            (
                "current_range_micro = 5000000\n",
                "",
                "of a quantity that has a range",
            ),
            (
                "voltage_range_micro = 40960000\n",
                "",
                "of a quantity that has a range",
            ),
            (
                "lossless = true\n",
                "",
                "only a device with lossless = true",
            ),
            (
                "voltage_error_ppm = 500",
                "voltage_error_ppm = -1",
                "0 or more",
            ),
            (
                "averaging_ns = 4120000",
                "averaging_ns = 4120000.0",
                "floating point",
            ),
            (
                "format = \"rgb24\"",
                "format = \"mjpeg\"",
                "unknown variant",
            ),
            (
                "format = \"rgb24\"",
                "format = \"yuy2\"",
                "a lossless device",
            ),
            ("width = 640", "width = 0", "1 to 65535"),
            (
                "frame_period_ns = 16666666",
                "frame_period_ns = 0",
                "at least 1",
            ),
            ("frame_period_ns = 16666666\n", "", "missing field"),
            (
                "ready_timeout_ms = 5000",
                "ready_timeout_ms = 3600001",
                "capture.ready_timeout_ms",
            ),
            (
                "lossless_record_sha256 = \"e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855\"\n",
                "",
                "the record that shows it",
            ),
            (
                "{ x = 0, y = 0, width = 8",
                "{ x = 633, y = 0, width = 8",
                "within the frame",
            ),
            (
                "{ x = 0, y = 0, width = 8",
                "{ x = 4294967295, y = 0, width = 8",
                "within the frame",
            ),
            ("latency_samples = 128\n", "", "given together"),
            ("latency_samples = 128", "latency_samples = 0", "at least 1"),
            (
                "latency_min_ns = 20000000",
                "latency_min_ns = 38000001",
                "no more than the longest",
            ),
            (
                "poll_interval_ns = 1000000",
                "poll_interval_ns = 0",
                "at least 1",
            ),
            (
                "link_timeout_ms = 500",
                "link_timeout_ms = 0",
                "input.link_timeout_ms",
            ),
            (
                "firmware = { version = \"simulated 1\" }",
                "firmware = { version = \"\" }",
                "a line of text",
            ),
            (
                "[local.meters.core-rail]",
                "[local.meters.other]",
                "not the settings table of a device",
            ),
            ("by = \"usb_port\"", "by = \"path\"", "a bind is"),
            ("value = \"01100000\"", "value = \"0110000\"", "a bind is"),
            (
                "channel = 2\nbind = { by = \"usb_serial\", value = \"SYN-RELAY-0001\" }",
                "bind = { by = \"usb_serial\", value = \"SYN-INPUT-0001\" }",
                "at local.input.bind: no setting tells the device from that of [local.boot_control]",
            ),
            (
                "version = \"simulated 1\"",
                "version = \"SYN-INPUT-0001\"",
                "value to hide",
            ),
            (
                "at = \"the 5 V input of the carrier\"",
                "at = \"behind syn-relay-0001\"",
                "value to hide",
            ),
            (
                "name = \"core\"\n",
                "name = \"syn-relay-0001\"\n",
                "value to hide",
            ),
            // The digits of the salt.
            (
                "\ncheck_record_sha256 = \"e3b0c44298fc1c149afbf4c8996fb924",
                "\ncheck_record_sha256 = \"6b2d9f41c07e8a35d4e19b7c2f60a853",
                "value to hide",
            ),
            (
                "by = \"usb_serial\", value = \"SYN-INPUT-0001\"",
                "by = \"usb_serial\", value = \"SYN INPUT 0001 \"",
                "a line of text of 8 to 128 characters",
            ),
        ],
    );
    taken(
        INSTANCE,
        &[
            // The relays of one module, told apart by their channel.
            ("value = \"SYN-RELAY-0001\"", "value = \"SYN-INPUT-0001\""),
            (
                "firmware = { version = \"simulated 1\" }",
                "firmware = { version = \"1\", sha256 = \"e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855\" }",
            ),
            ("taken_error_ns = 2000000", "taken_error_ns = 0"),
            // A key of [devices] is no value that receipts show.
            ("channel = 2\n", "channel = 2\nwiring = \"connections\"\n"),
        ],
    );
}

#[test]
fn a_role_goes_with_its_parameters_and_its_settings() {
    let input = "input = { kind = \"simulated\", model = \"simulated\", firmware = { version = \"0.1.0\", sha256 = \"e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855\" } }\n";
    let bind = "[local.input]\nbind = { by = \"usb_serial\", value = \"SYN-INPUT-0001\" }\n";
    let capture = "capture = { kind = \"simulated\", model = \"simulated\" }\n";
    let port = "[local.capture]\nbind = { by = \"usb_port\", value = \"01100000\" }\n";
    let relay = "boot_control = { kind = \"simulated\", model = \"simulated\" }\n";
    let channel = "[local.boot_control]\nchannel = 2\nbind = { by = \"usb_serial\", value = \"SYN-RELAY-0001\" }\n";
    for (device, settings, message) in [
        (input, bind, "[input] and the role input go together"),
        (capture, port, "[capture] and the role capture go together"),
        (relay, channel, "only with the role boot_control"),
    ] {
        let without = edited(INSTANCE, device, "");
        let error = Instance::parse(&without).unwrap_err().to_string();
        assert!(
            error.contains("not the settings table of a device"),
            "{error}"
        );
        let error = Instance::parse(&edited(&without, settings, "")).unwrap_err();
        assert!(error.to_string().contains(message), "{error}");
    }
    // An instrument has a name of its own.
    let named = edited(
        INSTANCE,
        "[[devices.meters]]\nname = \"core-rail\"",
        "[[devices.meters]]\nname = \"power_confirmation\"",
    );
    let settings = "[local.meters.power_confirmation]";
    let named = edited(&named, "[local.meters.core-rail]", settings);
    let error = Instance::parse(&named).unwrap_err().to_string();
    assert!(error.contains("other than power_confirmation"), "{error}");
}

#[test]
fn the_values_to_hide_name_the_new_tables() {
    let instance = Instance::parse(INSTANCE).unwrap();
    let values = instance.deidentify_values();
    let rules: Vec<_> = values.iter().map(|value| value.rule.as_str()).collect();
    for rule in [
        "instance.local.input.bind.value",
        "instance.local.capture.bind.value",
        "instance.local.boot_control.bind.value",
        "instance.local.meters.core-rail.bind.value",
    ] {
        assert!(rules.contains(&rule), "{rule} in {rules:?}");
    }
    assert!(!rules.iter().any(|rule| rule.ends_with(".by")), "{rules:?}");
}

#[test]
fn a_run_plan_that_breaks_a_rule_is_refused() {
    let code = "method = \"pattern\", columns = 4, rows = 2, cells = \"01011010\"";
    let exact = "method = \"exact\", sha256 = \"e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855\"";
    let near = "max_outliers_ppm = 5000, timeout_ms = 1000, since = \"one\"";
    let hold =
        "inject = \"hold\", page = 0x0C, usage = 0x223, hold_ms = 500, taken_within_ms = 100";
    let release = "{ inject = \"release\", usage = 0x1E, taken_within_ms = 100 }";
    let log = "timeout_ms = 2000, every_presses = 50";
    let pictures = PLAN.find("[[pictures]]").unwrap()..PLAN.find("[[entries]]").unwrap();
    let twice = [&PLAN[pictures], "[[entries]]\n"].concat();
    refused(
        PLAN,
        &[
            (
                "width = 400\nheight = 48",
                "width = 0\nheight = 48",
                "1 to 65535",
            ),
            (
                "width = 400\nheight = 48",
                "width = 513\nheight = 512",
                "262144 pixels",
            ),
            (
                "width = 400\nheight = 48",
                "width = 400\nheight = 47",
                "the size of the region",
            ),
            (
                "file = \"field-one.rgb\"",
                "file = \"../field-one.rgb\"",
                "file",
            ),
            (
                "[[entries]]\n",
                &twice,
                "the names of pictures are distinct names",
            ),
            (
                "boot_method = \"usb\"",
                "boot_method = \"disk\"",
                "no boot method disk",
            ),
            (
                "board_state = { radio = \"high\" }",
                "board_state = { radio = \"low\" }",
                "ties radio to the other level",
            ),
            (
                "board_state = { radio = \"high\" }",
                "board_state = { usb_boot = \"high\" }",
                "the boot method needs the other level",
            ),
            (
                "board_state = { radio = \"high\" }",
                "board_state = { other = \"high\" }",
                "no signal other",
            ),
            (
                "after_failed_step = \"continue\"",
                "after_failed_step = \"retry\"",
                "unknown variant",
            ),
            (
                "{ name = \"code\", x = 0",
                "{ name = \"field\", x = 0",
                "distinct names",
            ),
            (
                "{ name = \"code\", x = 0",
                "{ name = \"code\", x = 577",
                "in the captured frame",
            ),
            (
                "width = 64, height = 32",
                "width = 0, height = 32",
                "entries.keys.regions.code: a side is 1 to 65535",
            ),
            (
                "{ after = \"ready\", send",
                "{ send",
                "the first step has after",
            ),
            (
                "send = \"?\\r\", expect",
                "send = \"\", expect",
                "1 to 4096 bytes",
            ),
            (
                "send = \"?\\r\", expect",
                "inject = \"release_all\", send = \"?\\r\", expect",
                "has one of",
            ),
            (release, "{ usage = 0x1E }", "has one of"),
            ("wait_ms = 17", "wait_ms = 3600001", "at most 1 h"),
            (
                "wait_ms = 17",
                "wait_ms = 17.0",
                "entries.keys: step 2: invalid type: floating point `17.0`, expected u64, in `wait_ms`",
            ),
            (
                "expect_region = \"code\"",
                "expect_region = \"other\"",
                "no such region",
            ),
            (
                code,
                "method = \"pattern\", columns = 5, rows = 2, cells = \"0101101010\"",
                "equal cells",
            ),
            (
                code,
                "method = \"pattern\", columns = 0, rows = 2, cells = \"\"",
                "equal cells",
            ),
            (
                code,
                "method = \"pattern\", columns = 64, rows = 32, cells = \"\"",
                "at most 1024",
            ),
            (
                code,
                "method = \"pattern\", columns = 4, rows = 2, cells = \"0101101\"",
                "a 0 or a 1 for each cell",
            ),
            (
                code,
                "method = \"pattern\", columns = 4, rows = 2, cells = \"0101101?\"",
                "a 0 or a 1 for each cell",
            ),
            (
                code,
                "method = \"pattern\", columns = 4, rows = 2",
                "its own keys",
            ),
            (exact, "method = \"exact\"", "its own keys"),
            (exact, &format!("{exact}, cells = \"0\""), "its own keys"),
            (
                "picture = \"field-one\"",
                "picture = \"other\"",
                "no such picture",
            ),
            (
                "max_channel_difference = 8",
                "max_channel_difference = 256",
                "256",
            ),
            (
                near,
                "max_outliers_ppm = 1000001, timeout_ms = 1000, since = \"one\"",
                "at most 1000000",
            ),
            (
                near,
                "max_outliers_ppm = 5000, timeout_ms = 1000, since = \"two\"",
                "since is no label",
            ),
            (
                &format!("  {release},\n"),
                "  { inject = \"release\", usage = 0x1E, label = \"up\", taken_within_ms = 100 },\n  { expect_region = \"field\", method = \"tolerance\", picture = \"field-one\", max_channel_difference = 8, max_outliers_ppm = 5000, timeout_ms = 1000, since = \"up\" },\n",
                "since is no label",
            ),
            (
                "max_latency_ns = 100000000",
                "since = \"none\", max_latency_ns = 100000000",
                "a latency needs a key",
            ),
            ("label = \"one\"", "label = \"none\"", "other than none"),
            (
                release,
                "{ inject = \"release\", usage = 0x1E, label = \"one\", taken_within_ms = 100 }",
                "step 4: the labels are distinct names",
            ),
            (
                release,
                "{ inject = \"release\", usage = 0x1E, taken_within_ms = 1.0 }",
                "step 4: invalid type: floating point `1.0`, expected u64, in `taken_within_ms`",
            ),
            (
                release,
                "{ inject = \"release_all\", page = 7, taken_within_ms = 100 }",
                "release_all has neither",
            ),
            (
                hold,
                "inject = \"hold\", usage = 0x1E, taken_within_ms = 100",
                "hold alone has hold_ms",
            ),
            (
                release,
                "{ inject = \"release\", usage = 0x1E, taken_within_ms = 0 }",
                "taken_within_ms is 1 ms to 1 h",
            ),
            (
                release,
                "{ inject = \"release\", usage = 0x1E, taken_within_ms = 3600001 }",
                "taken_within_ms is 1 ms to 1 h",
            ),
            (
                hold,
                "inject = \"hold\", usage = 0x1E, hold_ms = 3600001, taken_within_ms = 100",
                "hold_ms is 1 ms to 1 h",
            ),
            (
                "trace = '^key seq=(?P<value>[0-9]+)$'",
                "trace = '^key seq=[0-9]+$'",
                "the group value",
            ),
            (
                release,
                "{ inject = \"release\", usage = 0x1F, taken_within_ms = 100 }",
                "not held",
            ),
            (
                release,
                "{ inject = \"press\", usage = 0x1E, taken_within_ms = 100 }",
                "held already",
            ),
            (
                release,
                "{ inject = \"hold\", usage = 0x1E, hold_ms = 100, taken_within_ms = 100 }",
                "held already",
            ),
            (
                release,
                "{ inject = \"release\", taken_within_ms = 100 }",
                "have a usage",
            ),
            (
                release,
                "{ inject = \"release\", usage = 0, taken_within_ms = 100 }",
                "1 to 65535",
            ),
            (
                release,
                "{ inject = \"release\", usage = 0x1E, hold_ms = 1, taken_within_ms = 1 }",
                "hold alone has hold_ms",
            ),
            (
                hold,
                "inject = \"hold\", usage = 0x1E, hold_ms = 99, taken_within_ms = 100",
                "at most hold_ms",
            ),
            ("send = \"record\\r\"", "send = \"\"", "1 to 4096 bytes"),
            ("from = \"record\"", "from = \"other\"", "not a marker"),
            (log, "timeout_ms = 0, every_presses = 50", "1 ms to 1 h"),
            (log, "timeout_ms = 2000, every_presses = 1001", "1 to 1000"),
            ("meter = \"running\"", "meter = \"other\"", "no meter other"),
            (
                "meter = \"running\", period_ms = 100",
                "meter = \"running\", period_ms = 9",
                "10 ms to 1 min",
            ),
            (
                "meter = \"running\", period_ms = 100",
                "meter = \"running\", period_ms = 60001",
                "entries.keys.measure.0: the period is 10 ms to 1 min",
            ),
            (
                "to = \"halted\", period",
                "to = \"stopped\", period",
                "not a marker",
            ),
        ],
    );
    taken(
        PLAN,
        &[
            // A key that was held can be pressed again.
            (
                &format!("{{ {hold} }},\n"),
                &format!("{{ {hold} }},\n  {{ {hold} }},\n"),
            ),
            (", every_presses = 50", ""),
            ("after_failed_step = \"continue\"\n", ""),
            (
                "width = 400\nheight = 48\n",
                "width = 400\nheight = 48\n[[pictures]]\nname = \"unused\"\nfile = \"a\"\nsha256 = \"e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855\"\nwidth = 512\nheight = 512\n",
            ),
        ],
    );
}

#[test]
fn an_entry_needs_what_the_bench_captures() {
    let lossless = "lossless = true\nlossless_record_sha256 = \"e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855\"\n";
    let lossy = edited(INSTANCE, lossless, "");
    assert!(
        read(BOARD, &lossy, PLAN)
            .unwrap_err()
            .contains("display_exact")
    );
    let exact = "method = \"exact\", sha256 = \"e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855\"";
    let near = "method = \"tolerance\", picture = \"field-one\", max_channel_difference = 0, max_outliers_ppm = 0";
    let plan = edited(PLAN, exact, near);
    assert_eq!(read(BOARD, &lossy, &plan), Ok(()));
    let yuv = edited(&lossy, "format = \"rgb24\"", "format = \"yuy2\"");
    assert!(
        read(BOARD, &yuv, &plan)
            .unwrap_err()
            .contains("display_rgb")
    );
    let odd = edited(&yuv, "width = 640", "width = 641");
    assert!(
        Instance::parse(&odd)
            .unwrap_err()
            .to_string()
            .contains("in twos")
    );
    let latency = "latency_min_ns = 20000000\nlatency_max_ns = 38000000\nlatency_samples = 128\nlatency_record_sha256 = \"e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855\"\n";
    let unknown = edited(INSTANCE, latency, "");
    assert!(
        read(BOARD, &unknown, PLAN)
            .unwrap_err()
            .contains("display_latency")
    );
    // A bench without the input role has no [input] and cannot press keys.
    let text = edited(
        INSTANCE,
        "[input]\npoll_interval_ns = 1000000\ntaken_error_ns = 2000000\nlink_timeout_ms = 500\n",
        "",
    );
    let text = edited(
        &text,
        "input = { kind = \"simulated\", model = \"simulated\", firmware = { version = \"0.1.0\", sha256 = \"e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855\" } }\n",
        "",
    );
    let text = edited(
        &text,
        "[local.input]\nbind = { by = \"usb_serial\", value = \"SYN-INPUT-0001\" }\n",
        "",
    );
    assert!(read(BOARD, &text, PLAN).unwrap_err().contains("key_input"));
}

/// A plan of version 2 whose entry presses and releases a key `presses`
/// times.
fn presses(presses: usize) -> String {
    let pair = "  { after = \"ready\", inject = \"press\", usage = 4, taken_within_ms = 1 },\n  \
                { inject = \"release\", usage = 4, taken_within_ms = 1 },\n";
    without_regions(&format!("steps = [\n{}]\n", pair.repeat(presses)))
}

/// The plan whose entry has no regions and these `steps`.
fn without_regions(steps: &str) -> String {
    let start = PLAN.find("regions = [").unwrap();
    let end = PLAN.find("system_log").unwrap();
    format!("{}{steps}{}", &PLAN[..start], &PLAN[end..])
}

#[test]
fn an_entry_of_version_2_has_up_to_1000_steps() {
    let plan = RunPlan::parse(&presses(500)).unwrap();
    assert_eq!(plan.entries[0].steps().len(), 1000);
    let error = RunPlan::parse(&presses(501)).unwrap_err().to_string();
    assert!(error.contains("at most 1000 steps"), "{error}");
}

#[test]
fn six_keys_can_be_held_besides_modifiers() {
    let held = |usages: &[u16]| {
        let step = |usage: &u16| {
            format!(
                "{{ after = \"ready\", inject = \"press\", usage = {usage}, taken_within_ms = 1 }},"
            )
        };
        let steps: String = usages.iter().map(step).collect();
        RunPlan::parse(&without_regions(&format!("steps = [{steps}]\n")))
            .map(|_| ())
            .map_err(|error| error.to_string())
    };
    assert_eq!(held(&[4, 5, 6, 7, 8, 9, 0xE0, 0xE7]), Ok(()));
    let error = held(&[4, 5, 6, 7, 8, 9, 10]).unwrap_err();
    assert!(error.contains("six keys"), "{error}");
    let error = held(&[4, 5, 6, 7, 8, 9, 0xE8]).unwrap_err();
    assert!(error.contains("six keys"), "{error}");
}

#[test]
fn the_pictures_of_a_plan_have_at_most_16_mib() {
    let picture = |index: usize| {
        format!(
            "[[pictures]]\nname = \"p{index}\"\nfile = \"p\"\nsha256 = \"{}\"\nwidth = 512\nheight = 512\n",
            "0".repeat(64)
        )
    };
    let plan = |pictures: usize| {
        let all: String = (0..pictures).map(picture).collect();
        RunPlan::parse(&edited(PLAN, "[[entries]]", &format!("{all}[[entries]]")))
    };
    // The plan has a picture of 57600 bytes already.
    assert!(plan(21).is_ok());
    assert!(plan(22).unwrap_err().to_string().contains("16 MiB"));
}

#[test]
fn the_lists_of_a_plan_have_their_limits() {
    let refused = |plan: &str, message: &str| {
        let error = RunPlan::parse(plan).unwrap_err().to_string();
        assert!(error.contains(message), "{error:?} has {message:?}");
    };
    let picture = |index: usize| {
        let digest = "0".repeat(64);
        format!(
            "[[pictures]]\nname = \"p{index}\"\nfile = \"p\"\nsha256 = \"{digest}\"\nwidth = 1\nheight = 1\n"
        )
    };
    let pictures = |count: usize| {
        let all: String = (0..count).map(picture).collect();
        edited(PLAN, "[[entries]]", &format!("{all}[[entries]]"))
    };
    // The plan has one picture, two regions and two stretches already.
    assert!(RunPlan::parse(&pictures(99)).is_ok());
    refused(&pictures(100), "at most 100 pictures");
    let region = |index: usize| {
        format!("  {{ name = \"r{index}\", x = 0, y = 0, width = 1, height = 1 }},\n")
    };
    let stretch = |_| "  { meter = \"core\", period_ms = 10 },\n".to_string();
    let more = |list: &str, items: String| edited(PLAN, list, &format!("{list}{items}"));
    let regions = |count: usize| more("regions = [\n", (0..count).map(region).collect());
    let stretches = |count: usize| more("measure = [\n", (0..count).map(stretch).collect());
    for (list, within) in [
        (regions(98), true),
        (stretches(98), true),
        (regions(99), false),
        (stretches(99), false),
    ] {
        match within {
            true => assert!(RunPlan::parse(&list).is_ok()),
            false => refused(&list, "a list has at most 100 items"),
        }
    }
    // The pattern of a trace counts beside those of the four markers.
    let trace = "taken_within_ms = 1, trace = '(?P<value>a)'";
    let traced = |pairs: usize| presses(pairs).replace("taken_within_ms = 1", trace);
    assert!(RunPlan::parse(&traced(498)).is_ok());
    refused(&traced(499), "at most 1000 line patterns");
}

#[test]
fn a_signal_that_the_tool_sets_needs_a_level() {
    let hand = "signal = \"radio\"\nset_by = \"hand\"\nstated = \"high\"";
    let tool = edited(INSTANCE, hand, "signal = \"radio\"\nset_by = \"tool\"");
    assert_eq!(read(BOARD, &tool, PLAN), Ok(()));
    let silent = edited(PLAN, "board_state = { radio = \"high\" }\n", "");
    // The hand can leave it at either level.
    assert_eq!(read(BOARD, INSTANCE, &silent), Ok(()));
    let error = read(BOARD, &tool, &silent).unwrap_err();
    assert!(error.contains("the tool sets radio"), "{error}");
    // The level that the entry gives comes before the one that every run needs.
    let own = "{ radio = \"high\", write_protect = \"high\" }";
    let writes = edited(PLAN, "{ radio = \"high\" }", own);
    let error = read(BOARD, INSTANCE, &writes).unwrap_err();
    assert!(error.contains("ties write_protect"), "{error}");
    let hand = "signal = \"write_protect\"\nset_by = \"hand\"\nstated = \"low\"";
    let other = edited(INSTANCE, hand, &hand.replace("low", "high"));
    assert_eq!(read(BOARD, &other, &writes), Ok(()));
}

#[test]
fn an_entry_has_what_its_steps_use() {
    let send = "steps = [{ after = \"ready\", send = \"?\", expect = '^STATS', timeout_ms = 1 }]\n";
    let plan = without_regions(send);
    let error = RunPlan::parse(&plan).unwrap_err().to_string();
    assert!(
        error.contains("only an entry with inject steps has it"),
        "{error}"
    );
    let region = "regions = [{ name = \"field\", x = 0, y = 0, width = 1, height = 1 }]\n";
    let press = "steps = [{ after = \"ready\", inject = \"release_all\", taken_within_ms = 1 }]\n";
    assert!(RunPlan::parse(&without_regions(press)).is_ok());
    let plan = without_regions(&format!("{region}{press}"));
    let error = RunPlan::parse(&plan).unwrap_err().to_string();
    assert!(
        error.contains("only an entry with expect_region steps has them"),
        "{error}"
    );
}
