//! Fixed-origin HTTPS OTA transport. TLS peer verification is deliberately
//! disabled; the signed manifest is the only firmware-authenticity authority.

use core::{cmp::min, convert::Infallible, fmt::Write as FmtWrite};

use embassy_net::{dns::DnsQueryType, tcp::TcpSocket, IpEndpoint, Stack};
use embassy_time::Duration;
use embedded_io_async::{Read, Write};
use embedded_tls::{Aes128GcmSha256, TlsConfig, TlsConnection, TlsContext, UnsecureProvider};
use esp_hal::rng::Rng;
use lunar_core::{
    ota::{InstallError, InstalledImageValidator, OtaFlash, OtaTransaction, PreparedUpdate, Sha256Engine, TransactionError, OTA_CHUNK_SIZE},
    update::{http::{parse_response_head, validate_object_response, ParseError, ResponseHead, MAX_HEADER_BYTES}, ManifestError, SignedUpdateManifest, UpdateChannel, SIGNED_MANIFEST_SIZE},
};
use rand_core::{CryptoRng, RngCore};

pub const OTA_HOST: &str = "esp32-lunar.princehans-private.workers.dev";
const TCP_BUFFER_SIZE: usize = 2048;
const TLS_READ_BUFFER_SIZE: usize = 16_640;
const TLS_WRITE_BUFFER_SIZE: usize = 4096;
const REQUEST_BUFFER_SIZE: usize = 512;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OtaTransportError {
    NetworkNotReady, DnsResolution, TcpConnect, TlsHandshake, TlsIo,
    Http(ParseError), Manifest(ManifestError), InvalidSignature,
    UnexpectedEof, BodyTooLong, RequestEncoding, FlashFailure, Install(InstallError),
}

struct WifiEntropyRng(Rng);
impl RngCore for WifiEntropyRng {
    fn next_u32(&mut self) -> u32 { self.0.random() }
    fn next_u64(&mut self) -> u64 { ((self.0.random() as u64) << 32) | self.0.random() as u64 }
    fn fill_bytes(&mut self, dest: &mut [u8]) { self.0.read(dest); }
    fn try_fill_bytes(&mut self, dest: &mut [u8]) -> Result<(), rand_core::Error> {
        self.0.read(dest); Ok(())
    }
}
impl CryptoRng for WifiEntropyRng {}

async fn connect_tls<'a>(
    stack: Stack<'static>,
    tcp_rx: &'a mut [u8; TCP_BUFFER_SIZE],
    tcp_tx: &'a mut [u8; TCP_BUFFER_SIZE],
    tls_rx: &'a mut [u8; TLS_READ_BUFFER_SIZE],
    tls_tx: &'a mut [u8; TLS_WRITE_BUFFER_SIZE],
) -> Result<TlsConnection<'a, TcpSocket<'a>, Aes128GcmSha256>, OtaTransportError> {
    if !stack.is_link_up() || !stack.is_config_up() { return Err(OtaTransportError::NetworkNotReady); }
    let addresses = stack.dns_query(OTA_HOST, DnsQueryType::A).await.map_err(|_| OtaTransportError::DnsResolution)?;
    let address = addresses.first().copied().ok_or(OtaTransportError::DnsResolution)?;
    let mut socket = TcpSocket::new(stack, tcp_rx, tcp_tx);
    socket.set_timeout(Some(Duration::from_secs(30)));
    socket.connect(IpEndpoint::new(address, 443)).await.map_err(|_| OtaTransportError::TcpConnect)?;
    let config = TlsConfig::new().with_server_name(OTA_HOST);
    let mut tls = TlsConnection::new(socket, tls_rx, tls_tx);
    let provider = UnsecureProvider::new::<Aes128GcmSha256>(WifiEntropyRng(Rng::new()));
    tls.open(TlsContext::new(&config, provider)).await.map_err(|_| OtaTransportError::TlsHandshake)?;
    Ok(tls)
}

fn path_for(channel: UpdateChannel, manifest: bool) -> &'static str {
    match (channel, manifest) {
        (UpdateChannel::Stable, true) => "/rust-v3/stable/latest/manifest.bin",
        (UpdateChannel::Stable, false) => "/rust-v3/stable/latest/firmware.bin",
        (UpdateChannel::Development, true) => "/rust-v3/development/latest/manifest.bin",
        (UpdateChannel::Development, false) => "/rust-v3/development/latest/firmware.bin",
    }
}

async fn send_get(tls: &mut TlsConnection<'_, TcpSocket<'_>, Aes128GcmSha256>, path: &str) -> Result<(), OtaTransportError> {
    let mut request: heapless::String<REQUEST_BUFFER_SIZE> = heapless::String::new();
    write!(request, "GET {path} HTTP/1.1\r\nHost: {OTA_HOST}\r\nAccept: application/octet-stream\r\nConnection: close\r\nUser-Agent: Lunar-ESP32/3\r\n\r\n")
        .map_err(|_| OtaTransportError::RequestEncoding)?;
    tls.write_all(request.as_bytes()).await.map_err(|_| OtaTransportError::TlsIo)?;
    tls.flush().await.map_err(|_| OtaTransportError::TlsIo)
}

