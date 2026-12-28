//! HTTPS OTA transport using GitHub Releases and a signed firmware manifest.
//!
//! TLS 1.3 encrypts the transfer but deliberately does not authenticate the
//! HTTPS server certificate. Firmware authenticity is established separately
//! by the embedded Ed25519 release key and the signed image digest.

use core::{convert::Infallible, str};

use embassy_net::{dns::DnsQueryType, tcp::TcpSocket, IpEndpoint, Stack};
use embassy_time::Duration;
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
    parse_endpoint, HttpClientRequest, HttpMethod, HttpEndpoint, HttpTlsClient, StatusCode,
};
use esp_hal::rng::Rng;

const GITHUB_HOST: &str = "github.com";
const RELEASE_ASSET_HOSTS: [&str; 2] = [
    "release-assets.githubusercontent.com",
    "objects.githubusercontent.com",
];
const TCP_BUFFER_SIZE: usize = 2048;
const RESPONSE_BUFFER_SIZE: usize = 2048;
const REDIRECT_BUFFER_SIZE: usize = 2048;

// Nanofish stores these record buffers inside its async connection future.
// They therefore contribute to the statically allocated Embassy task future
// and its poll-time working set; they are not separately heap allocated.
// Keep the record workspace at 4 KiB instead of reserving 16 KiB per direction.
// TLS peers may split handshake data across records, so a protocol-maximum
// record buffer is not required. GitHub's signed redirect URL needs more than
// the 512-byte small request buffer, so size the request buffer independently.
type EspHttpTlsClient<'a> = HttpTlsClient<'a, EspTlsRng, 2048, 4096, 2048>;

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

