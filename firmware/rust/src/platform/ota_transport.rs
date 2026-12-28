//! HTTPS OTA transport using GitHub Releases and a signed firmware manifest.
//!
//! TLS 1.3 encrypts the transfer but deliberately does not authenticate the
//! HTTPS server certificate. Firmware authenticity is established separately
//! by the embedded Ed25519 release key and the signed image digest.

use alloc::vec::Vec;
use core::{convert::Infallible, str};

use embassy_net::{dns::DnsQueryType, tcp::TcpSocket, IpEndpoint, Stack};
use embassy_time::Duration;
use embedded_io_async::{ErrorType, Read, Write};
use embedded_tls::{Aes128GcmSha256, TlsConfig, TlsConnection, TlsContext, UnsecureProvider};
use super::ota::FlashOtaError;
use lunar_core::ota::{
    InstallError, InstalledImageValidator, OtaFlash, OtaTransaction, PreparedUpdate,
    Sha256Engine, TransactionError,
};
use lunar_core::update::{
    ManifestError, SignedUpdateManifest, UpdateChannel, SIGNED_MANIFEST_SIZE,
};
use nanofish::{
    client::{BodySink, StreamedResponse},
    parse_endpoint, HttpClientRequest, HttpMethod, HttpEndpoint, StatusCode,
};
use esp_hal::rng::Rng;

const GITHUB_HOST: &str = "github.com";
const RELEASE_ASSET_HOSTS: [&str; 2] = [
    "release-assets.githubusercontent.com",
    "objects.githubusercontent.com",
];
const TCP_BUFFER_SIZE: usize = 2048;
// Manifest and streamed-image responses contain only small HTTP headers.
const RESPONSE_BUFFER_SIZE: usize = 2048;
// GitHub's signed asset redirect is carried in both the response header and
// the subsequent request target. Keep one bounded 8 KiB workspace for it.
const REDIRECT_BUFFER_SIZE: usize = 8192;
// embedded-tls must be able to hold a complete maximum-size TLS record.
// TLS 1.3 permits 16 KiB plaintext plus record overhead (16,640 bytes total).
const TLS_MAX_RECORD_SIZE: usize = 16_640;
const TLS_READ_BUFFER_SIZE: usize = TLS_MAX_RECORD_SIZE;
const _: () = assert!(TLS_READ_BUFFER_SIZE >= TLS_MAX_RECORD_SIZE);
const TLS_WRITE_BUFFER_SIZE: usize = 2048;
const HTTP_REQUEST_BUFFER_SIZE: usize = 8192;

// TLS record buffers are bounded and live in the HTTPS request future. The
// read workspace accommodates a complete maximum-size TLS record; the write
// workspace remains 2 KiB because outgoing records are deliberately chunked.
// The redirect workspace holds GitHub's long Location header. Nanofish's
// separate 8 KiB request workspace must also hold the signed asset URL. Small response
// workspaces remain sufficient for manifest and streamed-image headers.

const OTA_WORKSPACE_SIZE: usize = 2 * TCP_BUFFER_SIZE
    + REDIRECT_BUFFER_SIZE
    + RESPONSE_BUFFER_SIZE
    + TLS_READ_BUFFER_SIZE
    + TLS_WRITE_BUFFER_SIZE;

/// Large transport buffers are allocated only while an OTA attempt is active.
/// Keeping them out of the Embassy task future avoids permanently reserving
/// tens of kilobytes while the lamp is idle.
pub struct OtaTransportWorkspace {
    bytes: Vec<u8>,
}

impl OtaTransportWorkspace {
    pub fn new() -> Result<Self, OtaTransportError> {
        let mut bytes = Vec::new();
        bytes
            .try_reserve_exact(OTA_WORKSPACE_SIZE)
            .map_err(|_| OtaTransportError::WorkspaceAllocation)?;
        bytes.resize(OTA_WORKSPACE_SIZE, 0);

        let stats = esp_alloc::HEAP.stats();
        crate::log_info_auto!(
            "ota",
            "Allocated {}-byte transport workspace; heap free={}",
            OTA_WORKSPACE_SIZE,
            stats.size.saturating_sub(stats.current_usage)
        );

        Ok(Self { bytes })
    }