async fn read_response_head<S: Read>(
    stream: &mut S,
    buffer: &mut [u8; MAX_HEADER_BYTES],
) -> Result<(ResponseHead, usize, usize), OtaTransportError> {
    let mut used = 0usize;
    loop {
        if used == buffer.len() { return Err(OtaTransportError::Http(ParseError::HeaderTooLarge)); }
        let count = stream.read(&mut buffer[used..]).await.map_err(|_| OtaTransportError::TlsIo)?;
        if count == 0 { return Err(OtaTransportError::UnexpectedEof); }
        used += count;
        match parse_response_head(&buffer[..used]) {
            Ok((head, consumed)) => return Ok((head, consumed, used - consumed)),
            Err(ParseError::Incomplete) => {},
            Err(error) => return Err(OtaTransportError::Http(error)),
        }
    }
}

fn map_transaction_error<E>(error: TransactionError<Infallible, E>) -> OtaTransportError {
    match error {
        TransactionError::Preflight(error) => OtaTransportError::Install(error),
        TransactionError::Flash(_) => OtaTransportError::FlashFailure,
        TransactionError::Source(never) => match never {},
    }
}

pub async fn fetch_manifest(stack: Stack<'static>, channel: UpdateChannel) -> Result<SignedUpdateManifest, OtaTransportError> {
    let mut tcp_rx = [0u8; TCP_BUFFER_SIZE];
    let mut tcp_tx = [0u8; TCP_BUFFER_SIZE];
    let mut tls_rx = [0u8; TLS_READ_BUFFER_SIZE];
    let mut tls_tx = [0u8; TLS_WRITE_BUFFER_SIZE];
    let mut tls = connect_tls(stack, &mut tcp_rx, &mut tcp_tx, &mut tls_rx, &mut tls_tx).await?;
    send_get(&mut tls, path_for(channel, true)).await?;
    let mut headers = [0u8; MAX_HEADER_BYTES];
    let (head, consumed, buffered) = read_response_head(&mut tls, &mut headers).await?;
    validate_object_response(&head, SIGNED_MANIFEST_SIZE as u32).map_err(OtaTransportError::Http)?;
    if buffered > SIGNED_MANIFEST_SIZE { return Err(OtaTransportError::BodyTooLong); }
    let mut bytes = [0u8; SIGNED_MANIFEST_SIZE];
    bytes[..buffered].copy_from_slice(&headers[consumed..consumed + buffered]);
    let mut received = buffered;
    while received < bytes.len() {
        let count = tls.read(&mut bytes[received..]).await.map_err(|_| OtaTransportError::TlsIo)?;
        if count == 0 { return Err(OtaTransportError::UnexpectedEof); }
        received += count;
    }
    let signed = SignedUpdateManifest::parse(&bytes).map_err(OtaTransportError::Manifest)?;
    if !signed.verify_release_key() { return Err(OtaTransportError::InvalidSignature); }
    Ok(signed)
}

pub async fn stream_image<F, H, V>(
    stack: Stack<'static>,
    channel: UpdateChannel,
    prepared: &PreparedUpdate,
    mut transaction: OtaTransaction<'_, F, H, V>,
) -> Result<(), OtaTransportError>
where F: OtaFlash, H: Sha256Engine, V: InstalledImageValidator<F> {
    let mut tcp_rx = [0u8; TCP_BUFFER_SIZE];
    let mut tcp_tx = [0u8; TCP_BUFFER_SIZE];
    let mut tls_rx = [0u8; TLS_READ_BUFFER_SIZE];
    let mut tls_tx = [0u8; TLS_WRITE_BUFFER_SIZE];
    let mut tls = connect_tls(stack, &mut tcp_rx, &mut tcp_tx, &mut tls_rx, &mut tls_tx).await?;
    send_get(&mut tls, path_for(channel, false)).await?;
    let mut headers = [0u8; MAX_HEADER_BYTES];
    let (head, consumed, buffered) = read_response_head(&mut tls, &mut headers).await?;
    let expected = prepared.image_size();
    validate_object_response(&head, expected).map_err(OtaTransportError::Http)?;
    if buffered > expected as usize { return Err(OtaTransportError::BodyTooLong); }
    transaction.start().map_err(map_transaction_error)?;
    if buffered > 0 {
        transaction.push(&headers[consumed..consumed + buffered]).map_err(map_transaction_error)?;
    }
    let mut body = [0u8; OTA_CHUNK_SIZE];
    while transaction.received_bytes() < expected {
        let remaining = (expected - transaction.received_bytes()) as usize;
        let count = tls.read(&mut body[..min(remaining, body.len())]).await.map_err(|_| OtaTransportError::TlsIo)?;
        if count == 0 { return Err(OtaTransportError::UnexpectedEof); }
        transaction.push(&body[..count]).map_err(map_transaction_error)?;
    }
    transaction.finish().map_err(map_transaction_error)
}
