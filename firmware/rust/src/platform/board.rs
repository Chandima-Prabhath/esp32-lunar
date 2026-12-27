//! Board-specific HAL setup.
//!
//! Keep chip-family support separate from actual board wiring. This module is
//! selected at compile time by the same explicit chip feature as the HAL.

use esp_hal::{
    Blocking,
    clock::CpuClock,
    peripherals::UART1,
    uart::{Config as UartConfig, Uart},
};

/// Compile-time profile identifier; must match the selected profile TOML.
#[cfg(feature = "chip-esp32")]
pub const PROFILE_ID: &str = "esp32-prototype";

/// Compile-time profile identifier; this target is for emulation only.
#[cfg(feature = "chip-esp32s3")]
pub const PROFILE_ID: &str = "esp32s3-emulator";

/// Start of the dedicated configuration data partition. The classic ESP32
/// profile defines this in its checked-in 4 MiB partition table. The S3 value
/// is used only by the emulator smoke test; no physical S3 layout is approved.
pub const CONFIG_PARTITION_OFFSET: u32 = 0x0038_0000;

/// Clock policy for the current engineering profiles.
pub fn hal_config() -> esp_hal::Config {
    esp_hal::Config::default().with_cpu_clock(CpuClock::_80MHz)
}

/// Configure the prototype's confirmed USB-UART receive route.
///
/// GPIO3 is a board-level fact for this prototype, not a general ESP32 rule.
#[cfg(feature = "chip-esp32")]
pub fn configure_console(
    uart: UART1<'static>,
    rx: esp_hal::peripherals::GPIO3<'static>,
) -> Uart<'static, Blocking> {
    Uart::new(uart, UartConfig::default())
        .unwrap_or_else(|error| panic!("UART1 initialization failed: {error:?}"))
        .with_rx(rx)
}

/// The S3 profile is emulator-only and deliberately has no assumed physical
/// RX pin. This UART instance exists only to keep the shared firmware
/// structure type-checkable; do not use it for physical provisioning.
#[cfg(feature = "chip-esp32s3")]
pub fn configure_console(uart: UART1<'static>) -> Uart<'static, Blocking> {
    Uart::new(uart, UartConfig::default())
        .unwrap_or_else(|error| panic!("UART1 initialization failed: {error:?}"))
}