    fn parts(&mut self) -> OtaWorkspaceParts<'_> {
        let (tcp_rx, rest) = self.bytes.split_at_mut(TCP_BUFFER_SIZE);
        let (tcp_tx, rest) = rest.split_at_mut(TCP_BUFFER_SIZE);
        let (redirect, rest) = rest.split_at_mut(REDIRECT_BUFFER_SIZE);
        let (response, rest) = rest.split_at_mut(RESPONSE_BUFFER_SIZE);
        let (tls_read, rest) = rest.split_at_mut(TLS_READ_BUFFER_SIZE);
        let (tls_write, rest) = rest.split_at_mut(TLS_WRITE_BUFFER_SIZE);
        debug_assert!(rest.is_empty());

        OtaWorkspaceParts {
            tcp_rx: tcp_rx.try_into().expect("OTA TCP RX workspace size"),
            tcp_tx: tcp_tx.try_into().expect("OTA TCP TX workspace size"),
            redirect: redirect.try_into().expect("OTA redirect workspace size"),
            response: response.try_into().expect("OTA response workspace size"),
            tls_read: tls_read.try_into().expect("OTA TLS read workspace size"),
            tls_write: tls_write.try_into().expect("OTA TLS write workspace size"),
        }
    }
}

impl Drop for OtaTransportWorkspace {
    fn drop(&mut self) {
        // Clear TLS records and signed redirect URLs before returning the
        // on-demand workspace to the shared allocator.
        for byte in self.bytes.iter_mut() {
            unsafe {
                core::ptr::write_volatile(byte, 0);
            }
        }
    }
}

struct OtaWorkspaceParts<'a> {
    tcp_rx: &'a mut [u8; TCP_BUFFER_SIZE],
    tcp_tx: &'a mut [u8; TCP_BUFFER_SIZE],
    redirect: &'a mut [u8; REDIRECT_BUFFER_SIZE],
    response: &'a mut [u8; RESPONSE_BUFFER_SIZE],
    tls_read: &'a mut [u8; TLS_READ_BUFFER_SIZE],
    tls_write: &'a mut [u8; TLS_WRITE_BUFFER_SIZE],
}

/// Adapter from the ESP32 hardware RNG to embedded-tls' rand_core 0.6 API.
/// TLS requests are only attempted after Wi-Fi has an IP configuration, so
/// the ESP32 RF entropy source is active while the generator is used.
struct EspTlsRng(Rng);

impl EspTlsRng {
    fn new() -> Self {
        Self(Rng::new())
    }
}

impl rand_core::RngCore for EspTlsRng {
    fn next_u32(&mut self) -> u32 {
        self.0.random()
    }

    fn next_u64(&mut self) -> u64 {
        (u64::from(self.next_u32()) << 32) | u64::from(self.next_u32())
    }

    fn fill_bytes(&mut self, dest: &mut [u8]) {
        for chunk in dest.chunks_mut(4) {
            let bytes = self.next_u32().to_le_bytes();
            chunk.copy_from_slice(&bytes[..chunk.len()]);
        }
    }

    fn try_fill_bytes(&mut self, dest: &mut [u8]) -> Result<(), rand_core::Error> {
        self.fill_bytes(dest);
        Ok(())
    }
}

impl rand_core::CryptoRng for EspTlsRng {}

/// Preserve the original embedded-tls error before Nanofish maps an IO error
/// to its coarse ErrorKind. This adapter is diagnostic only: it forwards the
/// same bytes and errors without changing transport behavior.
struct TlsIoDiagnostic<S> {
    inner: S,
}

impl<S> TlsIoDiagnostic<S> {
    fn new(inner: S) -> Self {
        Self { inner }
    }

    fn into_inner(self) -> S {
        self.inner
    }
}

impl<S> ErrorType for TlsIoDiagnostic<S>
where
    S: ErrorType,
{
    type Error = S::Error;
}

impl<S> Read for TlsIoDiagnostic<S>
where
    S: Read,
    S::Error: core::fmt::Debug,
{
    async fn read(&mut self, buffer: &mut [u8]) -> Result<usize, Self::Error> {
        match self.inner.read(buffer).await {
            Ok(read) => Ok(read),
            Err(error) => {
                crate::log_warn_auto!("ota-tls", "TLS application read failed: {:?}", error);
                Err(error)
            }
        }
    }
}

impl<S> Write for TlsIoDiagnostic<S>
where
    S: Write,
    S::Error: core::fmt::Debug,
{
    async fn write(&mut self, buffer: &[u8]) -> Result<usize, Self::Error> {
        match self.inner.write(buffer).await {
            Ok(written) => Ok(written),
            Err(error) => {
                crate::log_warn_auto!("ota-tls", "TLS application write failed: {:?}", error);
                Err(error)
            }
        }
    }

    async fn flush(&mut self) -> Result<(), Self::Error> {
        match self.inner.flush().await {
            Ok(()) => Ok(()),
            Err(error) => {
                crate::log_warn_auto!("ota-tls", "TLS application flush failed: {:?}", error);
                Err(error)
            }
        }
    }
}