pub const OTA_HOST: &str = GITHUB_HOST;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OtaTransportError {
    NetworkNotReady,
    DnsResolution,
    TcpConnect,
    HttpTransport,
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

async fn resolve_release_asset<'a>(
    stack: Stack<'static>,
    channel: UpdateChannel,
    manifest: bool,
    redirect_buffer: &'a mut [u8; REDIRECT_BUFFER_SIZE],
) -> Result<HttpEndpoint<'a>, OtaTransportError> {
    let mut rx = [0u8; TCP_BUFFER_SIZE];
    let mut tx = [0u8; TCP_BUFFER_SIZE];
    let socket = connect_tcp(stack, GITHUB_HOST, 443, &mut rx, &mut tx).await?;
    let mut client: EspHttpTlsClient<'_> = HttpTlsClient::unverified(EspTlsRng::new());
    let mut response_buffer = [0u8; RESPONSE_BUFFER_SIZE];
    let path = path_for(channel, manifest);
    let (response, _) = client
        .request(
            socket,
            GITHUB_HOST,
            request_for(GITHUB_HOST, path, None),
            &mut response_buffer,
        )
        .await
        .map_err(|error| {
            crate::log_warn_auto!("ota", "GitHub release HTTP/TLS request failed: {:?}", error);
            OtaTransportError::HttpTransport
        })?;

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
    if location.is_empty() || location.len() > redirect_buffer.len() {
        return Err(OtaTransportError::InvalidRedirect);
    }
    redirect_buffer[..location.len()].copy_from_slice(location.as_bytes());
    let location_len = location.len();
    drop(response);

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
) -> Result<(), OtaTransportError> {
    if response.status_code != StatusCode::Ok {
        return Err(OtaTransportError::InvalidHttpResponse);
    }
    let mut content_length_count = 0usize;
    let mut content_type_count = 0usize;
    for header in &response.headers {
        if header.name.eq_ignore_ascii_case("content-length") {
            content_length_count += 1;
        } else if header.name.eq_ignore_ascii_case("content-type") {
            content_type_count += 1;
        } else if header.name.eq_ignore_ascii_case("transfer-encoding")
            || header.name.eq_ignore_ascii_case("content-encoding")
            || header.name.eq_ignore_ascii_case("content-range")
            || header.name.eq_ignore_ascii_case("location")
            || header.name.eq_ignore_ascii_case("trailer")
        {
            return Err(OtaTransportError::InvalidHttpResponse);
        }
    }
    if content_length_count != 1
        || response.content_length() != Some(expected_length as usize)
        || content_type_count != 1
        || response.content_type() != Some("application/octet-stream")
    {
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
) -> Result<SignedUpdateManifest, OtaTransportError> {
    let mut redirect_buffer = [0u8; REDIRECT_BUFFER_SIZE];
    let endpoint = resolve_release_asset(stack, channel, true, &mut redirect_buffer).await?;

    let mut rx = [0u8; TCP_BUFFER_SIZE];
    let mut tx = [0u8; TCP_BUFFER_SIZE];
    let socket = connect_tcp(stack, endpoint.host, endpoint.port, &mut rx, &mut tx).await?;
    let mut client: EspHttpTlsClient<'_> = HttpTlsClient::unverified(EspTlsRng::new());
    let mut response_buffer = [0u8; RESPONSE_BUFFER_SIZE];
    let (response, _) = client
        .request(
            socket,
            endpoint.host,
            request_for(endpoint.host, endpoint.path, endpoint.query),
            &mut response_buffer,
        )
        .await
        .map_err(|error| {
            crate::log_warn_auto!("ota", "GitHub manifest HTTP/TLS request failed: {:?}", error);
            OtaTransportError::HttpTransport
        })?;

    validate_response(&response, SIGNED_MANIFEST_SIZE as u32)?;
    let body = response.body.as_bytes();
    if body.len() != SIGNED_MANIFEST_SIZE {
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
        if let Err(error) = validate_response(response, self.expected_length) {
            return Err(self.fail(error));
        }
        let Some(transaction) = self.transaction.as_mut() else {
            return Err(self.fail(OtaTransportError::TransactionUnavailable));
        };
        if let Err(error) = transaction.start() {
            return Err(self.fail(map_transaction_error(error)));
        }
        Ok(())
    }

    async fn chunk(&mut self, data: &[u8]) -> Result<(), nanofish::Error> {
        let Some(transaction) = self.transaction.as_mut() else {
            return Err(self.fail(OtaTransportError::TransactionUnavailable));
        };
        if let Err(error) = transaction.push(data) {
            return Err(self.fail(map_transaction_error(error)));
        }
        Ok(())
    }
}

pub async fn stream_image<F, H, V>(
    stack: Stack<'static>,
    channel: UpdateChannel,
    prepared: &PreparedUpdate,
    transaction: OtaTransaction<'_, F, H, V>,
) -> Result<(), OtaTransportError>
where
    F: OtaFlash<Error = FlashOtaError>,
    H: Sha256Engine,
    V: InstalledImageValidator<F>,
{
    let mut redirect_buffer = [0u8; REDIRECT_BUFFER_SIZE];
    let endpoint = resolve_release_asset(stack, channel, false, &mut redirect_buffer).await?;

    let mut rx = [0u8; TCP_BUFFER_SIZE];
    let mut tx = [0u8; TCP_BUFFER_SIZE];
    let socket = connect_tcp(stack, endpoint.host, endpoint.port, &mut rx, &mut tx).await?;
    let mut client: EspHttpTlsClient<'_> = HttpTlsClient::unverified(EspTlsRng::new());
    let mut response_buffer = [0u8; RESPONSE_BUFFER_SIZE];
    let expected = prepared.image_size();
    let mut sink = FlashBodySink::new(transaction, expected);

    let streamed: StreamedResponse = match client
        .request_streaming(
            socket,
            endpoint.host,
            request_for(endpoint.host, endpoint.path, endpoint.query),
            &mut response_buffer,
            &mut sink,
        )
        .await
    {
        Ok(response) => response,
        Err(error) => {
            crate::log_warn_auto!("ota", "GitHub firmware HTTP/TLS stream failed: {:?}", error);
            return Err(sink.failure.unwrap_or(OtaTransportError::HttpTransport));
        },
    };

    if streamed.status_code != StatusCode::Ok || streamed.body_len != expected as usize {
        return Err(OtaTransportError::InvalidHttpResponse);
    }
    let transaction = sink
        .transaction
        .take()
        .ok_or(OtaTransportError::TransactionUnavailable)?;
    transaction.finish().map_err(map_transaction_error)
}
