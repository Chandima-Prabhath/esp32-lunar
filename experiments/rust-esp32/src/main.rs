#![no_std]
#![no_main]

use esp_hal::main;
use esp_println::println;

// Emit the ESP-IDF-compatible application descriptor and link in the
// bootloader support crate's memory/linker scripts.
esp_bootloader_esp_idf::esp_app_desc!();

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    println!("PANIC: {info}");
    loop {
        core::hint::spin_loop();
    }
}

#[main]
fn main() -> ! {
    let _peripherals = esp_hal::init(esp_hal::Config::default());

    println!("ESP32 Lunar Rust experiment");
    println!("Target: classic ESP32, silicon revision >= 3.0");
    println!("Stage 0: HAL startup and UART diagnostics");

    loop {
        // Keep the baseline application idle. Wi-Fi and HTTP are added only
        // after this minimal image is proven to boot reliably.
        core::hint::spin_loop();
    }
}