/// Open an unverified TLS 1.3 session, run one bounded HTTP request, and
/// report the precise TLS error before Nanofish reduces it to ErrorKind.
async fn https_request<'a, 'b>(
    socket: TcpSocket<'a>,
    server_name: &str,
    request: HttpClientRequest<'_>,
    request_stage: &'static str,
    response_buffer: &'b mut [u8],
    tls_read_buffer: &'a mut [u8; TLS_READ_BUFFER_SIZE],
    tls_write_buffer: &'a mut [u8; TLS_WRITE_BUFFER_SIZE],
) -> Result<(nanofish::HttpResponse<'b>, usize), OtaTransportError> {
    let tls_config = TlsConfig::new().with_server_name(server_name);
    let mut rng = EspTlsRng::new();
    let mut tls = TlsConnection::new(socket, tls_read_buffer, tls_write_buffer);

    tls.open(TlsContext::new(
        &tls_config,
        UnsecureProvider::new::<Aes128GcmSha256>(&mut rng),
    ))
    .await
    .map_err(|error| {
        crate::log_warn_auto!("ota-tls", "TLS handshake failed: {:?}", error);
        OtaTransportError::TlsHandshake
    })?;

    let mut diagnostic = TlsIoDiagnostic::new(tls);
    let client = nanofish::HttpClient::<HTTP_REQUEST_BUFFER_SIZE>::with_options(
        nanofish::HttpClientOptions::default(),
    );
    let response_buffer_len = response_buffer.len();
    let result = client.request(&mut diagnostic, request, response_buffer).await;

    let tls = diagnostic.into_inner();
    if let Err((_socket, error)) = tls.close().await {
        crate::log_debug_auto!("ota-tls", "TLS close failed: {:?}", error);
    }

    result.map_err(|error| {
        crate::log_warn_auto!(
            "ota",
            "GitHub HTTP request failed during {} ({}-byte response buffer): {:?}",
            request_stage,
            response_buffer_len,
            error
        );
        OtaTransportError::HttpTransport
    })
}

/// Streaming counterpart used for the firmware image. The body sink and
/// Nanofish's bounded HTTP parser are unchanged.
async fn https_request_streaming<'a, K>(
    socket: TcpSocket<'a>,
    server_name: &str,
    request: HttpClientRequest<'_>,
    response_buffer: &mut [u8],
    tls_read_buffer: &'a mut [u8; TLS_READ_BUFFER_SIZE],
    tls_write_buffer: &'a mut [u8; TLS_WRITE_BUFFER_SIZE],
    sink: &mut K,
) -> Result<StreamedResponse, OtaTransportError>
where
    K: BodySink,
{
    let tls_config = TlsConfig::new().with_server_name(server_name);
    let mut rng = EspTlsRng::new();
    let mut tls = TlsConnection::new(socket, tls_read_buffer, tls_write_buffer);

    tls.open(TlsContext::new(
        &tls_config,
        UnsecureProvider::new::<Aes128GcmSha256>(&mut rng),
    ))
    .await
    .map_err(|error| {
        crate::log_warn_auto!("ota-tls", "TLS streaming handshake failed: {:?}", error);
        OtaTransportError::TlsHandshake
    })?;

    let mut diagnostic = TlsIoDiagnostic::new(tls);
    let client = nanofish::HttpClient::<HTTP_REQUEST_BUFFER_SIZE>::with_options(
        nanofish::HttpClientOptions::default(),
    );
    let result = client
        .request_streaming(&mut diagnostic, request, response_buffer, sink)
        .await;

    let tls = diagnostic.into_inner();
    if let Err((_socket, error)) = tls.close().await {
        crate::log_debug_auto!("ota-tls", "TLS stream close failed: {:?}", error);
    }

    result.map_err(|error| {
        crate::log_warn_auto!(
            "ota",
            "GitHub HTTP stream failed ({}-byte response buffer): {:?}",
            response_buffer.len(),
            error
        );
        OtaTransportError::HttpTransport
    })
}


