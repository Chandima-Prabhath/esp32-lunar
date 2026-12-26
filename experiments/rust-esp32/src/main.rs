#![no_std]
#![feature(asm_experimental_arch)]
#![no_main]

use core::str;

use embassy_executor::Spawner;
use embassy_net::{Runner, Stack, StackResources};
use embassy_time::{Duration, Timer};
use lunar_core::ConfigStore;
use esp_hal::{
    Blocking,
    clock::CpuClock,
    flash::{Config as FlashConfig, Flash},
    ram,
    rng::Rng,
    timer::timg::TimerGroup,
    uart::{Config as UartConfig, Uart},
};
use esp_println::println;
use esp_radio::wifi::{
    AuthenticationMethodConfig, Config as WifiConfig, ControllerConfig, Interface,
    WifiController, scan::ScanConfig, sta::StationConfig,
};
use static_cell::StaticCell;

mod control;
mod storage;

#[cfg(all(feature = "chip-esp32", feature = "chip-esp32s3"))]
compile_error!("select exactly one chip feature");
#[cfg(not(any(feature = "chip-esp32", feature = "chip-esp32s3")))]
compile_error!("select exactly one chip feature: chip-esp32 or chip-esp32s3");

#[cfg(feature = "chip-esp32")]
const TARGET_LABEL: &str = "ESP32";
#[cfg(feature = "chip-esp32s3")]
const TARGET_LABEL: &str = "ESP32-S3";

esp_bootloader_esp_idf::esp_app_desc!();

static STACK_RESOURCES: StaticCell<StackResources<3>> = StaticCell::new();
static FLASH: StaticCell<Flash<'static, Blocking>> = StaticCell::new();
static CONFIG_STORE: StaticCell<storage::FlashConfigStore> = StaticCell::new();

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

/// Clear a bounded credential buffer with volatile writes so optimization
/// cannot remove the wipe as an otherwise-unused store.
#[inline(never)]
fn clear_buffer(buffer: &mut [u8]) {
    for byte in buffer.iter_mut() {
        unsafe {
            core::ptr::write_volatile(byte, 0);
        }
    }
}

/// Read one bounded line from the USB-UART serial console without echoing it.
/// Leading CR/LF bytes are ignored so CRLF terminals work across prompts.
fn read_serial_line(
    uart: &mut Uart<'_, Blocking>,
    prompt: &str,
    buffer: &mut [u8],
) -> usize {
    println!("{prompt}");
    let mut length = 0usize;
    let mut overflow = false;

    loop {
        let mut byte = [0u8; 1];
        uart.read(&mut byte)
            .unwrap_or_else(|error| panic!("Serial input failed: {error:?}"));

        match byte[0] {
            b'\r' | b'\n' => {
                if length == 0 {
                    continue;
                }
                if overflow {
                    panic!("Input exceeded the maximum allowed length");
                }
                println!();
                return length;
            }
            8 | 127 => {
                if length > 0 {
                    length -= 1;
                    buffer[length] = 0;
                }
            }
            value => {
                if length < buffer.len() {
                    buffer[length] = value;
                    length += 1;
                } else {
                    overflow = true;
                }
            }
        }
    }
}

