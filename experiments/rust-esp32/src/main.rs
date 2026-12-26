#![no_std]
#![feature(asm_experimental_arch)]
#![no_main]

use embassy_executor::Spawner;
use esp_hal::{clock::CpuClock, ram, timer::timg::TimerGroup};
use esp_println::println;

esp_bootloader_esp_idf::esp_app_desc!();

#[inline(always)]
fn idle_until_interrupt() {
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

fn report_heap(stage: &str) {
    let stats = esp_alloc::HEAP.stats();
    println!(
        "HEAP {stage}: size={} used={} free={} max_used={}",
        stats.size,
        stats.current_usage,
        stats.size.saturating_sub(stats.current_usage),
        stats.max_usage
    );
}

#[esp_rtos::main]
async fn main(_spawner: Spawner) -> ! {
    // Keep the same conservative CPU clock as the verified Stage 1 baseline.
    let config = esp_hal::Config::default().with_cpu_clock(CpuClock::_80MHz);
    let peripherals = esp_hal::init(config);

    // Wi-Fi's driver and scheduler require dynamic memory. Reclaim the
    // dedicated uninitialized RAM region and add a second bounded heap.
    esp_alloc::heap_allocator!(#[ram(reclaimed)] size: 64 * 1024);
    esp_alloc::heap_allocator!(size: 36 * 1024);

    println!("ESP32 Lunar Rust experiment");
    println!("Target: classic ESP32, silicon revision >= 3.0");
    println!("Stage 2: Wi-Fi radio initialization and bounded network scan");
    println!("CPU clock: 80 MHz");
    report_heap("after allocator initialization");

    // The RTOS scheduler must be running before esp-radio is initialized.
    let timg0 = TimerGroup::new(peripherals.TIMG0);
    esp_rtos::start(timg0.timer0);
    println!("RTOS scheduler started");

    println!("Initializing Wi-Fi radio...");
    let (mut controller, _interfaces) =
        esp_radio::wifi::new(peripherals.WIFI, Default::default())
            .unwrap_or_else(|error| panic!("Wi-Fi initialization failed: {error:?}"));
    println!("Wi-Fi radio initialized");
    report_heap("after Wi-Fi initialization");

    // Keep the scan bounded so diagnostic discovery cannot consume
    // unbounded heap as the number of visible access points increases.
    println!("Scanning for nearby 2.4 GHz access points (maximum 16)...");
    let scan_config = esp_radio::wifi::scan::ScanConfig::default().with_max(16);
    match controller.scan_async(&scan_config).await {
        Ok(access_points) => {
            println!("Wi-Fi scan complete: {} access point(s)", access_points.len());
            for (index, access_point) in access_points.iter().enumerate() {
                println!("  [{}] {:?}", index + 1, access_point);
            }
            drop(access_points);
        }
        Err(error) => {
            println!("Wi-Fi scan failed: {error:?}");
        }
    }

    report_heap("after Wi-Fi scan");
    println!("Station association is intentionally not attempted in this build.");
    println!("No Wi-Fi credentials are embedded in this public firmware package.");
    println!("Next: secure runtime provisioning, then station connection and DHCP.");

    // Leave the radio initialized for observation; the RTOS continues to
    // service its internal work while this main task remains suspended.
    loop {
        core::future::pending::<()>().await;
    }
}
