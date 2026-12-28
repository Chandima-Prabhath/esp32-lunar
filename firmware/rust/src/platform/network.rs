//! ESP32-family Wi-Fi and IPv4 network adapter.
//!
//! Product code receives an Embassy network Stack and does not configure
//! esp-radio, the RTOS timer, radio credentials, DHCP or chip peripherals.

use core::{
    fmt::Write as FmtWrite,
    net::{IpAddr, Ipv4Addr, SocketAddr},
    sync::atomic::{AtomicU32, Ordering},
};

use embassy_executor::Spawner;
use embassy_net::{
    udp::{PacketMetadata, UdpSocket},
    IpAddress, Runner, Stack, StackResources,
};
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

// DHCP, DNS, control HTTP, OTA HTTP and mDNS each reserve one bounded socket.
static STACK_RESOURCES: StaticCell<StackResources<5>> = StaticCell::new();
static IPV4_ADDRESS: AtomicU32 = AtomicU32::new(0);
static DEVICE_SUFFIX: AtomicU32 = AtomicU32::new(0);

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
    let resources = STACK_RESOURCES.init(StackResources::<5>::new());
    let (stack, runner) = embassy_net::new(wifi_interface, net_config, resources, seed);

    // Derive a stable, per-device host suffix from the station MAC to avoid
    // collisions when a customer owns more than one Moon Lamp.
    let mac_bytes = stack.hardware_address().as_bytes();
    if mac_bytes.len() >= 3 {
        let end = mac_bytes.len();
        let suffix = ((mac_bytes[end - 3] as u32) << 16)
            | ((mac_bytes[end - 2] as u32) << 8)
            | mac_bytes[end - 1] as u32;
        DEVICE_SUFFIX.store(suffix, Ordering::Release);
    }
    IPV4_ADDRESS.store(0, Ordering::Release);

    spawner.spawn(net_task(runner).unwrap());
    spawner.spawn(mdns_task(stack).unwrap());
    spawner.spawn(connection_task(controller).unwrap());
    spawner.spawn(network_monitor(stack).unwrap());

    stack
}

#[embassy_executor::task]
async fn net_task(mut runner: Runner<'static, Interface>) {
    health::mark(StartupMilestone::NetworkRunnerStarted);
    runner.run().await;
}

/// Return the stable, device-specific host label (without the .local suffix).
pub fn hostname() -> heapless::String<16> {
    let suffix = DEVICE_SUFFIX.load(Ordering::Acquire) & 0x00ff_ffff;
    let mut name = heapless::String::<16>::new();
    let _ = write!(name, "moonlamp-{suffix:06x}");
    name
}

/// Return the current DHCP IPv4 address, or an empty string until a lease exists.
pub fn ipv4_address() -> heapless::String<16> {
    let bits = IPV4_ADDRESS.load(Ordering::Acquire);
    let mut address = heapless::String::<16>::new();
    if bits != 0 {
        let _ = write!(address, "{}", Ipv4Addr::from_bits(bits));
    }
    address
}

/// Minimal bounded mDNS A-record responder for the device's unique .local name.
/// DNS packet parsing is kept separate and host-tested; malformed or compressed
/// questions are ignored rather than being partially interpreted.
#[embassy_executor::task]
async fn mdns_task(stack: Stack<'static>) {
    const MDNS_GROUP: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 251);
    const MDNS_PORT: u16 = 5353;

    if stack.join_multicast_group(IpAddress::Ipv4(MDNS_GROUP)).is_err() {
        crate::log_warn_auto!("network", "mDNS multicast group could not be joined; hostname discovery is unavailable.");
        return;
    }

    let mut rx_meta = [PacketMetadata::EMPTY; 2];
    let mut tx_meta = [PacketMetadata::EMPTY; 2];
    let mut rx_buffer = [0u8; 512];
    let mut tx_buffer = [0u8; 512];
    let mut socket = UdpSocket::new(stack, &mut rx_meta, &mut rx_buffer, &mut tx_meta, &mut tx_buffer);
    if socket.bind(SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), MDNS_PORT)).is_err() {
        crate::log_warn_auto!("network", "mDNS UDP socket could not bind; hostname discovery is unavailable.");
        return;
    }
    // RFC 6762 requires mDNS packets to use IP TTL 255.
    socket.set_hop_limit(255);

    let host = hostname();
    crate::log_info_auto!("network", "Local discovery hostname: {}.local", host.as_str());
    let multicast_endpoint = SocketAddr::new(IpAddr::V4(MDNS_GROUP), MDNS_PORT);
    let mut incoming = [0u8; 512];
    let mut outgoing = [0u8; 512];

    loop {
        match socket.recv_from(&mut incoming).await {
            Ok((received, metadata)) => {
                let address_bits = IPV4_ADDRESS.load(Ordering::Acquire);
                if address_bits == 0 {
                    continue;
                }
                let address = Ipv4Addr::from_bits(address_bits).octets();
                if let Some((length, unicast)) = build_mdns_a_response(
                    &incoming[..received],
                    host.as_bytes(),
                    address,
                    &mut outgoing,
                ) {
                    let destination = if unicast {
                        metadata.remote_addr
                    } else {
                        multicast_endpoint
                    };
                    if let Err(error) = socket.send_to(&outgoing[..length], destination).await {
                        crate::log_debug_auto!("network", "mDNS response send failed: {error:?}");
                    }
                }
            }
            Err(error) => crate::log_debug_auto!("network", "mDNS receive failed: {error:?}"),
        }
    }
}

