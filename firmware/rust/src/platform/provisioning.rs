//! Customer Wi-Fi provisioning services hosted only on the temporary setup AP.
//! This server deliberately does not expose the lamp dashboard or OTA endpoint.
use core::{
    fmt::{Debug, Display, Write as FmtWrite},
    net::{Ipv4Addr, SocketAddr, SocketAddrV4},
    time::Duration as CoreDuration,
};
use edge_dhcp::{
    io::{self, DEFAULT_SERVER_PORT},
    server::{Server as DhcpServer, ServerOptions},
};
use edge_http::io::server::{Connection, Handler, Server as HttpServer};
use edge_http::{io::Error as HttpError, Method};
use edge_nal::{TcpBind, UdpBind};
use edge_nal_embassy::{Tcp, TcpBuffers, Udp, UdpBuffers};
use embassy_net::Stack;
use embassy_sync::{blocking_mutex::raw::CriticalSectionRawMutex, signal::Signal};
use embassy_time::Timer;
use embedded_io_async::{Read, Write};
use heapless::String;
use serde::Deserialize;

pub const GATEWAY_IP: Ipv4Addr = Ipv4Addr::new(192, 168, 4, 1);
pub static WIFI_CREDENTIALS: Signal<CriticalSectionRawMutex, WifiCredentials> = Signal::new();

#[derive(Clone, Debug, Deserialize)]
pub struct WifiCredentials {
    pub ssid: String<32>,
    pub password: String<63>,
}

impl WifiCredentials {
    fn is_valid(&self) -> bool {
        !self.ssid.is_empty()
            && !self.ssid.as_bytes().contains(&0)
            && (8..=63).contains(&self.password.len())
            && !self.password.as_bytes().contains(&0)
    }
}

const HOME_HTML: &str = include_str!("../../assets/provisioning/index.html");
const SAVED_HTML: &str = include_str!("../../assets/provisioning/saved.html");
const HTML_HEADERS: &[(&str, &str)] = &[("Content-Type", "text/html; charset=utf-8")];

struct ProvisioningHandler {
    portal_url: String<40>,
}

impl Handler for ProvisioningHandler {
    type Error<E>
        = HttpError<E>
    where
        E: Debug;

    async fn handle<T, const N: usize>(
        &self,
        _task_id: impl Display + Copy,
        conn: &mut Connection<'_, T, N>,
    ) -> Result<(), Self::Error<T::Error>>
    where
        T: Read + Write,
    {
        let headers = conn.headers()?;
        match (headers.method, headers.path) {
            (Method::Get, "/") => {
                conn.initiate_response(200, Some("OK"), HTML_HEADERS).await?;
                conn.write_all(HOME_HTML.as_bytes()).await?;
            }
            (Method::Get, "/saved") => {
                conn.initiate_response(200, Some("OK"), HTML_HEADERS).await?;
                conn.write_all(SAVED_HTML.as_bytes()).await?;
            }
            (Method::Post, "/save") => {
                let mut body = [0u8; 256];
                let mut length = 0usize;
                while length < body.len() {
                    match conn.read(&mut body[length..]).await? {
                        0 => break,
                        count => length += count,
                    }
                }
                match serde_json_core::from_slice::<WifiCredentials>(&body[..length]) {
                    Ok((credentials, _)) if credentials.is_valid() => {
                        // Never log or echo the submitted SSID or password.
                        WIFI_CREDENTIALS.signal(credentials);
                        conn.initiate_response(200, Some("OK"), HTML_HEADERS).await?;
                        conn.write_all(SAVED_HTML.as_bytes()).await?;
                    }
                    Ok(_) => {
                        crate::log_warn_auto!("provisioning", "Rejected invalid Wi-Fi credential lengths or characters.");
                        conn.initiate_response(400, Some("Bad Request"), &[]).await?;
                    }
                    Err(error) => {
                        crate::log_warn_auto!("provisioning", "Rejected malformed credential request: {error:?}");
                        conn.initiate_response(400, Some("Bad Request"), &[]).await?;
                    }
                }
            }
            (Method::Get, _) => {
                conn.initiate_response(302, Some("Found"), &[("Location", self.portal_url.as_str())]).await?;
            }
            _ => {
                conn.initiate_response(404, Some("Not Found"), &[]).await?;
            }
        }
        Ok(())
    }
}

#[embassy_executor::task]
pub async fn run_http_server(stack: Stack<'static>, gateway: Ipv4Addr) {
    let buffers = TcpBuffers::<1, 2048, 2048>::new();
    let tcp = Tcp::new(stack, &buffers);
    let mut acceptor = tcp
        .bind(SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 80)))
        .await
        .unwrap_or_else(|error| panic!("Provisioning HTTP bind failed: {error:?}"));
    let mut portal_url = String::<40>::new();
    write!(portal_url, "http://{gateway}/").unwrap();
    let handler = ProvisioningHandler { portal_url };
    let mut server = HttpServer::<1, 2048, 32>::new();
    crate::log_info_auto!("provisioning", "Wi-Fi setup portal listening on http://{gateway}/");
    loop {
        if let Err(error) = server.run(Some(50_000), &mut acceptor, &handler).await {
            crate::log_warn_auto!("provisioning", "HTTP server error: {error:?}");
        }
        Timer::after(embassy_time::Duration::from_millis(100)).await;
    }
}

#[embassy_executor::task]
pub async fn run_dhcp(stack: Stack<'static>, gateway: Ipv4Addr) {
    let mut packet = [0u8; 1500];
    let buffers = UdpBuffers::<1, 1024, 1024, 10>::new();
    let udp = Udp::new(stack, &buffers);
    let mut socket = udp
        .bind(SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, DEFAULT_SERVER_PORT)))
        .await
        .unwrap_or_else(|error| panic!("Provisioning DHCP bind failed: {error:?}"));
    let mut gateways = [Ipv4Addr::UNSPECIFIED];
    let dns_servers = [gateway];
    let mut options = ServerOptions::new(gateway, Some(&mut gateways));
    options.dns = &dns_servers;
    let mut server = DhcpServer::<_, 64>::new_with_et(gateway);
    loop {
        if let Err(error) = io::server::run(&mut server, &options, &mut socket, &mut packet).await {
            crate::log_warn_auto!("provisioning", "DHCP server error: {error:?}");
        }
        Timer::after(embassy_time::Duration::from_millis(500)).await;
    }
}

#[embassy_executor::task]
pub async fn run_captive_dns(stack: Stack<'static>, gateway: Ipv4Addr) {
    let mut tx_buffer = [0u8; 1500];
    let mut rx_buffer = [0u8; 1500];
    let buffers = UdpBuffers::<1, 1024, 1024, 10>::new();
    let udp = Udp::new(stack, &buffers);
    loop {
        if let Err(error) = edge_captive::io::run(
            &udp,
            SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 53)),
            &mut tx_buffer,
            &mut rx_buffer,
            gateway,
            CoreDuration::from_secs(60),
        ).await {
            crate::log_warn_auto!("provisioning", "Captive DNS server error: {error:?}");
        }
        Timer::after(embassy_time::Duration::from_millis(500)).await;
    }
}
