# Firmware contract

This page names the tests of each [requirement](requirements.md) of the
firmware, says what the code that touches the chip has to keep to so that they
hold, and lists what no test shows yet.

## Entry points

| Function | Package | Requirements |
| --- | --- | --- |
| `Receiver::push`, `decode`, `encode` | `kyto-link` | all of `LINK` |
| `Injector::new`, `Injector::handle`, `Injector::next_answer`, `Injector::state` | `injector-logic` | all of `INJ` |

Neither package has unsafe code, allocates or depends on a package from
crates.io.

## What the code for the chip keeps to

The decisions are only as good as what they are told. The rules for the code
that calls `Injector::handle` stand at the top of
[`firmware/injector-logic/src/lib.rs`](../../firmware/injector-logic/src/lib.rs).
In short: it carries out every output before the next input; it gives the time
at least every millisecond; it reads the pull-up back at the start, after each
change and every few milliseconds; it takes a halt of the keyboard's endpoint
for the loss of the configuration, and a request to end one for a new one; it
frees the buffer of a report before it gives its word; it says that a report was
taken only when nothing but the board can have emptied the buffer, and that it
still waited only when no acknowledgment was missed and after it said whether
the bus runs; and after a report that it took back it sends the next one in the
same data packet, DATA0 or DATA1. The tests of the decisions take these rules
for granted.

## Requirement tests

**Kind** is `negative` when the test gives a case that breaks the requirement or
tempts the code to, and `positive` when it shows only cases that keep it. A test
of the workspace, `firmware/injector-logic/tests/contract.rs`, checks this table
against the requirements and the tests.