#[esp_rtos::main]
async fn main(spawner: Spawner) -> ! {
    let config = esp_hal::Config::default().with_cpu_clock(CpuClock::_80MHz);
    let peripherals = esp_hal::init(config);

    // Keep UART0 exclusively for esp-println diagnostics. Route the
    // USB-UART RX signal (GPIO3) to UART1 through the GPIO matrix so the
    // credential-input driver cannot reconfigure the logging peripheral.
    let mut serial = Uart::new(peripherals.UART1, UartConfig::default())
        .unwrap_or_else(|error| panic!("UART1 initialization failed: {error:?}"))
        .with_rx(peripherals.GPIO3);

    // Wi-Fi's driver and scheduler require dynamic memory. Reclaim the
    // dedicated uninitialized RAM region and add a second bounded heap.
    esp_alloc::heap_allocator!(#[ram(reclaimed)] size: 64 * 1024);
    esp_alloc::heap_allocator!(size: 36 * 1024);

    println!("ESP32 Lunar Rust experiment");
    println!("Target: {TARGET_LABEL} (selected by an explicit build feature)");
    println!("Portability foundation: shared lamp domain model with target-specific HAL selection");
    println!("CPU clock: 80 MHz");
    report_heap("after allocator initialization");

    let flash = FLASH.init(
        Flash::new(peripherals.FLASH, FlashConfig::default())
            .unwrap_or_else(|error| panic!("Flash initialization failed: {error:?}")),
    );
    let store = CONFIG_STORE.init(storage::FlashConfigStore::new(flash));
    let mut settings = match store.load() {
        Ok(Some(saved)) => { println!("Loaded saved Wi-Fi configuration and lamp settings."); saved }
        Ok(None) => { println!("No valid saved configuration; starting first-time setup."); storage::Settings::defaults() }
        Err(_) => panic!("Could not read reserved configuration sector"),
    };
    if !settings.has_wifi() {
        println!("Enter Wi-Fi credentials once; they will be saved on this device.");
        let mut ssid_buffer = [0u8; 32];
        let ssid_len = read_serial_line(&mut serial, "Wi-Fi SSID (maximum 32 bytes):", &mut ssid_buffer);
        let mut password_buffer = [0u8; 63];
        let password_len = read_serial_line(&mut serial, "Wi-Fi WPA2 password (8-63 bytes; input is not echoed):", &mut password_buffer);
        if settings.set_wifi(&ssid_buffer[..ssid_len], &password_buffer[..password_len]).is_err() {
            clear_buffer(&mut ssid_buffer);
            clear_buffer(&mut password_buffer);
            panic!("Invalid Wi-Fi credentials");
        }
        clear_buffer(&mut ssid_buffer);
        clear_buffer(&mut password_buffer);
        store.save(&settings).unwrap_or_else(|_| panic!("Could not save configuration to flash"));
        println!("Configuration saved. Future boots reconnect automatically.");
    } else {
        println!("Using saved Wi-Fi configuration; no serial input required.");
    }
    let station_config = WifiConfig::Station(
        StationConfig::default()
            .with_ssid(settings.ssid_str().try_into().unwrap_or_else(|_| panic!("Saved Wi-Fi SSID is invalid")))
            .with_authentication(AuthenticationMethodConfig::Wpa2Personal(
                settings.password_str().try_into().unwrap_or_else(|_| panic!("Saved Wi-Fi password is invalid")),
            )),
    );

    // The RTOS scheduler must be running before esp-radio is initialized.
    let timg0 = TimerGroup::new(peripherals.TIMG0);
    esp_rtos::start(timg0.timer0);
    println!("RTOS scheduler started");

    let wifi_interface = Interface::station();
    let controller_config = ControllerConfig::default().with_initial_config(station_config);

    println!("Initializing Wi-Fi station...");
    let mut controller = WifiController::new(peripherals.WIFI, controller_config)
        .unwrap_or_else(|error| panic!("Wi-Fi initialization failed: {error:?}"));
    println!("Wi-Fi station initialized");
    report_heap("after Wi-Fi initialization");

    // Discovery scans are intentionally excluded from the normal boot path.
    // Station association uses the configured SSID directly; this avoids
    // delaying reconnection and avoids depending on inconsistent scan results.

    // DHCP and DNS each need one socket slot. The network stack itself is
    // statically provisioned; no unbounded socket or packet allocation.
    let net_config = embassy_net::Config::dhcpv4(Default::default());
    let rng = Rng::new();
    let seed = (rng.random() as u64) << 32 | rng.random() as u64;
    let resources = STACK_RESOURCES.init(StackResources::<3>::new());
    let (stack, runner) = embassy_net::new(wifi_interface, net_config, resources, seed);

    spawner.spawn(net_task(runner).unwrap());
    spawner.spawn(connection_task(controller).unwrap());
    spawner.spawn(network_monitor(stack).unwrap());
    control::initialize_state(settings.power, settings.brightness, settings.scene);
    spawner.spawn(control::server(stack, store, settings).unwrap());
    spawner.spawn(control::output_task().unwrap());
    println!("Moon Lamp control server task started on TCP port 80.");

    println!("Station connection and DHCP tasks started.");
    println!("The monitor will report association, RSSI, DHCP address, gateway and DNS.");
    println!("Wi-Fi credentials and lamp settings are stored in the reserved configuration sector.");

    loop {
        core::future::pending::<()>().await;
    }
}

#[embassy_executor::task]
async fn net_task(mut runner: Runner<'static, Interface>) {
    runner.run().await;
}

#[embassy_executor::task]
async fn connection_task(mut controller: WifiController<'static>) {
    // Exponential backoff prevents repeated association failures from causing
    // a tight retry loop. A connection must survive 60 seconds before the
    // backoff is reset.
    let mut retry_delay_secs = 2u64;

    loop {
        println!("Connecting to the configured access point...");
        match controller.connect_async().await {
            Ok(info) => {
                println!(
                    "Wi-Fi connected: SSID={:?}, channel={}",
                    info.ssid, info.channel
                );
                match controller.rssi() {
                    Ok(rssi) => println!("Wi-Fi RSSI: {rssi} dBm"),
                    Err(error) => println!("RSSI unavailable: {error:?}"),
                }

                match embassy_time::with_timeout(
                    Duration::from_secs(60),
                    controller.wait_for_disconnect_async(),
                )
                .await
                {
                    Ok(Ok(info)) => println!(
                        "Wi-Fi disconnected: reason={:?}, last_rssi={} dBm",
                        info.reason, info.rssi
                    ),
                    Ok(Err(error)) => println!("Disconnect wait ended: {error:?}"),
                    Err(_) => {
                        println!("Wi-Fi connection stable for 60 seconds; retry backoff reset.");
                        retry_delay_secs = 2;

                        // Keep the same connection task responsible for the
                        // controller. Periodic telemetry is bounded and does
                        // not create additional tasks or heap allocations.
                        loop {
                            match embassy_time::with_timeout(
                                Duration::from_secs(30),
                                controller.wait_for_disconnect_async(),
                            )
                            .await
                            {
                                Ok(Ok(info)) => {
                                    println!(
                                        "Wi-Fi disconnected: reason={:?}, last_rssi={} dBm",
                                        info.reason, info.rssi
                                    );
                                    break;
                                }
                                Ok(Err(error)) => {
                                    println!("Disconnect wait ended: {error:?}");
                                    break;
                                }
                                Err(_) => {
                                    match controller.rssi() {
                                        Ok(rssi) => println!("Wi-Fi remains connected; RSSI: {rssi} dBm"),
                                        Err(error) => println!("Wi-Fi remains connected; RSSI unavailable: {error:?}"),
                                    }
                                }
                            }
                        }
                    }
                }
            }
            Err(error) => println!("Wi-Fi connection failed: {error:?}"),
        }

        println!("Retrying station connection in {retry_delay_secs} seconds...");
        Timer::after(Duration::from_secs(retry_delay_secs)).await;
        retry_delay_secs = retry_delay_secs.saturating_mul(2).min(60);
    }
}

#[embassy_executor::task]
async fn network_monitor(stack: Stack<'static>) {
    loop {
        match embassy_time::with_timeout(
            Duration::from_secs(30),
            stack.wait_config_up(),
        )
        .await
        {
            Ok(()) => {
                if let Some(config) = stack.config_v4() {
                    println!("DHCP IPv4 configuration acquired: {config:?}");
                }
                report_heap("after DHCP lease");

                // Observe the lease continuously. A timeout means the
                // configuration is still up, not that the network failed.
                loop {
                    match embassy_time::with_timeout(
                        Duration::from_secs(30),
                        stack.wait_config_down(),
                    )
                    .await
                    {
                        Ok(()) => {
                            println!("DHCP configuration lost; waiting for network recovery.");
                            break;
                        }
                        Err(_) => {
                            println!(
                                "Network remains configured (Wi-Fi link up: {}).",
                                stack.is_link_up()
                            );
                            if let Some(config) = stack.config_v4() {
                                println!("Current IPv4 configuration: {config:?}");
                            }
                            report_heap("network steady-state");
                        }
                    }
                }
            }
            Err(_) => println!(
                "DHCP still pending after 30 seconds (Wi-Fi link up: {}).",
                stack.is_link_up()
            ),
        }
    }
}
