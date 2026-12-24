//! The watch on the main loop.

use injector_logic::{HANG_US, LOOKS, MainLoop, WATCHDOG_US};

#[test]
fn a_main_loop_that_hangs_is_seen_before_the_watchdog_ends_it() {
    let main_loop = MainLoop::new();
    let look_us = 1_000_000 / u64::from(LOOKS);
    for _ in 0..3 {
        main_loop.runs();
        // The first look can come right after it ran.
        for look in 0..10 {
            assert!(!main_loop.hangs(), "{look}");
        }
    }
    assert!(main_loop.hangs());
    // It stays so until the main loop runs again.
    assert!(main_loop.hangs());
    main_loop.runs();
    assert!(!main_loop.hangs());
    // From 100 to 110 ms after it ran.
    assert_eq!((look_us, HANG_US), (10_000, 110_000));
    const { assert!(HANG_US < WATCHDOG_US) };
}

#[test]
fn a_main_loop_that_runs_between_two_looks_never_hangs() {
    let main_loop = MainLoop::default();
    for _ in 0..1_000 {
        main_loop.runs();
        assert!(!main_loop.hangs());
    }
}