pub const OTA_HOST: &str = GITHUB_HOST;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OtaTransportError {
    NetworkNotReady,
    DnsResolution,
    TcpConnect,
    HttpTransport,
    WorkspaceAllocation,
    TlsHandshake,
    InvalidHttpResponse,
    InvalidRedirect,
    Manifest(ManifestError),
    InvalidSignature,
    BodyTooLong,
    TransactionUnavailable,
    PersistentStateFailure,
    PendingCandidate,
    HardwareIdentityMismatch,
    HardwareRevisionUnavailable,
    FlashFailure(FlashOtaError),
    Install(InstallError),
}

async fn connect_tcp<'a>(
    stack: Stack<'static>,
    host: &str,
    port: u16,
    rx: &'a mut [u8; TCP_BUFFER_SIZE],
    tx: &'a mut [u8; TCP_BUFFER_SIZE],
) -> Result<TcpSocket<'a>, OtaTransportError> {
    if !stack.is_link_up() || stack.config_v4().is_none() {
        return Err(OtaTransportError::NetworkNotReady);
    }
    let addresses = stack
        .dns_query(host, DnsQueryType::A)
        .await
        .map_err(|_| OtaTransportError::DnsResolution)?;
    let address = addresses
        .first()
        .copied()
        .ok_or(OtaTransportError::DnsResolution)?;
    let mut socket = TcpSocket::new(stack, rx, tx);
    socket.set_timeout(Some(Duration::from_secs(30)));
    socket
        .connect(IpEndpoint::new(address, port))
        .await
        .map_err(|_| OtaTransportError::TcpConnect)?;
    Ok(socket)
}

fn path_for(channel: UpdateChannel, manifest: bool) -> &'static str {
    match manifest {
        true => match channel {
            UpdateChannel::Stable => "/Chandima-Prabhath/esp32-lunar/releases/download/stable-latest/manifest.bin",
            UpdateChannel::Development => "/Chandima-Prabhath/esp32-lunar/releases/download/dev-latest/manifest.bin",
        },
        false => match channel {
            UpdateChannel::Stable => "/Chandima-Prabhath/esp32-lunar/releases/download/stable-latest/firmware.bin",
            UpdateChannel::Development => "/Chandima-Prabhath/esp32-lunar/releases/download/dev-latest/firmware.bin",
        },
    }
}

fn request_for<'a>(
    host: &'a str,
    path: &'a str,
    query: Option<&'a str>,
) -> HttpClientRequest<'a> {
    HttpClientRequest {
        method: HttpMethod::GET,
        host,
        path,
        query,
        headers: &[],
        body: None,
    }
}

fn allowed_release_asset_host(host: &str) -> bool {
    RELEASE_ASSET_HOSTS
        .iter()
        .any(|allowed| host.eq_ignore_ascii_case(allowed))
}

async fn resolve_release_asset<'a, 'b>(
    stack: Stack<'static>,
    channel: UpdateChannel,
    manifest: bool,
    rx: &'a mut [u8; TCP_BUFFER_SIZE],
    tx: &'a mut [u8; TCP_BUFFER_SIZE],
    tls_read_buffer: &'a mut [u8; TLS_READ_BUFFER_SIZE],
    tls_write_buffer: &'a mut [u8; TLS_WRITE_BUFFER_SIZE],
    redirect_buffer: &'b mut [u8; REDIRECT_BUFFER_SIZE],
) -> Result<HttpEndpoint<'b>, OtaTransportError> {
    let socket = connect_tcp(stack, GITHUB_HOST, 443, rx, tx).await?;
    let path = path_for(channel, manifest);
    // GitHub's signed Location header can exceed 4 KiB. Reuse the caller-owned
    // 8 KiB redirect workspace for parsing
    // the response, then compact the Location value to its beginning in-place.
    // Capture its address and capacity before lending it to the HTTP client;
    // the returned response holds an exclusive borrow until it is dropped.
    let redirect_buffer_base = redirect_buffer.as_mut_ptr() as usize;
    let redirect_buffer_capacity = redirect_buffer.len();
    let (response, _) = https_request(
        socket,
        GITHUB_HOST,
        request_for(GITHUB_HOST, path, None),
        "release redirect",
        redirect_buffer,
        tls_read_buffer,
        tls_write_buffer,
    )
    .await?;

    if !matches!(response.status_code.as_u16(), 301 | 302 | 307 | 308) {
        return Err(OtaTransportError::InvalidRedirect);
    }

    let mut location_count = 0usize;
    for header in &response.headers {
        if header.name.eq_ignore_ascii_case("location") {
            location_count += 1;
        }
    }
    if location_count != 1 {
        return Err(OtaTransportError::InvalidRedirect);
    }
    let location = response
        .header("location")
        .ok_or(OtaTransportError::InvalidRedirect)?;
    if location.is_empty() {
        return Err(OtaTransportError::InvalidRedirect);
    }
    let location_len = location.len();
    let location_offset = (location.as_ptr() as usize)
        .checked_sub(redirect_buffer_base)
        .ok_or(OtaTransportError::InvalidRedirect)?;
    let location_end = location_offset
        .checked_add(location_len)
        .filter(|end| *end <= redirect_buffer_capacity)
        .ok_or(OtaTransportError::InvalidRedirect)?;
    drop(response);

    // copy_within supports overlapping source/destination and avoids a second
    // multi-kilobyte redirect allocation.
    redirect_buffer.copy_within(location_offset..location_end, 0);
    let location = str::from_utf8(&redirect_buffer[..location_len])
        .map_err(|_| OtaTransportError::InvalidRedirect)?;
    let endpoint = parse_endpoint(location).map_err(|_| OtaTransportError::InvalidRedirect)?;
    if endpoint.scheme != "https"
        || endpoint.port != 443
        || !allowed_release_asset_host(endpoint.host)
        || endpoint.query.is_none()
    {
        return Err(OtaTransportError::InvalidRedirect);
    }

    Ok(endpoint)
}