/// Build an authoritative mDNS A response for <host>.local.
/// Returns (response length, unicast-response-requested).
fn build_mdns_a_response(
    query: &[u8],
    host_label: &[u8],
    address: [u8; 4],
    output: &mut [u8],
) -> Option<(usize, bool)> {
    if query.len() < 12 || query[2] & 0x80 != 0 {
        return None;
    }
    let question_count = u16::from_be_bytes([query[4], query[5]]) as usize;
    if question_count == 0 || question_count > 8 {
        return None;
    }

    let mut cursor = 12usize;
    let mut answer_name_offset = None;
    let mut unicast = false;
    for _ in 0..question_count {
        let name_offset = cursor;
        let matches = parse_mdns_question_name(query, &mut cursor, host_label)?;
        if cursor.checked_add(4)? > query.len() {
            return None;
        }
        let record_type = u16::from_be_bytes([query[cursor], query[cursor + 1]]);
        let record_class = u16::from_be_bytes([query[cursor + 2], query[cursor + 3]]);
        cursor += 4;

        if matches
            && (record_type == 1 || record_type == 255)
            && (record_class & 0x7fff) == 1
        {
            answer_name_offset = Some(name_offset);
            unicast = record_class & 0x8000 != 0;
        }
    }

    let name_offset = answer_name_offset?;
    if name_offset >= 0x4000 {
        return None;
    }
    let response_length = cursor.checked_add(16)?;
    if response_length > output.len() {
        return None;
    }

    output[..cursor].copy_from_slice(&query[..cursor]);
    output[2..4].copy_from_slice(&0x8400u16.to_be_bytes());
    output[6..8].copy_from_slice(&1u16.to_be_bytes());
    output[8..12].fill(0);

    let answer = cursor;
    output[answer..answer + 2].copy_from_slice(&(0xc000u16 | name_offset as u16).to_be_bytes());
    output[answer + 2..answer + 4].copy_from_slice(&1u16.to_be_bytes()); // A
    output[answer + 4..answer + 6].copy_from_slice(&0x8001u16.to_be_bytes()); // IN, cache-flush
    output[answer + 6..answer + 10].copy_from_slice(&120u32.to_be_bytes());
    output[answer + 10..answer + 12].copy_from_slice(&4u16.to_be_bytes());
    output[answer + 12..answer + 16].copy_from_slice(&address);

    Some((response_length, unicast))
}

fn parse_mdns_question_name(
    packet: &[u8],
    cursor: &mut usize,
    host_label: &[u8],
) -> Option<bool> {
    let mut label_index = 0usize;
    let mut host_matches = false;
    let mut local_matches = false;
    loop {
        let length = *packet.get(*cursor)? as usize;
        *cursor += 1;
        if length == 0 {
            break;
        }
        // Reject compression pointers so malformed packets cannot redirect parsing.
        if length > 63 || length & 0xc0 != 0 {
            return None;
        }
        let end = cursor.checked_add(length)?;
        let label = packet.get(*cursor..end)?;
        match label_index {
            0 => host_matches = label.eq_ignore_ascii_case(host_label),
            1 => local_matches = label.eq_ignore_ascii_case(b"local"),
            _ => {}
        }
        label_index += 1;
        *cursor = end;
    }
    Some(label_index == 2 && host_matches && local_matches)
}

