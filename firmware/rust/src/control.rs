//! Bounded HTTP control plane for the Moon Lamp product.
//! The output remains simulated until the product LED driver is selected.
use core::fmt::Write as FmtWrite;
use core::future::Future;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use embassy_net::{Stack, tcp::TcpSocket};
use lunar_core::{ConfigStore, DeviceConfig};
use embassy_time::{Duration, Instant, Timer};
use core::task::Poll;
use heapless::String;
use lunar_core::{LampState, rendered_brightness, health::StartupMilestone};
use crate::{platform::health, storage::FlashConfigStore};

const POWER: u32 = 1;
const BRIGHTNESS_SHIFT: u32 = 8;
const BRIGHTNESS_MASK: u32 = 0xff << BRIGHTNESS_SHIFT;
const SCENE_SHIFT: u32 = 16;
const SCENE_MASK: u32 = 0xff << SCENE_SHIFT;
const STEADY: u32 = 0;
const BREATHING: u32 = 1;
const PULSE: u32 = 2;
const SETTINGS_DEBOUNCE_MS: u64 = 1_000;
const SETTINGS_RETRY_MS: u64 = 5_000;
const OTA_CONFIRM_RETRY_MS: u64 = 5_000;

static STATE: AtomicU32 = AtomicU32::new(POWER | (65 << BRIGHTNESS_SHIFT));
static RENDERED: AtomicU32 = AtomicU32::new(65);
static REQUESTS: AtomicU32 = AtomicU32::new(0);
static OTA_REQUESTED: AtomicBool = AtomicBool::new(false);
pub fn request_update() -> bool {
 let stage=crate::platform::device_status::snapshot().ota_stage;
 if !matches!(stage,crate::platform::device_status::OtaStage::Idle|crate::platform::device_status::OtaStage::Success|crate::platform::device_status::OtaStage::Failed){return false;}
 OTA_REQUESTED.compare_exchange(false,true,Ordering::AcqRel,Ordering::Acquire).is_ok()
}
pub fn take_update_request()->bool{OTA_REQUESTED.swap(false,Ordering::AcqRel)}

fn maybe_confirm_pending_ota(
    store: &mut FlashConfigStore,
    attempted: &mut bool,
    retry_at_ms: &mut u64,
) {
    let now = Instant::now().as_millis();
    if *attempted || !health::is_ready() || now < *retry_at_ms {
        return;
    }
    crate::platform::device_status::set_stage(crate::platform::device_status::OtaStage::HealthCheck);
    match store.confirm_pending_ota() {
        Ok(true) => {
            *attempted = true;
            crate::platform::device_status::set_stage(crate::platform::device_status::OtaStage::Success);
            crate::log_info_auto!("control", "OTA: pending image confirmed after digest verification and startup health.");
        }
        Ok(false) => {
            crate::platform::device_status::set_stage(crate::platform::device_status::OtaStage::Idle);
            crate::platform::device_status::set_network_connected(true);
            *attempted = true;
            crate::log_info_auto!("control", "OTA: no pending image confirmation required (or bootloader rollback recovered).");
        }
        Err(_) => {
            crate::platform::device_status::fail(2);
            *retry_at_ms = now.saturating_add(OTA_CONFIRM_RETRY_MS);
            crate::log_warn_auto!("control", "OTA: confirmation failed; retry scheduled while rollback remains armed.");
        }
    }
}


