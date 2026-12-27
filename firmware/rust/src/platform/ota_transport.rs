//! Fixed-origin HTTPS OTA transport. TLS peer verification is deliberately
//! disabled; the signed manifest is the only firmware-authenticity authority.

use embassy_net::{dns::DnsQueryType, tcp::TcpSocket, IpEndpoint, Stack};
use embassy_time::Duration;
use esp_hal::rng::Rng;
use lunar_core::ota::{
    InstallError, InstalledImageValidator, OtaFlash, OtaTransaction, PreparedUpdate,
    Sha256Engine, TransactionError, OTA_CHUNK_SIZE,
};
use lunar_core::update::{ManifestError, SignedUpdateManifest, UpdateChannel, SIGNED_MANIFEST_SIZE};
use nanofish::{
    client::{BodySink, StreamedResponse},
    Error as HttpError, HttpClientRequest, HttpMethod, HttpResponse, HttpTlsClient, StatusCode,
};
use rand_core::{CryptoRng, RngCore};
use core::convert::Infallible;

pub const OTA_HOST: &str = "esp32-lunar.princehans-private.workers.dev";
const TCP_BUFFER_SIZE: usize = 2048;
const REQUEST_BUFFER_SIZE: usize = 512;
const TLS_READ_BUFFER_SIZE: usize = 16_640;
const TLS_WRITE_BUFFER_SIZE: usize = 4096;

type OtaTlsClient = HttpTlsClient<'static, WifiEntropyRng, REQUEST_BUFFER_SIZE, TLS_READ_BUFFER_SIZE, TLS_WRITE_BUFFER_SIZE>;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OtaTransportError {
    NetworkNotReady,
    DnsResolution,
    TcpConnect,
    HttpTransport,
    InvalidHttpResponse,
    Manifest(ManifestError),
    InvalidSignature,
    BodyTooLong,
    TransactionUnavailable,
    PersistentStateFailure,
    PendingCandidate,
    FlashFailure,
    Install(InstallError),
}

/// ESP32's RNG has physical entropy while the Wi-Fi RF subsystem is enabled.
/// connect_tcp checks link and DHCP readiness before this source is used.
struct WifiEntropyRng(Rng);

impl RngCore for WifiEntropyRng {
    fn next_u32(&mut self) -> u32 { self.0.random() }
    fn next_u64(&mut self) -> u64 {
        ((self.0.random() as u64) << 32) | self.0.random() as u64
    }
    fn fill_bytes(&mut self, dest: &mut [u8]) { self.0.read(dest); }
    fn try_fill_bytes(&mut self, dest: &mut [u8]) -> Result<(), rand_core::Error> {
        self.0.read(dest);
        Ok(())
    }
}
impl CryptoRng for WifiEntropyRng {}

async fn connect_tcp<'a>(
    stack: Stack<'static>,
    rx: &'a mut [u8; TCP_BUFFER_SIZE],
    tx: &'a mut [u8; TCP_BUFFER_SIZE],
) -> Result<TcpSocket<'a>, OtaTransportError> {
    if !stack.is_link_up() || stack.config_v4().is_none() {
        return Err(OtaTransportError::NetworkNotReady);
    }
    let addresses = stack.dns_query(OTA_HOST, DnsQueryType::A).await
        .map_err(|_| OtaTransportError::DnsResolution)?;
    let address = addresses.first().copied().ok_or(OtaTransportError::DnsResolution)?;
    let mut socket = TcpSocket::new(stack, rx, tx);
    socket.set_timeout(Some(Duration::from_secs(30)));
    socket.connect(IpEndpoint::new(address, 443)).await
        .map_err(|_| OtaTransportError::TcpConnect)?;
    Ok(socket)
}

fn path_for(channel: UpdateChannel, manifest: bool) -> &'static str {
    match (channel, manifest) {
        (UpdateChannel::Stable, true) => "/rust-v3/stable/latest/manifest.bin",
        (UpdateChannel::Stable, false) => "/rust-v3/stable/latest/firmware.bin",
        (UpdateChannel::Development, true) => "/rust-v3/development/latest/manifest.bin",
        (UpdateChannel::Development, false) => "/rust-v3/development/latest/firmware.bin",
    }
}