#[embassy_executor::task]
async fn connection_task(mut controller: WifiController<'static>) {
    health::mark(StartupMilestone::ConnectionSupervisorStarted);
    // Exponential backoff prevents repeated association failures from causing
    // a tight retry loop. A connection must survive 60 seconds before the
    // backoff is reset.
    let mut backoff = ReconnectBackoff::new();

    loop {
        crate::platform::device_status::set_network_connected(false);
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
                crate::platform::device_status::set_network_connected(true);
                if let Some(config) = stack.config_v4() {
                    let address = config.address.address();
                    IPV4_ADDRESS.store(address.to_bits(), Ordering::Release);
                    crate::log_info_auto!("network", "DHCP IPv4 configuration acquired: {config:?}");
                    crate::log_info_auto!("network", "Local dashboard address: http://{}.local/ ({}).", hostname().as_str(), address);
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
                            crate::platform::device_status::set_network_connected(false);
                            IPV4_ADDRESS.store(0, Ordering::Release);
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


#[cfg(test)]
mod mdns_tests {
    use super::*;

    fn query(host: &[u8], record_type: u16, record_class: u16) -> std::vec::Vec<u8> {
        let mut packet = std::vec![0u8; 12];
        packet[4..6].copy_from_slice(&1u16.to_be_bytes());
        packet.push(host.len() as u8);
        packet.extend_from_slice(host);
        packet.push(5);
        packet.extend_from_slice(b"local");
        packet.push(0);
        packet.extend_from_slice(&record_type.to_be_bytes());
        packet.extend_from_slice(&record_class.to_be_bytes());
        packet
    }

    #[test]
    fn answers_matching_a_query_with_the_current_address() {
        let packet = query(b"moonlamp-a1b2c3", 1, 1);
        let mut output = [0u8; 128];
        let (length, unicast) = build_mdns_a_response(
            &packet,
            b"moonlamp-a1b2c3",
            [192, 168, 1, 42],
            &mut output,
        ).unwrap();

        assert!(!unicast);
        assert_eq!(length, packet.len() + 16);
        assert_eq!(&output[2..4], &0x8400u16.to_be_bytes());
        assert_eq!(&output[4..6], &1u16.to_be_bytes());
        assert_eq!(&output[6..8], &1u16.to_be_bytes());
        assert_eq!(&output[length - 4..length], &[192, 168, 1, 42]);
    }

    #[test]
    fn honors_the_unicast_response_bit() {
        let packet = query(b"moonlamp-a1b2c3", 1, 0x8001);
        let mut output = [0u8; 128];
        let (_, unicast) = build_mdns_a_response(
            &packet,
            b"moonlamp-a1b2c3",
            [10, 0, 0, 8],
            &mut output,
        ).unwrap();
        assert!(unicast);
    }

    #[test]
    fn ignores_other_hosts_and_unsupported_record_types() {
        let mut output = [0u8; 128];
        let other_host = query(b"moonlamp-ffffff", 1, 1);
        assert!(build_mdns_a_response(
            &other_host, b"moonlamp-a1b2c3", [10, 0, 0, 8], &mut output
        ).is_none());

        let aaaa = query(b"moonlamp-a1b2c3", 28, 1);
        assert!(build_mdns_a_response(
            &aaaa, b"moonlamp-a1b2c3", [10, 0, 0, 8], &mut output
        ).is_none());
    }

    #[test]
    fn rejects_truncated_and_compressed_questions() {
        let mut output = [0u8; 128];
        let truncated = query(b"moonlamp-a1b2c3", 1, 1);
        assert!(build_mdns_a_response(
            &truncated[..truncated.len() - 1],
            b"moonlamp-a1b2c3",
            [10, 0, 0, 8],
            &mut output,
        ).is_none());

        let mut compressed = std::vec![0u8; 18];
        compressed[4..6].copy_from_slice(&1u16.to_be_bytes());
        compressed[12..14].copy_from_slice(&[0xc0, 0x0c]);
        assert!(build_mdns_a_response(
            &compressed,
            b"moonlamp-a1b2c3",
            [10, 0, 0, 8],
            &mut output,
        ).is_none());
    }
}