/// Keep the TCP accept future alive while the idle-time persistence deadline
/// is pending. A flash save is therefore never triggered once per UI request.
async fn accept_or_flush_pending_settings(
    socket: &mut TcpSocket<'_>,
    store: &mut FlashConfigStore<'static>,
    settings: &DeviceConfig,
    last_persisted: &mut DeviceConfig,
    save_deadline_ms: &mut Option<u64>,
    confirmation_attempted: &mut bool,
    confirmation_retry_at_ms: &mut u64,
) -> bool {
    enum Event { Accepted, Failed, FlushSettings, RetryConfirmation }
    let mut accept = core::pin::pin!(socket.accept(80));
    loop {
        let now = Instant::now().as_millis();
        let confirmation_deadline = if !*confirmation_attempted {
            Some(if *confirmation_retry_at_ms > now {
                *confirmation_retry_at_ms
            } else {
                now.saturating_add(OTA_CONFIRM_RETRY_MS)
            })
        } else {
            None
        };
        let deadline = match (*save_deadline_ms, confirmation_deadline) {
            (Some(settings), Some(confirm)) => Some(core::cmp::min(settings, confirm)),
            (Some(settings), None) => Some(settings),
            (None, Some(confirm)) => Some(confirm),
            (None, None) => None,
        };
        let event = if let Some(deadline) = deadline {
            let remaining = deadline.saturating_sub(now);
            let mut timer = core::pin::pin!(Timer::after(Duration::from_millis(remaining)));
            core::future::poll_fn(|cx| {
                match accept.as_mut().poll(cx) {
                    Poll::Ready(Ok(())) => {
                        health::mark(StartupMilestone::ControlListenerReady);
                        maybe_confirm_pending_ota(store, confirmation_attempted, confirmation_retry_at_ms);
                        Poll::Ready(Event::Accepted)
                    }
                    Poll::Ready(Err(error)) => {
                        crate::log_warn_auto!("control", "HTTP accept failed: {error:?}");
                        Poll::Ready(Event::Failed)
                    }
                    Poll::Pending => {
                        health::mark(StartupMilestone::ControlListenerReady);
                        maybe_confirm_pending_ota(store, confirmation_attempted, confirmation_retry_at_ms);
                        if timer.as_mut().poll(cx).is_ready() {
                            let now = Instant::now().as_millis();
                            if save_deadline_ms.is_some_and(|settings| now >= settings) {
                                Poll::Ready(Event::FlushSettings)
                            } else {
                                Poll::Ready(Event::RetryConfirmation)
                            }
                        } else {
                            Poll::Pending
                        }
                    }
                }
            }).await
        } else {
            core::future::poll_fn(|cx| {
                match accept.as_mut().poll(cx) {
                    Poll::Ready(Ok(())) => {
                        health::mark(StartupMilestone::ControlListenerReady);
                        maybe_confirm_pending_ota(store, confirmation_attempted, confirmation_retry_at_ms);
                        Poll::Ready(Event::Accepted)
                    }
                    Poll::Ready(Err(error)) => {
                        crate::log_warn_auto!("control", "HTTP accept failed: {error:?}");
                        Poll::Ready(Event::Failed)
                    }
                    Poll::Pending => {
                        health::mark(StartupMilestone::ControlListenerReady);
                        maybe_confirm_pending_ota(store, confirmation_attempted, confirmation_retry_at_ms);
                        Poll::Pending
                    }
                }
            }).await
        };

        match event {
            Event::Accepted => return true,
            Event::Failed => return false,
            Event::RetryConfirmation => continue,
            Event::FlushSettings => {
                *save_deadline_ms = None;
                if *settings == *last_persisted {
                    continue;
                }
                match store.save(settings) {
                    Ok(()) => {
                        *last_persisted = *settings;
                        crate::log_debug_auto!("control", "Lamp settings durably saved after debounce.");
                    }
                    Err(_) => {
                        crate::log_warn_auto!("control", "Settings save failed; retrying without acknowledging durability.");
                        *save_deadline_ms = Some(Instant::now().as_millis() + SETTINGS_RETRY_MS);
                    }
                }
            }
        }
    }
}

pub fn initialize_state(power: bool, brightness: u8, scene: u8) {
    let model = LampState::new(power, brightness, scene);
    let state = (if model.power { POWER } else { 0 }) | ((model.brightness as u32) << BRIGHTNESS_SHIFT) | ((model.scene as u32) << SCENE_SHIFT);
    STATE.store(state, Ordering::Relaxed);
    RENDERED.store(if power { brightness.min(100) as u32 } else { 0 }, Ordering::Relaxed);
}

const INDEX_HTML: &[u8] = include_bytes!("index.html");