fn request_for(channel: UpdateChannel, manifest: bool) -> HttpClientRequest<'static> {
    HttpClientRequest {
        method: HttpMethod::GET,
        host: OTA_HOST,
        path: path_for(channel, manifest),
        query: None,
        headers: &[],
        body: None,
    }
}

fn validate_response(
    response: &HttpResponse<'_>,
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

fn map_transaction_error<E>(
    error: TransactionError<Infallible, E>,
) -> OtaTransportError {
    match error {
        TransactionError::Preflight(error) => OtaTransportError::Install(error),
        TransactionError::Flash(_) => OtaTransportError::FlashFailure,
        TransactionError::Source(never) => match never {},
    }
}

pub async fn fetch_manifest(
    stack: Stack<'static>,
    channel: UpdateChannel,
) -> Result<SignedUpdateManifest, OtaTransportError> {
    let mut rx = [0u8; TCP_BUFFER_SIZE];
    let mut tx = [0u8; TCP_BUFFER_SIZE];
    let socket = connect_tcp(stack, &mut rx, &mut tx).await?;
    let mut client = OtaTlsClient::unverified(WifiEntropyRng(Rng::new()));
    let mut response_buffer = [0u8; 2048];
    let (response, _) = client.request(
        socket, OTA_HOST, request_for(channel, true), &mut response_buffer
    ).await.map_err(|_| OtaTransportError::HttpTransport)?;
    validate_response(&response, SIGNED_MANIFEST_SIZE as u32)?;
    let body = response.body.as_bytes();
    if body.len() != SIGNED_MANIFEST_SIZE { return Err(OtaTransportError::InvalidHttpResponse); }
    let signed = SignedUpdateManifest::parse(body).map_err(OtaTransportError::Manifest)?;
    if !signed.verify_release_key() { return Err(OtaTransportError::InvalidSignature); }
    Ok(signed)
}

struct FlashBodySink<'a, F, H, V>
where
    F: OtaFlash,
    H: Sha256Engine,
    V: InstalledImageValidator<F>,
{
    transaction: Option<OtaTransaction<'a, F, H, V>>,
    expected_length: u32,
    failure: Option<OtaTransportError>,
}

impl<'a, F, H, V> FlashBodySink<'a, F, H, V>
where
    F: OtaFlash,
    H: Sha256Engine,
    V: InstalledImageValidator<F>,
{
    fn new(transaction: OtaTransaction<'a, F, H, V>, expected_length: u32) -> Self {
        Self { transaction: Some(transaction), expected_length, failure: None }
    }

    fn fail(&mut self, error: OtaTransportError) -> HttpError {
        self.failure = Some(error);
        HttpError::InvalidResponse("OTA response rejected")
    }
}

impl<F, H, V> BodySink for FlashBodySink<'_, F, H, V>
where
    F: OtaFlash,
    H: Sha256Engine,
    V: InstalledImageValidator<F>,
{
    async fn head(&mut self, response: &HttpResponse<'_>) -> Result<(), HttpError> {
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

    async fn chunk(&mut self, data: &[u8]) -> Result<(), HttpError> {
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
    F: OtaFlash,
    H: Sha256Engine,
    V: InstalledImageValidator<F>,
{
    let mut rx = [0u8; TCP_BUFFER_SIZE];
    let mut tx = [0u8; TCP_BUFFER_SIZE];
    let socket = connect_tcp(stack, &mut rx, &mut tx).await?;
    let mut client = OtaTlsClient::unverified(WifiEntropyRng(Rng::new()));
    let mut response_buffer = [0u8; 2048];
    let expected = prepared.image_size();
    let mut sink = FlashBodySink::new(transaction, expected);
    let streamed: StreamedResponse = match client.request_streaming(
        socket, OTA_HOST, request_for(channel, false), &mut response_buffer, &mut sink
    ).await {
        Ok(response) => response,
        Err(_) => return Err(sink.failure.unwrap_or(OtaTransportError::HttpTransport)),
    };
    if streamed.status_code != StatusCode::Ok || streamed.body_len != expected as usize {
        return Err(OtaTransportError::InvalidHttpResponse);
    }
    let transaction = sink.transaction.take().ok_or(OtaTransportError::TransactionUnavailable)?;
    transaction.finish().map_err(map_transaction_error)
}
