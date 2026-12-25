# Firmware contract

This page names the tests of each [requirement](requirements.md) of the
firmware, says what the code that touches the chip has to keep to so that they
hold, and lists what no test shows yet.

## Entry points

| Function | Package | Requirements |
| --- | --- | --- |
| `Receiver::push`, `decode`, `encode` | `kyto-link` | all of `LINK` |
| `Injector::new`, `Injector::handle`, `Injector::next_answer`, `Injector::state` | `injector-logic` | all of `INJ` but `INJ-R14` |
| `MainLoop::runs`, `MainLoop::hangs` | `injector-logic` | `INJ-R14` |
| `pullup::off`, `pullup::is_on`, `pullup::Driver` | `injector-chip` | `CHIP-R01` |
| `Connected`, `Keyboard`, `Bus` | `injector-chip` | `CHIP-R02`, `CHIP-R03` |
| `tune`, `controller_faults`, `watchdog::start`, `watchdog::feed`, `watchdog::faults` | `injector-chip` | `CHIP-R04` |
| `begin`, `restart` | `injector-chip` | `CHIP-R05` |
| `Connected::new`, `FrameWatch::look` | `injector-chip` | `CHIP-R06` |
| `device::connect` | `injector-chip` | `CHIP-R07` |
| `Control`, `board_went_on` | `injector-chip` | `CHIP-R08` |

None of these packages has unsafe code or allocates. `kyto-link` and
`injector-logic` depend on no package from crates.io, and `injector-chip` only on
the USB stack and its traits.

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

## What the libraries get wrong