| Requirement | Test | File | Kind |
| --- | --- | --- | --- |
| [LINK-R01](requirements.md#link-r01) | `every_packet_comes_back_from_its_frame` | `firmware/link/tests/link.rs` | positive |
| [LINK-R01](requirements.md#link-r01) | `a_wrong_frame_is_dropped_with_its_reason` | `firmware/link/tests/link.rs` | negative |
| [LINK-R01](requirements.md#link-r01), [LINK-R02](requirements.md#link-r02) | `no_line_breaks_the_reader_of_commands` | `firmware/link/tests/fuzz.rs` | negative |
| [LINK-R01](requirements.md#link-r01), [LINK-R02](requirements.md#link-r02) | `no_line_breaks_the_reader_of_answers` | `firmware/link/tests/fuzz.rs` | negative |
| [LINK-R02](requirements.md#link-r02) | `a_reader_is_in_step_again_after_the_next_zero` | `firmware/link/tests/link.rs` | negative |
| [LINK-R02](requirements.md#link-r02) | `every_change_of_one_byte_is_found` | `firmware/link/tests/link.rs` | negative |
| [LINK-R03](requirements.md#link-r03) | `a_frame_ends_with_its_only_zero_and_fits` | `firmware/link/tests/link.rs` | positive |
| [LINK-R03](requirements.md#link-r03) | `only_the_identity_is_longer_than_64_bytes` | `firmware/link/tests/link.rs` | positive |
| [LINK-R04](requirements.md#link-r04) | `the_example_frames_are_those_of_the_package` | `firmware/link/tests/link.rs` | positive |
| [LINK-R04](requirements.md#link-r04) | `every_value_has_the_byte_of_the_interface_page` | `firmware/link/tests/link.rs` | positive |
| [LINK-R04](requirements.md#link-r04) | `the_injector_link_reads_the_example_frames` | `tools/kyto-bench/tests/link.rs` | positive |
| [INJ-R01](requirements.md#inj-r01) | `nothing_connects_the_keyboard_after_power_on_without_a_command` | `firmware/injector-logic/tests/rules.rs` | negative |
| [INJ-R01](requirements.md#inj-r01) | `questions_and_a_session_do_not_connect_the_keyboard` | `firmware/injector-logic/tests/rules.rs` | negative |
| [INJ-R02](requirements.md#inj-r02) | `a_command_from_before_a_reset_is_refused` | `firmware/injector-logic/tests/rules.rs` | negative |
| [INJ-R03](requirements.md#inj-r03) | `a_second_attach_is_refused_and_changes_nothing` | `firmware/injector-logic/tests/rules.rs` | negative |
| [INJ-R04](requirements.md#inj-r04) | `a_lapse_releases_the_keys_before_the_pull_up_goes_off` | `firmware/injector-logic/tests/rules.rs` | negative |
| [INJ-R04](requirements.md#inj-r04), [INJ-R07](requirements.md#inj-r07) | `what_a_limit_asks_for_is_kept_whatever_comes_with_it` | `firmware/injector-logic/tests/rules.rs` | negative |
| [INJ-R04](requirements.md#inj-r04) | `a_report_that_waits_goes_before_the_release` | `firmware/injector-logic/tests/rules.rs` | negative |
| [INJ-R05](requirements.md#inj-r05) | `a_release_that_is_not_taken_turns_the_pull_up_off_all_the_same` | `firmware/injector-logic/tests/rules.rs` | negative |
| [INJ-R05](requirements.md#inj-r05) | `a_report_without_keys_that_waits_is_waited_for_as_well` | `firmware/injector-logic/tests/rules.rs` | negative |
| [INJ-R05](requirements.md#inj-r05) | `a_disturbed_release_is_not_confirmed` | `firmware/injector-logic/tests/rules.rs` | negative |
| [INJ-R05](requirements.md#inj-r05) | `a_fault_turns_the_pull_up_off_at_once` | `firmware/injector-logic/tests/rules.rs` | negative |
| [INJ-R05](requirements.md#inj-r05) | `of_two_detaches_the_last_one_is_answered_and_the_first_one_sets_the_limit` | `firmware/injector-logic/tests/rules.rs` | negative |
| [INJ-R06](requirements.md#inj-r06) | `only_an_accepted_command_of_the_session_is_a_sign_of_life` | `firmware/injector-logic/tests/rules.rs` | negative |
| [INJ-R06](requirements.md#inj-r06) | `a_command_that_comes_with_the_lapse_is_too_late` | `firmware/injector-logic/tests/rules.rs` | negative |
| [INJ-R06](requirements.md#inj-r06) | `two_beats_can_go_missing_and_three_cannot` | `firmware/injector-logic/tests/rules.rs` | negative |
| [INJ-R07](requirements.md#inj-r07) | `a_report_that_is_not_taken_in_time_is_said_to_be_so` | `firmware/injector-logic/tests/rules.rs` | negative |
| [INJ-R07](requirements.md#inj-r07) | `the_board_gets_the_time_that_the_host_gives` | `firmware/injector-logic/tests/rules.rs` | negative |
| [INJ-R07](requirements.md#inj-r07) | `a_report_that_was_taken_at_the_last_look_is_taken` | `firmware/injector-logic/tests/rules.rs` | positive |
| [INJ-R07](requirements.md#inj-r07) | `a_disturbance_leaves_open_whether_the_report_was_taken` | `firmware/injector-logic/tests/rules.rs` | negative |
| [INJ-R07](requirements.md#inj-r07) | `a_bus_that_does_not_run_is_not_a_board_that_does_not_ask` | `firmware/injector-logic/tests/rules.rs` | negative |
| [INJ-R07](requirements.md#inj-r07) | `a_report_without_its_acknowledgment_leaves_the_next_one_open_too` | `firmware/injector-logic/tests/rules.rs` | negative |
| [INJ-R04](requirements.md#inj-r04), [INJ-R07](requirements.md#inj-r07) | `a_release_that_may_be_a_repetition_is_not_confirmed` | `firmware/injector-logic/tests/rules.rs` | negative |
| [INJ-R04](requirements.md#inj-r04), [INJ-R07](requirements.md#inj-r07) | `a_report_that_waits_gets_no_word_while_the_keyboard_is_disconnected` | `firmware/injector-logic/tests/rules.rs` | negative |
| [INJ-R05](requirements.md#inj-r05), [INJ-R08](requirements.md#inj-r08) | `a_halt_stops_the_reports_until_it_ends` | `firmware/injector-logic/tests/rules.rs` | negative |
| [INJ-R08](requirements.md#inj-r08) | `keys_need_a_keyboard_that_is_configured_and_free` | `firmware/injector-logic/tests/rules.rs` | negative |
| [INJ-R09](requirements.md#inj-r09) | `the_word_on_a_report_goes_first` | `firmware/injector-logic/tests/rules.rs` | negative |
| [INJ-R10](requirements.md#inj-r10) | `a_host_that_does_not_read_loses_answers_but_no_event` | `firmware/injector-logic/tests/rules.rs` | negative |
| [INJ-R10](requirements.md#inj-r10) | `an_answer_to_detach_does_not_hide_a_lapse` | `firmware/injector-logic/tests/rules.rs` | negative |
| [INJ-R11](requirements.md#inj-r11) | `a_pull_up_that_does_not_go_on_is_a_fault` | `firmware/injector-logic/tests/rules.rs` | negative |
| [INJ-R11](requirements.md#inj-r11) | `a_pull_up_that_stays_on_restarts_the_chip` | `firmware/injector-logic/tests/rules.rs` | negative |
| [INJ-R11](requirements.md#inj-r11) | `a_pull_up_that_is_on_after_the_start_is_not_said_to_be_off` | `firmware/injector-logic/tests/rules.rs` | negative |
| [INJ-R11](requirements.md#inj-r11) | `a_pull_up_that_changes_by_itself_is_a_fault` | `firmware/injector-logic/tests/rules.rs` | negative |
| [INJ-R11](requirements.md#inj-r11) | `a_pull_up_that_reads_back_as_it_was_set_is_no_fault` | `firmware/injector-logic/tests/rules.rs` | positive |
| [INJ-R11](requirements.md#inj-r11) | `a_fault_from_before_attach_refuses_it` | `firmware/injector-logic/tests/rules.rs` | negative |
| [INJ-R12](requirements.md#inj-r12) | `attach_waits_until_the_pull_up_was_off_long_enough` | `firmware/injector-logic/tests/rules.rs` | negative |
| [INJ-R13](requirements.md#inj-r13) | `detach_is_answered_whatever_the_state` | `firmware/injector-logic/tests/rules.rs` | negative |
| [INJ-R13](requirements.md#inj-r13) | `a_detach_again_says_what_became_of_the_keys` | `firmware/injector-logic/tests/rules.rs` | negative |
| [INJ-R13](requirements.md#inj-r13) | `a_fault_says_what_became_of_the_keys_before_it` | `firmware/injector-logic/tests/rules.rs` | negative |
| [INJ-R01](requirements.md#inj-r01), [INJ-R05](requirements.md#inj-r05), [INJ-R06](requirements.md#inj-r06), [INJ-R07](requirements.md#inj-r07), [INJ-R08](requirements.md#inj-r08), [INJ-R09](requirements.md#inj-r09), [INJ-R10](requirements.md#inj-r10), [INJ-R12](requirements.md#inj-r12) | `no_sequence_breaks_the_rules_of_the_injector` | `firmware/injector-logic/tests/fuzz.rs` | negative |

The fuzz tests run in CI with every change: 1,000,000 lines, half of them for
each direction, and 200,000 sequences of at most 64 steps. The lines start most
often from a right frame, whose packet is changed and gets a new CRC. The
sequences run against a model of the chip and the board that keeps to the
rules above. At least 50,000 of them give a report to the board, which the test
counts.

## Open obligations

- No image has the serial link, the USB device or these decisions yet, so that
  the code for the chip keeps to its rules is not shown.
- No time has been measured: how late the word on a report is, how long the
  injector takes from a reset until the pull-up is off, and how long a board
  needs to see that the keyboard went away.
- That a board finds the keyboard, takes its reports, and takes a key as
  released when it was told so, has not been seen on a board.
- Whether the pull-up goes off when the watchdog runs out, before the firmware
  runs again, is not in the manual of the chip and has to be measured.
