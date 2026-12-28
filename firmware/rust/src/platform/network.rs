//! ESP32-family Wi-Fi and IPv4 network adapter.
//!
//! Product code receives an Embassy network Stack and does not configure
//! esp-radio, the RTOS timer, radio credentials, DHCP or chip peripherals.

use embassy_executor::Spawner;
use embassy_net::{Runner, Stack, StackResources};
use embassy_time::{Duration, Timer};
use esp_hal::{
    peripherals::{TIMG0, WIFI},
    rng::Rng,
    timer::timg::TimerGroup,
};
use esp_radio::wifi::{
    AuthenticationMethodConfig, Config as WifiConfig, ControllerConfig, Interface,
    WifiController, sta::StationConfig,
};
use lunar_core::{DeviceConfig, ReconnectBackoff, health::StartupMilestone};
use crate::platform::health;
use static_cell::StaticCell;

static STACK_RESOURCES: StaticCell<StackResources<4>> = StaticCell::new();

// Conservative always-on lamp profile. Six static RX buffers match the
// default six-frame AMPDU receive window; dynamic queues are capped at eight.
const WIFI_STATIC_RX_BUFFER_COUNT: u8 = 6;
const WIFI_DYNAMIC_RX_BUFFER_COUNT: u16 = 8;
const WIFI_RX_QUEUE_SIZE: usize = 8;
const WIFI_DYNAMIC_TX_BUFFER_COUNT: u16 = 8;
const WIFI_TX_QUEUE_SIZE: usize = 8;

const _: () = assert!(WIFI_DYNAMIC_RX_BUFFER_COUNT >= WIFI_STATIC_RX_BUFFER_COUNT as u16);
const _: () = assert!(WIFI_RX_QUEUE_SIZE <= WIFI_DYNAMIC_RX_BUFFER_COUNT as usize);
const _: () = assert!(WIFI_TX_QUEUE_SIZE <= WIFI_DYNAMIC_TX_BUFFER_COUNT as usize);

fn report_heap(stage: &str) {
    let stats = esp_alloc::HEAP.stats();
    crate::log_info_auto!("network", 
        "HEAP {stage}: size={} used={} free={} max_used={}",
        stats.size,
        stats.current_usage,
        stats.size.saturating_sub(stats.current_usage),
        stats.max_usage
    );
}


/// Start the RTOS, configure the station radio, and spawn the bounded
/// connection, DHCP/network-monitor and Embassy runner tasks.
pub fn start(
    wifi: WIFI<'static>,
    timg0: TIMG0<'static>,
    spawner: Spawner,
    settings: &DeviceConfig,
) -> Stack<'static> {
    let station_config = WifiConfig::Station(
        StationConfig::default()
            .with_ssid(settings.ssid_str().try_into().unwrap_or_else(|_| panic!("Saved Wi-Fi SSID is invalid")))
            .with_authentication(AuthenticationMethodConfig::Wpa2Personal(
                settings.password_str().try_into().unwrap_or_else(|_| panic!("Saved Wi-Fi password is invalid")),
            )),
    );

    // The RTOS scheduler must be running before esp-radio is initialized.
    let timer_group = TimerGroup::new(timg0);
    esp_rtos::start(timer_group.timer0);
    crate::log_info_auto!("network", "RTOS scheduler started");

    let wifi_interface = Interface::station();
    let controller_config = ControllerConfig::default()
        .with_static_rx_buf_num(WIFI_STATIC_RX_BUFFER_COUNT)
        .with_dynamic_rx_buf_num(WIFI_DYNAMIC_RX_BUFFER_COUNT)
        .with_rx_queue_size(WIFI_RX_QUEUE_SIZE)
        .with_dynamic_tx_buf_num(WIFI_DYNAMIC_TX_BUFFER_COUNT)
        .with_tx_queue_size(WIFI_TX_QUEUE_SIZE)
        .with_initial_config(station_config);

    crate::log_info_auto!(
        "network",
        "Wi-Fi buffers: static_rx={} dynamic_rx={} rx_queue={} dynamic_tx={} tx_queue={}",
        WIFI_STATIC_RX_BUFFER_COUNT,
        WIFI_DYNAMIC_RX_BUFFER_COUNT,
        WIFI_RX_QUEUE_SIZE,
        WIFI_DYNAMIC_TX_BUFFER_COUNT,
        WIFI_TX_QUEUE_SIZE
    );

    crate::log_info_auto!("network", "Initializing Wi-Fi station...");
    let mut controller = WifiController::new(wifi, controller_config)
        .unwrap_or_else(|error| panic!("Wi-Fi initialization failed: {error:?}"));
    crate::log_info_auto!("network", "Wi-Fi station initialized");
    health::mark(StartupMilestone::WifiRadioInitialized);
    report_heap("after Wi-Fi initialization");

    // Discovery scans are intentionally excluded from the normal boot path.
    // Station association uses the configured SSID directly; this avoids
    // delaying reconnection and avoids depending on inconsistent scan results.

    // DHCP, DNS, control and OTA each need a socket slot. The network stack itself is
    // statically provisioned; no unbounded socket or packet allocation.
    let net_config = embassy_net::Config::dhcpv4(Default::default());
    let rng = Rng::new();
    let seed = (rng.random() as u64) << 32 | rng.random() as u64;
    let resources = STACK_RESOURCES.init(StackResources::<4>::new());
    let (stack, runner) = embassy_net::new(wifi_interface, net_config, resources, seed);

    spawner.spawn(net_task(runner).unwrap());
    spawner.spawn(connection_task(controller).unwrap());
    spawner.spawn(network_monitor(stack).unwrap());

    stack
}