fn validate_response(
    response: &nanofish::HttpResponse<'_>,
    expected_length: u32,
    stage: &'static str,
) -> Result<(), OtaTransportError> {
    let headers = response.headers.iter().map(|header| (header.name, header.value));
    let status = response.status_code.as_u16();
    if let Err(error) = lunar_core::ota_http::validate_response(status, headers, expected_length) {
        crate::log_warn_auto!(
            "ota",
            "{} response rejected: status={} expected_length={} policy_error={:?}",
            stage,
            status,
            expected_length,
            error
        );
        for header in &response.headers {
            if [
                "content-length",
                "content-type",
                "transfer-encoding",
                "content-encoding",
                "content-range",
                "location",
                "trailer",
            ]
            .iter()
            .any(|name| header.name.eq_ignore_ascii_case(name))
            {
                crate::log_warn_auto!(
                    "ota",
                    "{} response header {}: {}",
                    stage,
                    header.name,
                    header.value
                );
            }
        }
        return Err(OtaTransportError::InvalidHttpResponse);
    }
    Ok(())
}

fn map_transaction_error(error: TransactionError<Infallible, FlashOtaError>) -> OtaTransportError {
    match error {
        TransactionError::Preflight(error) => OtaTransportError::Install(error),
        TransactionError::Flash(error) => OtaTransportError::FlashFailure(error),
        TransactionError::Source(never) => match never {},
    }
}

pub async fn fetch_manifest(
    stack: Stack<'static>,
    channel: UpdateChannel,
    workspace: &mut OtaTransportWorkspace,
) -> Result<SignedUpdateManifest, OtaTransportError> {
    let mut buffers = workspace.parts();
    let endpoint = resolve_release_asset(
        stack,
        channel,
        true,
        &mut *buffers.tcp_rx,
        &mut *buffers.tcp_tx,
        &mut *buffers.tls_read,
        &mut *buffers.tls_write,
        &mut *buffers.redirect,
    )
    .await?;

    let socket = connect_tcp(
        stack,
        endpoint.host,
        endpoint.port,
        &mut *buffers.tcp_rx,
        &mut *buffers.tcp_tx,
    )
    .await?;
    let (response, _) = https_request(
        socket,
        endpoint.host,
        request_for(endpoint.host, endpoint.path, endpoint.query),
        "manifest asset",
        &mut *buffers.response,
        &mut *buffers.tls_read,
        &mut *buffers.tls_write,
    )
    .await?;

    validate_response(&response, SIGNED_MANIFEST_SIZE as u32, "manifest")?;
    let body = response.body.as_bytes();
    if body.len() != SIGNED_MANIFEST_SIZE {
        crate::log_warn_auto!(
            "ota",
            "Manifest body length mismatch: actual={} expected={}",
            body.len(),
            SIGNED_MANIFEST_SIZE
        );
        return Err(OtaTransportError::InvalidHttpResponse);
    }
    let signed = SignedUpdateManifest::parse(body).map_err(OtaTransportError::Manifest)?;
    if !signed.verify_release_key() {
        return Err(OtaTransportError::InvalidSignature);
    }
    Ok(signed)
}

