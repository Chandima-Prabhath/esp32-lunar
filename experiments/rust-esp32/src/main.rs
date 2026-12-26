#![no_std]
#![feature(asm_experimental_arch)]
#![no_main]

use esp_hal::{clock::CpuClock, main};
use esp_println::println;

// Emit the ESP-IDF-compatible application descriptor and link in the
// bootloader support crate's memory/linker scripts.
esp_bootloader_esp_idf::esp_app_desc!();

#[inline(always)]
fn idle_until_interrupt() {
    // Xtensa's WAITI instruction suspends instruction execution until an
    // interrupt arrives. esp-hal 1.3.0 keeps its Xtensa implementation
    // internal, so use the same architectural instruction directly here.
    unsafe {
        core::arch::asm!("waiti 0");
    }
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    println!("PANIC: {info}");
    loop {
        idle_until_interrupt();
    }
}

#[main]
fn main() -> ! {
    // Start with the lowest standard ESP32 CPU frequency. This gives us a
    // conservative no-radio baseline; Wi-Fi performance will be measured
    // separately before choosing the production frequency.
    let config = esp_hal::Config::default().with_cpu_clock(CpuClock::_80MHz);
    let _peripherals = esp_hal::init(config);

    println!("ESP32 Lunar Rust experiment");
    println!("Target: classic ESP32, silicon revision >= 3.0");
    println!("Stage 1: HAL startup, 80 MHz CPU, interrupt-driven idle");
    println!("No Wi-Fi, allocator, HTTP server, OTA, or LED GPIO enabled.");

    // Avoid a permanent busy-spin while the baseline has no application work.
    // Any enabled interrupt can wake the core; later stages will add explicit
    // timer and radio event sources.
    loop {
        idle_until_interrupt();
    }
}