The image of the key injector uses `embassy-rp` 0.10.0 and `embassy-usb` 0.6.0.
Where they are wrong for it, `firmware/injector-chip` does the thing itself. A
change of either version looks at every row again. The tests run on the host
against a chip of which only the registers are there: they show what is written,
in which order and what is made of what is read. That the chip then does what its
manual says is among the [open obligations](#open-obligations).

| What is wrong | Where | What is done | Tests in `firmware/injector-chip/tests/` |
| --- | --- | --- | --- |
| `Driver::new` clears the register that keeps five corrections of the USB controller on, and the trim of the pull-downs of the data lines (datasheet, sections 12.7.2 and 12.7.5) | `embassy-rp`: `src/usb.rs`, lines 115 to 121 | `tune` writes both again before the pull-up goes on; both are read back before that, and in every pass of the main loop while it is on | `the_tuning_that_the_library_clears_is_put_back`, `a_controller_that_is_not_as_it_was_set_is_a_fault` |
| The watchdog resets the parts whose bits those are on the RP2040, both when it runs out and when it is asked to | `embassy-rp`: `src/watchdog.rs`, lines 74 to 79 and 120 to 128 | `watchdog::start` and `watchdog::reset` set the whole scope; the main loop reads it back in every pass | `the_watchdog_runs_only_with_its_whole_scope`, `a_watchdog_that_is_not_as_it_was_set_is_a_fault`, `a_reset_that_is_asked_for_has_the_whole_scope` |
| A halt of the endpoint lets a report that waits go out, and the endpoint does not begin again with DATA0 after it, so the board drops the next report. A report that is written during a halt ends it | `embassy-rp`: `src/usb.rs`, lines 431 to 454 and 635 to 646 | `Bus` takes the report away first and sets the data packet; a halt counts as the loss of the configuration, during which none is written | `a_halt_drops_the_report_and_begins_again_with_data0`, `what_the_board_asks_for_is_done_even_when_the_controller_is_stuck`, `a_buffer_that_something_else_emptied_is_not_a_report_that_was_taken` |
| `Driver::new` writes only zeros, and what the controller took for a bus reset while the pull-up was off is cleared by a one: it comes as a reset by the board just after the connection | `embassy-rp`: `src/usb.rs`, lines 115 to 121 and 393 to 412 | `Connected::new` clears it | `what_the_controller_saw_before_the_pull_up_was_on_is_not_the_board`, `the_time_before_the_connection_does_not_count` |
| A configuration writes the buffer of the endpoint also while the controller sends it, and what the controller writes there afterwards can undo that the endpoint begins with DATA0 | `embassy-rp`: `src/usb.rs`, lines 468 to 482 | `Bus` makes the controller leave the endpoint alone first | `a_configuration_begins_with_data0_also_while_a_report_goes_out`, `what_the_board_asks_for_is_done_even_when_the_controller_is_stuck` |
| A suspension from before a bus reset is reported after it, and the USB stack then answers nothing | `embassy-rp`: `src/usb.rs`, lines 374 to 418 | `Bus` keeps suspensions to itself | `a_suspended_bus_does_not_reach_the_usb_stack`, `a_driver_that_reports_a_suspension_forever_lets_the_others_run` |
| A control transfer that the board gives up, by another one or by a bus reset, is waited for without an end, and what was ready for it goes out as the answer to the next one | `embassy-rp`: `src/usb.rs`, lines 712 to 721, 757 to 766 and 806 to 814 | `Control` ends it, and `board_went_on` keeps back what was ready, in the interrupt | `a_transfer_ends_when_the_board_starts_another_or_resets_the_bus`, `a_transfer_that_ended_just_before_the_next_one_is_done`, `what_waits_is_kept_back_while_the_controller_leaves_it_alone`, `the_interrupt_for_the_next_request_is_on_during_a_transfer` |
| The HID class keeps the boot protocol over a bus reset, and accepts a repetition of reports that it does not do | `embassy-usb`: `src/class/hid.rs` | `device` has its own requests | `a_bus_reset_brings_the_report_protocol_back`, `what_would_send_keys_without_a_word_is_refused` |

Two more are put right in the image itself, `firmware/injector/src/serial.rs`, which
has no tests:

- `init` of `embassy-rp` resets the parts of the bits 0 to 24 and waits for
  them, which are all that the RP2040 has (`src/reset.rs`, line 5;
  `src/clocks.rs`, lines 975 to 984 and 1313). On this chip the bits 25 to 28
  are parts too, and UART0 and the USB controller are among them. A reset of the
  processor alone would leave UART0 with the bytes from before, and nobody would
  wait until either is out of its reset. The image resets UART0 and waits for
  it. `pullup::off` waits for the USB controller, before `init`.
- The driver of the serial line turns the pull-up and the hysteresis of the pin for
  the received bytes off (`src/uart/mod.rs`, lines 931 to 935). Without an adapter
  on the pin, noise would come in as bytes. The image turns both on again.

These are left as they are:

- `embassy-usb` answers GET_STATUS as if the keyboard drew its power from the bus,
  while its descriptor says that it does not.
- It describes itself to a board that asks how it would work at another speed
  (DEVICE_QUALIFIER), which a device with one speed refuses (USB 2.0, section
  9.6.2).
- It carries out a SET_INTERFACE without a configuration, which a device refuses
  (section 9.4.10). The injector then says `configured`.
- It neither answers nor refuses a request for no bytes. The board gives it up.
- It lets a board turn on that the keyboard may wake it, which its descriptor says
  it cannot, and it accepts requests to halt or ask for an endpoint that is not
  there. The keyboard wakes no board, and has only the one endpoint.
- `embassy-rp` clears the sign of a SETUP packet after it read the packet
  (`src/usb.rs`, lines 682 to 686). One that comes in between, in less than a
  microsecond, is lost: the library answers the request before it, and the board
  takes that for the answer to its new one.
- It never clears the sign that the bus was suspended or went on again, unless the
  bus is still suspended when it looks (`src/usb.rs`, lines 415 to 425). After a
  suspension the interrupt of the USB controller so comes once for each time that
  the library looks. That costs time and changes nothing else.

The image relies on one thing more: the library's handler of the USB interrupt
turns off the interrupt that it was called for and leaves its sign in the
controller (`embassy-rp`: `src/usb.rs`, lines 274 to 290). So what the controller
saw before the keyboard was connected is still there for `Connected::new` to clear,
and brings the handler back only once.

## Requirement tests

**Kind** is `negative` when the test gives a case that breaks the requirement or
tempts the code to, and `positive` when it shows only cases that keep it. A test
of the workspace, `firmware/injector-logic/tests/contract.rs`, checks this table
against the requirements and the tests, and that the tests of the table above are
there.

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
| [INJ-R14](requirements.md#inj-r14) | `a_main_loop_that_hangs_is_seen_before_the_watchdog_ends_it` | `firmware/injector-logic/tests/watch.rs` | negative |
| [INJ-R14](requirements.md#inj-r14) | `a_main_loop_that_runs_between_two_looks_never_hangs` | `firmware/injector-logic/tests/watch.rs` | positive |
| [CHIP-R01](requirements.md#chip-r01) | `it_is_off_after_every_start_until_the_driver_starts` | `firmware/injector-chip/tests/pullup.rs` | negative |
| [CHIP-R01](requirements.md#chip-r01) | `every_register_is_at_its_address` | `firmware/injector-chip/tests/registers.rs` | positive |
| [CHIP-R01](requirements.md#chip-r01) | `every_way_to_turn_it_on_is_taken_back` | `firmware/injector-chip/tests/pullup.rs` | negative |
| [CHIP-R01](requirements.md#chip-r01) | `turning_it_off_never_turns_it_on_for_a_moment` | `firmware/injector-chip/tests/pullup.rs` | negative |
| [CHIP-R01](requirements.md#chip-r01) | `it_can_be_turned_off_again_and_in_the_middle_of_that` | `firmware/injector-chip/tests/pullup.rs` | negative |
| [CHIP-R01](requirements.md#chip-r01) | `it_does_not_wait_forever` | `firmware/injector-chip/tests/pullup.rs` | negative |
| [CHIP-R01](requirements.md#chip-r01) | `what_cannot_be_told_counts_as_on` | `firmware/injector-chip/tests/pullup.rs` | negative |
| [CHIP-R01](requirements.md#chip-r01) | `a_controller_that_stays_in_its_reset_is_left_alone` | `firmware/injector-chip/tests/pullup.rs` | negative |
| [CHIP-R01](requirements.md#chip-r01) | `a_clock_that_does_not_stop_keeps_its_source` | `firmware/injector-chip/tests/pullup.rs` | negative |
| [CHIP-R01](requirements.md#chip-r01) | `only_the_start_of_the_driver_turns_it_on` | `firmware/injector-chip/tests/pullup.rs` | negative |
| [CHIP-R01](requirements.md#chip-r01) | `a_device_that_goes_on_after_it_was_turned_off_does_not_turn_it_on` | `firmware/injector-chip/tests/pullup.rs` | negative |
| [CHIP-R02](requirements.md#chip-r02) | `a_report_is_taken_when_the_controller_gives_its_buffer_back` | `firmware/injector-chip/tests/usb.rs` | positive |
| [CHIP-R02](requirements.md#chip-r02) | `a_buffer_that_something_else_emptied_is_not_a_report_that_was_taken` | `firmware/injector-chip/tests/usb.rs` | negative |
| [CHIP-R02](requirements.md#chip-r02) | `a_bus_reset_ends_what_came_before_it` | `firmware/injector-chip/tests/usb.rs` | negative |
| [CHIP-R02](requirements.md#chip-r02) | `a_bus_reset_that_the_image_has_not_heard_of_disturbs_the_report` | `firmware/injector-chip/tests/usb.rs` | negative |
| [CHIP-R02](requirements.md#chip-r02) | `a_report_that_the_board_takes_gets_its_time` | `firmware/injector-chip/tests/connected.rs` | positive |
| [CHIP-R02](requirements.md#chip-r02) | `what_the_board_does_ends_the_report_without_a_word_on_it` | `firmware/injector-chip/tests/connected.rs` | negative |
| [CHIP-R02](requirements.md#chip-r02) | `a_report_that_was_taken_before_the_board_went_on_is_not_known_to_be_taken` | `firmware/injector-chip/tests/connected.rs` | negative |
| [CHIP-R03](requirements.md#chip-r03) | `a_report_is_taken_back_while_the_controller_leaves_it_alone` | `firmware/injector-chip/tests/usb.rs` | positive |
| [CHIP-R03](requirements.md#chip-r03) | `a_report_that_the_board_takes_at_the_last_moment_is_taken` | `firmware/injector-chip/tests/usb.rs` | negative |
| [CHIP-R03](requirements.md#chip-r03) | `a_missing_acknowledgment_counts_from_the_report_on` | `firmware/injector-chip/tests/usb.rs` | negative |
| [CHIP-R03](requirements.md#chip-r03) | `a_controller_that_does_not_leave_the_report_alone_is_stuck` | `firmware/injector-chip/tests/usb.rs` | negative |
| [CHIP-R03](requirements.md#chip-r03) | `what_the_controller_said_the_last_time_does_not_count` | `firmware/injector-chip/tests/usb.rs` | negative |
| [CHIP-R03](requirements.md#chip-r03) | `a_report_that_is_taken_back_was_not_taken` | `firmware/injector-chip/tests/connected.rs` | negative |
| [CHIP-R03](requirements.md#chip-r03) | `a_controller_that_does_not_do_its_part_is_a_fault` | `firmware/injector-chip/tests/connected.rs` | negative |
| [CHIP-R03](requirements.md#chip-r03) | `a_configuration_begins_with_data0_also_while_a_report_goes_out` | `firmware/injector-chip/tests/usb.rs` | negative |
| [CHIP-R03](requirements.md#chip-r03) | `a_halt_drops_the_report_and_begins_again_with_data0` | `firmware/injector-chip/tests/usb.rs` | negative |
| [CHIP-R03](requirements.md#chip-r03) | `the_end_of_a_halt_configures_no_keyboard_that_has_no_configuration` | `firmware/injector-chip/tests/usb.rs` | negative |
| [CHIP-R03](requirements.md#chip-r03) | `no_report_is_written_after_a_bus_reset_that_the_library_has_not_seen` | `firmware/injector-chip/tests/usb.rs` | negative |
| [CHIP-R04](requirements.md#chip-r04) | `the_tuning_that_the_library_clears_is_put_back` | `firmware/injector-chip/tests/usb.rs` | negative |
| [CHIP-R04](requirements.md#chip-r04) | `a_controller_that_is_not_as_it_was_set_is_a_fault` | `firmware/injector-chip/tests/usb.rs` | negative |
| [CHIP-R04](requirements.md#chip-r04) | `the_watchdog_runs_only_with_its_whole_scope` | `firmware/injector-chip/tests/watchdog.rs` | negative |
| [CHIP-R04](requirements.md#chip-r04) | `a_watchdog_that_is_not_as_it_was_set_is_a_fault` | `firmware/injector-chip/tests/watchdog.rs` | negative |
| [CHIP-R05](requirements.md#chip-r05) | `started_is_said_only_after_the_pull_up_was_turned_off` | `firmware/injector-chip/tests/start.rs` | negative |
| [CHIP-R05](requirements.md#chip-r05) | `the_pull_up_is_turned_off_before_all_else` | `firmware/injector-chip/tests/start.rs` | negative |
| [CHIP-R05](requirements.md#chip-r05) | `the_pull_up_is_off_before_the_chip_restarts` | `firmware/injector-chip/tests/start.rs` | negative |
| [CHIP-R05](requirements.md#chip-r05) | `a_reset_that_is_asked_for_has_the_whole_scope` | `firmware/injector-chip/tests/watchdog.rs` | negative |
| [CHIP-R05](requirements.md#chip-r05) | `a_reset_by_the_watchdog_counts_on` | `firmware/injector-chip/tests/start.rs` | negative |
| [CHIP-R05](requirements.md#chip-r05) | `the_boot_rom_is_not_the_watchdog` | `firmware/injector-chip/tests/start.rs` | negative |
| [CHIP-R06](requirements.md#chip-r06) | `the_bus_runs_while_its_frames_are_counted` | `firmware/injector-chip/tests/usb.rs` | negative |
| [CHIP-R06](requirements.md#chip-r06) | `the_time_before_the_connection_does_not_count` | `firmware/injector-chip/tests/connected.rs` | negative |
| [CHIP-R07](requirements.md#chip-r07) | `what_would_send_keys_without_a_word_is_refused` | `firmware/injector-chip/tests/device.rs` | negative |
| [CHIP-R08](requirements.md#chip-r08) | `a_transfer_ends_when_the_board_starts_another_or_resets_the_bus` | `firmware/injector-chip/tests/control.rs` | negative |
| [CHIP-R08](requirements.md#chip-r08) | `nothing_is_handed_over_for_a_transfer_that_is_over` | `firmware/injector-chip/tests/control.rs` | negative |
| [CHIP-R08](requirements.md#chip-r08) | `what_waits_is_kept_back_while_the_controller_leaves_it_alone` | `firmware/injector-chip/tests/control.rs` | negative |
| [CHIP-R08](requirements.md#chip-r08) | `the_interrupt_for_the_next_request_is_on_during_a_transfer` | `firmware/injector-chip/tests/control.rs` | negative |

The fuzz tests run in CI with every change: 1,000,000 lines, half of them for
each direction, and 200,000 sequences of at most 64 steps. The lines start most
often from a right frame, whose packet is changed and gets a new CRC. The
sequences run against a model of the chip and the board that keeps to the
rules above. At least 50,000 of them give a report to the board, which the test
counts.

## Open obligations

- The image has not run on a chip, and `firmware/injector` has no tests, because
  its program is empty on the host. Only reading it shows that it carries out
  what the decisions ask for in the order of the rules, gives them the events,
  the frames, the faults and the time of each pass in this order, makes a pass
  at least every millisecond, feeds the watchdog and says that the main loop
  runs, and sets the controller up before it is connected (`image.rs`); that the
  timer calls the watch on the main loop, that the interrupt of the USB
  controller keeps back what the board does not wait for, that interrupts are
  off and nothing runs on once a run ends (`board.rs`); that a register is read
  and written at its address, and that a wait lasts as many cycles as it was
  told to (`registers.rs`); that the bytes of the serial line are moved, one
  frame after the other (`serial.rs`); and that the digest is taken over the
  whole image (`identity.rs`).
- The tests of `firmware/injector-chip` take the manual at its word. That a chip
  does what they expect of its registers has to be seen on one: that the tuning
  and the scope of the watchdog hold, that a report can be taken back and what the
  controller says when an acknowledgment does not arrive; that a reset by the
  watchdog leaves the scratch registers, of which the datasheet says both (sections
  7.3.1 and 12.9.5); and that the watchdog on the state machine of the USB
  controller stays quiet on a bus that is reset or suspended, since the datasheet
  names neither its clock nor whether that counts as idle.
- That the interrupt keeps an answer back before the board asks for the next one:
  it has a few microseconds after the packet of the new request, also when its code
  is not in the cache and has to come from the flash first.
- No time has been measured: how late the word on a report is, how long the
  injector takes from a reset until the pull-up is off, how long a board needs to
  see that the keyboard went away, and how much of the 500 ms of the watchdog goes
  by at a start until the main loop feeds it for the first time, with the digest
  of the image worked out before.
- The timer that watches the main loop interrupts no other interrupt, since all
  have the same priority, and no section with the interrupts off. What hangs there
  is ended only by the watchdog.
- That a board finds the keyboard, takes its reports, and takes a key as
  released when it was told so, has not been seen on a board.
- Whether the pull-up stays on when the watchdog runs out, until the firmware runs
  again, and for how long; [what to measure](injector.md#what-to-measure-before-a-board-is-connected)
  shows it. The datasheet (release 9) names what clears the latches between the
  registers and the pins, and the watchdog is not among it (sections 7.3.1 and
  9.7), and the bit that closes those of the USB pins is one after a reset (section
  12.7.2.2.1). From this we conclude that the pins can keep what they had. It does
  not say so, nor in which state they would be held. The firmware takes the worse
  case, and a program on the host has to as well.
