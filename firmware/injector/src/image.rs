//! The main loop.

use embassy_executor::Spawner;
use embassy_time::{Duration, Timer};

use crate::board;

/// How long the main loop may hang before the watchdog resets the chip.
const WATCHDOG: Duration = Duration::from_millis(500);

/// How often the main loop feeds the watchdog.
const FEED: Duration = Duration::from_millis(100);

#[embassy_executor::main]
async fn main(_spawner: Spawner) {
    let peripherals = embassy_rp::init(embassy_rp::config::Config::default());
    let mut watchdog = board::start_watchdog(peripherals.WATCHDOG, WATCHDOG);
    loop {
        Timer::after(FEED).await;
        watchdog.feed(WATCHDOG);
    }
}