#[embassy_executor::task]
pub async fn server(stack: Stack<'static>, store: &'static mut FlashConfigStore<'static>, mut settings: DeviceConfig) {
    // One TCP socket, fixed 512-byte RX/TX buffers, one bounded request and
    // one bounded response. The listener milestone is marked only after the
    // accept future has actually been polled into its listening state.
    // Keep request memory small, but provide a multi-MSS transmit window.
    // The embedded dashboard is a multi-kilobyte document; a 512-byte TCP
    // window needlessly throttles its transfer over the local Wi-Fi link.
    let mut rx = [0u8; 512];
    let mut tx = [0u8; 4096];
    let mut request = [0u8; 256];
    let mut socket = TcpSocket::new(stack, &mut rx, &mut tx);
    socket.set_timeout(Some(Duration::from_secs(8)));
    let mut confirmation_attempted = false;
    let mut confirmation_retry_at_ms = 0;
    let mut last_persisted = settings;
    let mut save_deadline_ms: Option<u64> = None;

    loop {
        let accepted = accept_or_flush_pending_settings(
            &mut socket,
            store,
            &settings,
            &mut last_persisted,
            &mut save_deadline_ms,
            &mut confirmation_attempted,
            &mut confirmation_retry_at_ms,
        ).await;
        if !accepted {
            // Recover the listener after transient accept errors. Without a
            // reset and delay, an invalid socket state can become a tight log
            // and CPU loop instead of a recoverable network condition.
            socket.abort();
            if let Err(error) = socket.flush().await {
                crate::log_debug_auto!("control", "HTTP listener reset after accept error: {error:?}");
            }
            Timer::after(Duration::from_millis(100)).await;
            continue;
        }
        crate::log_trace_auto!("control", "HTTP client connected");

        let mut used = 0usize;
        let mut request_line_complete = false;
        // Only the request line is needed to route this server's GET requests.
        // Do not wait for the full header block: modern browsers routinely send
        // more than this bounded buffer's capacity in HTTP headers.
        while used < request.len() {
            match socket.read(&mut request[used..]).await {
                Ok(0) => break,
                Ok(n) => {
                    used += n;
                    if request[..used].windows(2).any(|w| w == b"\r\n") {
                        request_line_complete = true;
                        break;
                    }
                }
                Err(error) => {
                    crate::log_debug_auto!("control", "HTTP request ended before completion: {error:?}");
                    break;
                }
            }
        }

        let path = if request_line_complete {
            request_path(&request[..used])
        } else {
            None
        };
        let mut response: String<1024> = String::new();
        let mut response_failed = false;
        match path {
            Some(b"/") => {
                if write!(
                    response,
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
                    INDEX_HTML.len()
                ).is_err() {
                    crate::log_error_auto!("control", "Failed to format HTTP index response");
                    response_failed = true;
                } else if write_response(&mut socket, response.as_bytes()).await.is_err() {
                    response_failed = true;
                } else if write_response(&mut socket, INDEX_HTML).await.is_err() {
                    response_failed = true;
                }
            }
            Some(path) => {
                REQUESTS.fetch_add(1, Ordering::Relaxed);
                let before = STATE.load(Ordering::Relaxed);
                let (status, body) = handle_path(path);
                let after = STATE.load(Ordering::Relaxed);
                if status == "200 OK" && before != after {
                    settings.sync_lamp(after & POWER != 0, ((after & BRIGHTNESS_MASK) >> BRIGHTNESS_SHIFT) as u8, ((after & SCENE_MASK) >> SCENE_SHIFT) as u8);
                    // Coalesce slider/toggle bursts. The latest complete
                    // snapshot is written only after one second of inactivity.
                    save_deadline_ms = Some(Instant::now().as_millis() + SETTINGS_DEBOUNCE_MS);
                }
                if write!(
                    response,
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                ).is_err() {
                    crate::log_error_auto!("control", "Failed to format HTTP API response");
                    response_failed = true;
                } else if write_response(&mut socket, response.as_bytes()).await.is_err() {
                    response_failed = true;
                }
            }
            None => {
                let body = "Bad Request\n";
                if write!(
                    response,
                    "HTTP/1.1 400 Bad Request\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                ).is_err() {
                    crate::log_error_auto!("control", "Failed to format HTTP error response");
                    response_failed = true;
                } else if write_response(&mut socket, response.as_bytes()).await.is_err() {
                    response_failed = true;
                }
            }
        }
        // Embassy-net buffers writes. Flush only when the peer accepted the
        // complete response. A browser closing a keepalive/polling connection
        // is normal and must not turn into a warning flood or a failed flush.
        if !response_failed {
            if let Err(error) = socket.flush().await {
                crate::log_debug_auto!("control", "HTTP response ended after client disconnect: {error:?}");
            }
        }
        // close() only closes the TCP write half; abort+flush returns the
        // socket to CLOSED before the next accept. This cleanup is shared by
        // successful responses, client disconnects, and formatting failures.
        socket.abort();
        if let Err(error) = socket.flush().await {
            crate::log_debug_auto!("control", "HTTP socket reset flush completed with: {error:?}");
        }
    }
}

fn request_path(request: &[u8]) -> Option<&[u8]> {
    let line_end = request.windows(2).position(|w| w == b"\r\n")?;
    let line = &request[..line_end];
    if !line.starts_with(b"GET ") {
        return None;
    }
    let rest = &line[4..];
    let end = rest.iter().position(|b| *b == b' ')?;
    Some(&rest[..end])
}

async fn write_response(socket: &mut TcpSocket<'_>, mut bytes: &[u8]) -> Result<(), ()> {
    while !bytes.is_empty() {
        match socket.write(bytes).await {
            Ok(0) => {
                crate::log_warn_auto!("control", "HTTP client closed before the complete response was written");
                return Err(());
            }
            Ok(n) => bytes = &bytes[n..],
            Err(error) => {
                crate::log_debug_auto!("control", "HTTP client disconnected during response: {error:?}");
                return Err(());
            }
        }
    }
    Ok(())
}