#[embassy_executor::task]
async fn net_task(mut runner: Runner<'static, Interface>) {
    health::mark(StartupMilestone::NetworkRunnerStarted);
    runner.run().await;
}

#[embassy_executor::task]
async fn connection_task(mut controller: WifiController<'static>) {
    health::mark(StartupMilestone::ConnectionSupervisorStarted);
    // Exponential backoff prevents repeated association failures from causing
    // a tight retry loop. A connection must survive 60 seconds before the
    // backoff is reset.
    let mut backoff = ReconnectBackoff::new();

    loop {
        crate::platform::status_led::set_mode(crate::platform::status_led::Mode::WifiConnecting);
        crate::log_info_auto!("network", "Connecting to the configured access point...");
        match controller.connect_async().await {
            Ok(info) => {
                // Do not log the configured SSID; network identity is
                // customer configuration and is not needed for diagnostics.
                crate::log_info_auto!("network", "Wi-Fi connected on channel {}", info.channel);
                match controller.rssi() {
                    Ok(rssi) => crate::log_debug_auto!("network", "Wi-Fi RSSI: {rssi} dBm"),
                    Err(error) => crate::log_warn_auto!("network", "RSSI unavailable: {error:?}"),
                }

                match embassy_time::with_timeout(
                    Duration::from_secs(60),
                    controller.wait_for_disconnect_async(),
                )
                .await
                {
                    Ok(Ok(info)) => crate::log_info_auto!("network", 
                        "Wi-Fi disconnected: reason={:?}, last_rssi={} dBm",
                        info.reason, info.rssi
                    ),
                    Ok(Err(error)) => crate::log_warn_auto!("network", "Disconnect wait ended: {error:?}"),
                    Err(_) => {
                        crate::log_info_auto!("network", "Wi-Fi connection stable for 60 seconds; retry backoff reset.");
                        backoff.reset_after_stable_connection();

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
                                    crate::log_info_auto!("network", 
                                        "Wi-Fi disconnected: reason={:?}, last_rssi={} dBm",
                                        info.reason, info.rssi
                                    );
                                    break;
                                }
                                Ok(Err(error)) => {
                                    crate::log_warn_auto!("network", "Disconnect wait ended: {error:?}");
                                    break;
                                }
                                Err(_) => {
                                    match controller.rssi() {
                                        Ok(rssi) => crate::log_debug_auto!("network", "Wi-Fi remains connected; RSSI: {rssi} dBm"),
                                        Err(error) => crate::log_debug_auto!("network", "Wi-Fi remains connected; RSSI unavailable: {error:?}"),
                                    }
                                }
                            }
                        }
                    }
                }
            }
            Err(error) => crate::log_warn_auto!("network", "Wi-Fi connection failed: {error:?}"),
        }

        let retry_delay_secs = backoff.delay_seconds();
        crate::log_warn_auto!("network", "Retrying station connection in {retry_delay_secs} seconds...");
        Timer::after(Duration::from_secs(retry_delay_secs as u64)).await;
        backoff.record_failure();
    }
}

#[embassy_executor::task]
async fn network_monitor(stack: Stack<'static>) {
    health::mark(StartupMilestone::NetworkMonitorStarted);
    loop {
        match embassy_time::with_timeout(
            Duration::from_secs(30),
            stack.wait_config_up(),
        )
        .await
        {
            Ok(()) => {
                crate::platform::status_led::set_mode(crate::platform::status_led::Mode::Ready);
                if let Some(config) = stack.config_v4() {
                    crate::log_info_auto!("network", "DHCP IPv4 configuration acquired: {config:?}");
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
                            crate::platform::status_led::set_mode(crate::platform::status_led::Mode::WifiConnecting);
                            crate::log_warn_auto!("network", "DHCP configuration lost; waiting for network recovery.");
                            break;
                        }
                        Err(_) => {
                            crate::log_debug_auto!("network", 
                                "Network remains configured (Wi-Fi link up: {}).",
                                stack.is_link_up()
                            );
                            if let Some(config) = stack.config_v4() {
                                crate::log_debug_auto!("network", "Current IPv4 configuration: {config:?}");
                            }
                            report_heap("network steady-state");
                        }
                    }
                }
            }
            Err(_) => crate::log_warn_auto!("network", 
                "DHCP still pending after 30 seconds (Wi-Fi link up: {}).",
                stack.is_link_up()
            ),
        }
    }
}
