//! Non-blocking user-visible status indication for the classic ESP32 prototype.
//!
//! GPIO mapping is isolated in platform::board. This trial uses GPIO2,
//! active-high, as requested; verify actual board wiring before production.

use core::sync::atomic::{AtomicU8, Ordering};
use embassy_time::{Duration, Timer};
use esp_hal::gpio::{Level, Output};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Mode {
    Booting = 0,
    WifiConnecting = 1,
    Ready = 2,
    Updating = 3,
    Restarting = 4,
    Error = 5,
}

static MODE: AtomicU8 = AtomicU8::new(Mode::Booting as u8);

pub fn set_mode(mode: Mode) {
    MODE.store(mode as u8, Ordering::Relaxed);
}

fn current_mode() -> Mode {
    match MODE.load(Ordering::Relaxed) {
        1 => Mode::WifiConnecting,
        2 => Mode::Ready,
        3 => Mode::Updating,
        4 => Mode::Restarting,
        5 => Mode::Error,
        _ => Mode::Booting,
    }
}

fn set_led(led: &mut Output<'static>, on: bool) {
    // Provisional common-dev-board wiring: GPIO2, active-high blue LED.
    const ACTIVE_HIGH: bool = true;
    led.set_level(if on == ACTIVE_HIGH { Level::High } else { Level::Low });
}

/// Runs alongside networking and OTA. Timer awaits yield to Embassy; no
/// busy-waiting, allocation, or blocking delays are used.
#[embassy_executor::task]
pub async fn task(mut led: Output<'static>) {
    loop {
        match current_mode() {
            Mode::Booting => {
                set_led(&mut led, true);
                Timer::after(Duration::from_millis(120)).await;
                set_led(&mut led, false);
                Timer::after(Duration::from_millis(880)).await;
            }
            Mode::WifiConnecting => {
                set_led(&mut led, true);
                Timer::after(Duration::from_millis(180)).await;
                set_led(&mut led, false);
                Timer::after(Duration::from_millis(220)).await;
            }
            Mode::Ready => {
                // Match the known-working TinyGo behavior: keep the onboard
                // LED visibly blinking while the device is operational.
                set_led(&mut led, true);
                Timer::after(Duration::from_millis(500)).await;
                set_led(&mut led, false);
                Timer::after(Duration::from_millis(500)).await;
            }
            Mode::Updating => {
                // A repeating double pulse makes a multi-minute update visible.
                set_led(&mut led, true);
                Timer::after(Duration::from_millis(100)).await;
                set_led(&mut led, false);
                Timer::after(Duration::from_millis(100)).await;
                set_led(&mut led, true);
                Timer::after(Duration::from_millis(100)).await;
                set_led(&mut led, false);
                Timer::after(Duration::from_millis(700)).await;
            }
            Mode::Restarting => {
                set_led(&mut led, true);
                Timer::after(Duration::from_millis(700)).await;
                set_led(&mut led, false);
                Timer::after(Duration::from_millis(300)).await;
            }
            Mode::Error => {
                for _ in 0..3 {
                    set_led(&mut led, true);
                    Timer::after(Duration::from_millis(140)).await;
                    set_led(&mut led, false);
                    Timer::after(Duration::from_millis(140)).await;
                }
                Timer::after(Duration::from_millis(700)).await;
            }
        }
    }
}