fn handle_path(path: &[u8]) -> (&'static str, String<512>) {
    let mut status = "200 OK";
    let state = match path {
        b"/api/state" => {},
        b"/api/update" => { if request_update() { status="202 Accepted"; } else { status="409 Conflict"; } }
        b"/api/power/on" | b"/api/power/1" => update(POWER, POWER),
        b"/api/power/off" | b"/api/power/0" => update(POWER, 0),
        b"/api/brightness/0" => update(BRIGHTNESS_MASK, 0),
        b"/api/brightness/1" => update(BRIGHTNESS_MASK, 1 << BRIGHTNESS_SHIFT),
        _ => {
            if let Some(value) = path.strip_prefix(b"/api/brightness/") {
                if let Some(level) = parse_decimal(value).filter(|n| *n <= 100) {
                    update(BRIGHTNESS_MASK, level << BRIGHTNESS_SHIFT);
                } else {
                    status = "400 Bad Request";
                }
            } else if path == b"/api/scene/steady" {
                update(SCENE_MASK, STEADY << SCENE_SHIFT);
            } else if path == b"/api/scene/breathing" {
                update(SCENE_MASK, BREATHING << SCENE_SHIFT);
            } else if path == b"/api/scene/pulse" {
                update(SCENE_MASK, PULSE << SCENE_SHIFT);
            } else {
                status = "404 Not Found";
            }
        }
    };

    let current = STATE.load(Ordering::Relaxed);
    let power = current & POWER != 0;
    let brightness = (current & BRIGHTNESS_MASK) >> BRIGHTNESS_SHIFT;
    let scene = match (current & SCENE_MASK) >> SCENE_SHIFT {
        BREATHING => "breathing",
        PULSE => "pulse",
        _ => "steady",
    };
    let _ = state;
    let mut body = String::<512>::new();
    let d=crate::platform::device_status::snapshot();
    let version=crate::ESP_APP_DESC.version();
    let hostname=crate::platform::network::hostname();
    let ip_address=crate::platform::network::ipv4_address();
    let _=write!(body,"{{\"power\":{},\"brightness\":{},\"scene\":\"{}\",\"output\":{},\"requests\":{},\"device_state\":\"{}\",\"ota_state\":\"{}\",\"downloaded_bytes\":{},\"total_bytes\":{},\"target_version\":{},\"firmware_version\":\"{}\",\"hostname\":\"{}\",\"ip_address\":\"{}\",\"error_code\":{}}}\n",
    power,brightness,scene,RENDERED.load(Ordering::Relaxed),REQUESTS.load(Ordering::Relaxed),d.device_state.as_str(),d.ota_stage.as_str(),d.downloaded_bytes,d.total_bytes,d.target_version,version,hostname.as_str(),ip_address.as_str(),d.error_code);
    (status, body)
}

fn update(mask: u32, value: u32) {
    let mut old = STATE.load(Ordering::Relaxed);
    loop {
        let next = (old & !mask) | (value & mask);
        match STATE.compare_exchange_weak(old, next, Ordering::Relaxed, Ordering::Relaxed) {
            Ok(_) => break,
            Err(actual) => old = actual,
        }
    }
}

fn parse_decimal(value: &[u8]) -> Option<u32> {
    if value.is_empty() || value.len() > 3 {
        return None;
    }
    let mut result = 0u32;
    for byte in value {
        if !byte.is_ascii_digit() {
            return None;
        }
        result = result.checked_mul(10)?.checked_add((*byte - b'0') as u32)?;
    }
    Some(result)
}

/// Advance the simulated lamp output without allocation or blocking.
pub fn poll(now_ms: u64) {
    let packed = STATE.load(Ordering::Relaxed);
    let state = LampState::new(
        packed & POWER != 0,
        ((packed & BRIGHTNESS_MASK) >> BRIGHTNESS_SHIFT) as u8,
        ((packed & SCENE_MASK) >> SCENE_SHIFT) as u8,
    );
    RENDERED.store(rendered_brightness(state, now_ms) as u32, Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decimal_parser_is_bounded() {
        assert_eq!(parse_decimal(b"0"), Some(0));
        assert_eq!(parse_decimal(b"100"), Some(100));
        assert_eq!(parse_decimal(b"101"), Some(101));
        assert_eq!(parse_decimal(b"1000"), None);
        assert_eq!(parse_decimal(b"1x"), None);
    }

    #[test]
    fn request_path_extracts_get_path() {
        assert_eq!(
            request_path(b"GET /api/state HTTP/1.1\r\nHost: lamp\r\n\r\n"),
            Some(&b"/api/state"[..])
        );
        assert_eq!(request_path(b"POST /api/state HTTP/1.1\r\n\r\n"), None);
    }
}

#[embassy_executor::task]
pub async fn output_task() {
    loop {
        poll(embassy_time::Instant::now().as_millis());
        health::mark(StartupMilestone::LampOutputTicked);
        Timer::after(Duration::from_millis(50)).await;
    }
}
