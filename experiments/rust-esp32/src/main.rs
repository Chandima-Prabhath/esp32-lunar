#![no_std]
#![feature(asm_experimental_arch)]
#![no_main]

use core::str;

use embassy_executor::Spawner;
use embassy_net::{Runner, Stack, StackResources};
use embassy_time::{Duration, Timer};
use esp_hal::{
    Blocking,
    clock::CpuClock,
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

esp_bootloader_esp_idf::esp_app_desc!();

static STACK_RESOURCES: StaticCell<StackResources<2>> = StaticCell::new();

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

    // UART0 RX is the standard serial-console input on the classic ESP32
    // development board (GPIO3). The existing esp-println output remains on
    // UART0 TX. The monitor must stay interactive to enter credentials.
    let mut serial = Uart::new(peripherals.UART0, UartConfig::default())
        .unwrap_or_else(|error| panic!("UART initialization failed: {error:?}"))
        .with_rx(peripherals.GPIO3);

    // Wi-Fi's driver and scheduler require dynamic memory. Reclaim the
    // dedicated uninitialized RAM region and add a second bounded heap.
    esp_alloc::heap_allocator!(#[ram(reclaimed)] size: 64 * 1024);
    esp_alloc::heap_allocator!(size: 36 * 1024);

    println!("ESP32 Lunar Rust experiment");
    println!("Target: classic ESP32, silicon revision >= 3.0");
    println!("Stage 3: runtime Wi-Fi provisioning, station connection and DHCP");
    println!("CPU clock: 80 MHz");
    report_heap("after allocator initialization");

    println!("Runtime Wi-Fi credentials are entered over the USB serial console.");
    println!("Input is not echoed by this firmware and credentials are never logged.");
    let mut ssid_buffer = [0u8; 32];
    let ssid_len = read_serial_line(&mut serial, "Wi-Fi SSID (maximum 32 bytes):", &mut ssid_buffer);
    let ssid = str::from_utf8(&ssid_buffer[..ssid_len])
        .unwrap_or_else(|_| panic!("SSID must be valid UTF-8"));

    let mut password_buffer = [0u8; 63];
    let password_len = read_serial_line(
        &mut serial,
        "Wi-Fi WPA2 password (8-63 bytes; input is not echoed):",
        &mut password_buffer,
    );
    if !(8..=63).contains(&password_len) {
        panic!("WPA2 password must contain 8 to 63 bytes");
    }
    let password = str::from_utf8(&password_buffer[..password_len])
        .unwrap_or_else(|_| panic!("Password must be valid UTF-8"));

    let station_config = WifiConfig::Station(
        StationConfig::default()
            .with_ssid(
                ssid.try_into()
                    .unwrap_or_else(|_| panic!("Invalid Wi-Fi SSID")),
            )
            .with_authentication(AuthenticationMethodConfig::Wpa2Personal(
                password
                    .try_into()
                    .unwrap_or_else(|_| panic!("Invalid WPA2 password")),
            )),
    );

    // Clear the temporary input buffers after the driver configuration has
    // taken its own bounded copy. No credential is persisted to flash.
    clear_buffer(&mut ssid_buffer);
    clear_buffer(&mut password_buffer);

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

    // Keep discovery bounded. The scan is a bring-up diagnostic, not a
    // required part of the eventual customer boot path.
    println!("Scanning for nearby 2.4 GHz access points (maximum 16)...");
    let scan_config = ScanConfig::default().with_max(16);
    match controller.scan_async(&scan_config).await {
        Ok(access_points) => {
            println!("Wi-Fi scan complete: {} access point(s)", access_points.len());
            for (index, access_point) in access_points.iter().enumerate() {
                println!("  [{}] {:?}", index + 1, access_point);
            }
            drop(access_points);
        }
        Err(error) => println!("Wi-Fi scan failed: {error:?}"),
    }
    report_heap("after Wi-Fi scan");

    // DHCP and DNS each need one socket slot. The network stack itself is
    // statically provisioned; no unbounded socket or packet allocation.
    let net_config = embassy_net::Config::dhcpv4(Default::default());
    let rng = Rng::new();
    let seed = (rng.random() as u64) << 32 | rng.random() as u64;
    let resources = STACK_RESOURCES.init(StackResources::<2>::new());
    let (stack, runner) = embassy_net::new(wifi_interface, net_config, resources, seed);

    spawner
        .spawn(net_task(runner).unwrap())
        .unwrap_or_else(|_| panic!("Could not start network stack task"));
    spawner
        .spawn(connection_task(controller).unwrap())
        .unwrap_or_else(|_| panic!("Could not start Wi-Fi connection task"));
    spawner
        .spawn(network_monitor(stack).unwrap())
        .unwrap_or_else(|_| panic!("Could not start network monitor task"));

    println!("Station connection and DHCP tasks started.");
    println!("The monitor will report association, RSSI, DHCP address, gateway and DNS.");
    println!("Credentials are held only in RAM for this boot; reboot to provision again.");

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

                match controller.wait_for_disconnect_async().await {
                    Ok(info) => println!(
                        "Wi-Fi disconnected: reason={:?}, last_rssi={} dBm",
                        info.reason, info.rssi
                    ),
                    Err(error) => println!("Disconnect wait ended: {error:?}"),
                }
            }
            Err(error) => println!("Wi-Fi connection failed: {error:?}"),
        }

        println!("Retrying station connection in 5 seconds...");
        Timer::after(Duration::from_secs(5)).await;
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
                stack.wait_config_down().await;
                println!("DHCP configuration lost; waiting for network recovery.");
            }
            Err(_) => println!(
                "DHCP still pending after 30 seconds (Wi-Fi link up: {}).",
                stack.is_link_up()
            ),
        }
    }
}