struct FlashBodySink<'a, F, H, V>
where
    F: OtaFlash<Error = FlashOtaError>,
    H: Sha256Engine,
    V: InstalledImageValidator<F>,
{
    transaction: Option<OtaTransaction<'a, F, H, V>>,
    expected_length: u32,
    failure: Option<OtaTransportError>,
    received_bytes: u32,
}

impl<'a, F, H, V> FlashBodySink<'a, F, H, V>
where
    F: OtaFlash<Error = FlashOtaError>,
    H: Sha256Engine,
    V: InstalledImageValidator<F>,
{
    fn new(transaction: OtaTransaction<'a, F, H, V>, expected_length: u32) -> Self {
        Self {
            transaction: Some(transaction),
            expected_length,
            failure: None,
            received_bytes: 0,
        }
    }

    fn fail(&mut self, error: OtaTransportError) -> nanofish::Error {
        self.failure = Some(error);
        nanofish::Error::InvalidResponse("OTA response rejected")
    }
}

impl<F, H, V> BodySink for FlashBodySink<'_, F, H, V>
where
    F: OtaFlash<Error = FlashOtaError>,
    H: Sha256Engine,
    V: InstalledImageValidator<F>,
{
    async fn head(&mut self, response: &nanofish::HttpResponse<'_>) -> Result<(), nanofish::Error> {
        if let Err(error) = validate_response(response, self.expected_length, "firmware image") {
            return Err(self.fail(error));
        }
        let Some(transaction) = self.transaction.as_mut() else {
            return Err(self.fail(OtaTransportError::TransactionUnavailable));
        };
        crate::platform::device_status::set_stage(crate::platform::device_status::OtaStage::Installing);
        if let Err(error) = transaction.start() {
            return Err(self.fail(map_transaction_error(error)));
        }
        crate::platform::device_status::set_stage(crate::platform::device_status::OtaStage::Downloading);
        Ok(())
    }

    async fn chunk(&mut self, data: &[u8]) -> Result<(), nanofish::Error> {
        let Some(transaction) = self.transaction.as_mut() else {
            return Err(self.fail(OtaTransportError::TransactionUnavailable));
        };
        if let Err(error) = transaction.push(data) {
            return Err(self.fail(map_transaction_error(error)));
        }
        self.received_bytes = self.received_bytes.saturating_add(data.len() as u32);
        crate::platform::device_status::set_download_progress(self.received_bytes, self.expected_length);
        Ok(())
    }
}

pub async fn stream_image<F, H, V>(
    stack: Stack<'static>,
    channel: UpdateChannel,
    prepared: &PreparedUpdate,
    transaction: OtaTransaction<'_, F, H, V>,
    workspace: &mut OtaTransportWorkspace,
) -> Result<(), OtaTransportError>
where
    F: OtaFlash<Error = FlashOtaError>,
    H: Sha256Engine,
    V: InstalledImageValidator<F>,
{
    let mut buffers = workspace.parts();
    let endpoint = resolve_release_asset(
        stack,
        channel,
        false,
        &mut *buffers.tcp_rx,
        &mut *buffers.tcp_tx,
        &mut *buffers.tls_read,
        &mut *buffers.tls_write,
        &mut *buffers.redirect,
    )
    .await?;

    let socket = connect_tcp(
        stack,
        endpoint.host,
        endpoint.port,
        &mut *buffers.tcp_rx,
        &mut *buffers.tcp_tx,
    )
    .await?;
    let expected = prepared.image_size();
    let mut sink = FlashBodySink::new(transaction, expected);

    let streamed: StreamedResponse = match https_request_streaming(
        socket,
        endpoint.host,
        request_for(endpoint.host, endpoint.path, endpoint.query),
        &mut *buffers.response,
        &mut *buffers.tls_read,
        &mut *buffers.tls_write,
        &mut sink,
    )
    .await
    {
        Ok(response) => response,
        Err(error) => return Err(sink.failure.unwrap_or(error)),
    };

    if streamed.status_code != StatusCode::Ok || streamed.body_len != expected as usize {
        return Err(OtaTransportError::InvalidHttpResponse);
    }
    crate::platform::device_status::set_stage(crate::platform::device_status::OtaStage::Verifying);
    let transaction = sink
        .transaction
        .take()
        .ok_or(OtaTransportError::TransactionUnavailable)?;
    transaction.finish().map_err(map_transaction_error)
}
