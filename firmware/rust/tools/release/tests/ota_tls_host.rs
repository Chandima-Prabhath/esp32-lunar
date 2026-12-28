use std::{
    future::Future,
    io,
    net::TcpStream,
    path::PathBuf,
    process::{Child, Command, Stdio},
    task::{Context, Poll, Waker},
    thread,
    time::Duration,
};

use embedded_io::ErrorType;
use embedded_io_async::{Read, Write};
use nanofish::{
    client::BodySink, parse_endpoint, Error as HttpError, HttpClientRequest, HttpMethod,
    HttpTlsClient, StatusCode,
};
use rand_core::{CryptoRng, RngCore};
use lunar_core::crypto::Sha256State;

const REQUEST_BYTES: usize = 8192;
const REDIRECT_RESPONSE_BYTES: usize = 8192;
const RESPONSE_BYTES: usize = 2048;
// Match embedded-tls' documented maximum encrypted TLS record capacity.
const TLS_READ_BYTES: usize = 16_640;
const TLS_WRITE_BYTES: usize = 2048;
const PAYLOAD_BYTES: usize = 256 * 1024;

struct TestRng(u64);

// This deterministic RNG is only for a local, unverified TLS test fixture.
// Production firmware uses the ESP32 hardware RNG.
impl RngCore for TestRng {
    fn next_u32(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 as u32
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
impl CryptoRng for TestRng {}

struct BlockingTcpStream(TcpStream);

impl ErrorType for BlockingTcpStream {
    type Error = io::Error;
}

impl Read for BlockingTcpStream {
    async fn read(&mut self, buf: &mut [u8]) -> Result<usize, Self::Error> {
        io::Read::read(&mut self.0, buf)
    }
}

impl Write for BlockingTcpStream {
    async fn write(&mut self, buf: &[u8]) -> Result<usize, Self::Error> {
        io::Write::write(&mut self.0, buf)
    }

    async fn flush(&mut self) -> Result<(), Self::Error> {
        io::Write::flush(&mut self.0)
    }
}

fn block_on<F: Future>(future: F) -> F::Output {
    let mut future = Box::pin(future);
    let mut context = Context::from_waker(Waker::noop());
    loop {
        match future.as_mut().poll(&mut context) {
            Poll::Ready(output) => return output,
            Poll::Pending => thread::yield_now(),
        }
    }
}

struct FixtureServer {
    child: Child,
    directory: PathBuf,
}

impl Drop for FixtureServer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        if thread::panicking() {
            let log_path = self.directory.join("server.log");
            if let Ok(log) = std::fs::read_to_string(log_path) {
                eprintln!("TLS fixture server log:\\n{log}");
            }
        } else {
            let _ = std::fs::remove_dir_all(&self.directory);
        }
    }
}

fn start_fixture() -> (FixtureServer, u16, u16) {
    let directory = std::env::temp_dir().join(format!("lunar-ota-tls-{}", std::process::id()));
    std::fs::create_dir_all(&directory).expect("create TLS fixture directory");
    let cert = directory.join("fixture-cert.pem");
    let key = directory.join("fixture-key.pem");
    let ready = directory.join("ready.txt");
    let server_log = std::fs::File::create(directory.join("server.log")).expect("create server log");

    let status = Command::new("openssl")
        .args([
            "req", "-x509", "-newkey", "rsa:2048", "-sha256", "-nodes",
            "-days", "1", "-keyout",
        ])
        .arg(&key)
        .arg("-out")
        .arg(&cert)
        .args([
            "-subj", "/CN=github.com",
            "-addext", "subjectAltName=DNS:github.com,DNS:release-assets.githubusercontent.com",
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .expect("openssl is required for the local TLS fixture");
    assert!(status.success(), "openssl could not generate a test certificate");

    let script = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("ota_tls_fixture_server.py");
    let child = Command::new("python3")
        .arg(script)
        .arg(&cert)
        .arg(&key)
        .arg(&ready)
        .stdout(Stdio::from(server_log.try_clone().expect("clone server log")))
        .stderr(Stdio::from(server_log))
        .spawn()
        .expect("python3 is required for the local TLS fixture");

    let server = FixtureServer { child, directory };
    for _ in 0..200 {
        if let Ok(ports) = std::fs::read_to_string(&ready) {
            let mut values = ports.split_whitespace();
            if let (Some(github), Some(asset)) = (values.next(), values.next()) {
                if let (Ok(github_port), Ok(asset_port)) = (github.parse(), asset.parse()) {
                    return (server, github_port, asset_port);
                }
            }
        }
        thread::sleep(Duration::from_millis(25));
    }
    let log_path = server.directory.join("server.log");
    let server_log = std::fs::read_to_string(log_path).unwrap_or_default();
    panic!("TLS fixture did not start with valid ports. Server log:\\n{server_log}");
}

fn connect(port: u16) -> BlockingTcpStream {
    let stream = TcpStream::connect(("127.0.0.1", port)).expect("connect to local TLS fixture");
    stream.set_nodelay(true).expect("set TCP_NODELAY");
    stream.set_read_timeout(Some(Duration::from_secs(20))).expect("set read timeout");
    stream.set_write_timeout(Some(Duration::from_secs(20))).expect("set write timeout");
    BlockingTcpStream(stream)
}

fn connect_host(host: &str) -> BlockingTcpStream {
    let stream = TcpStream::connect((host, 443)).expect("connect to GitHub release asset host");
    stream.set_nodelay(true).expect("set TCP_NODELAY");
    stream.set_read_timeout(Some(Duration::from_secs(30))).expect("set read timeout");
    stream.set_write_timeout(Some(Duration::from_secs(30))).expect("set write timeout");
    BlockingTcpStream(stream)
}

fn expected_payload_hash() -> u64 {
    let mut hash = 0xcbf29ce484222325u64;
    for index in 0..PAYLOAD_BYTES {
        let byte = ((index * 31 + 7) % 251) as u8;
        hash = hash.wrapping_mul(0x100000001b3) ^ u64::from(byte);
    }
    hash
}

struct CountingSink {
    bytes: usize,
    hash: u64,
    expected_length: u32,
    sha256: Option<Sha256State>,
}

impl CountingSink {
    fn new(expected_length: u32) -> Self {
        Self { bytes: 0, hash: 0, expected_length, sha256: None }
    }
}

impl BodySink for CountingSink {
    async fn head(&mut self, response: &nanofish::HttpResponse<'_>) -> Result<(), HttpError> {
        if lunar_core::ota_http::validate_response(
            response.status_code.as_u16(),
            response.headers.iter().map(|header| (header.name, header.value)),
            self.expected_length,
        )
        .is_err()
        {
            return Err(HttpError::InvalidResponse("firmware response rejected by production OTA response policy"));
        }
        self.hash = 0xcbf29ce484222325;
        self.sha256 = Some(Sha256State::new());
        Ok(())
    }

    async fn chunk(&mut self, data: &[u8]) -> Result<(), HttpError> {
        self.bytes += data.len();
        for byte in data {
            self.hash = self.hash.wrapping_mul(0x100000001b3) ^ u64::from(*byte);
        }
        self.sha256.as_mut().expect("response head validated").update(data);
        Ok(())
    }
}

#[test]
fn live_dev_release_ota_assets_match_signed_manifest_and_response_policy() {
    if std::env::var_os("LUNAR_OTA_LIVE_PROBE").is_none() {
        eprintln!("Skipping live GitHub release probe; set LUNAR_OTA_LIVE_PROBE=1 to enable.");
        return;
    }

    fn redirect_to_asset(path: &'static str, seed: u64) -> String {
        let mut client: HttpTlsClient<'static, TestRng, REQUEST_BYTES, TLS_READ_BYTES, TLS_WRITE_BYTES> =
            HttpTlsClient::unverified(TestRng(seed));
        let mut response_buffer = [0u8; REDIRECT_RESPONSE_BYTES];
        let request = HttpClientRequest {
            method: HttpMethod::GET,
            host: "github.com",
            path,
            query: None,
            headers: &[],
            body: None,
        };
        let (response, _) = block_on(client.request(
            connect_host("github.com"),
            "github.com",
            request,
            &mut response_buffer,
        ))
        .expect("GitHub release redirect request");
        assert!(
            matches!(response.status_code.as_u16(), 301 | 302 | 307 | 308),
            "unexpected GitHub release redirect status: {}",
            response.status_code.as_u16()
        );
        let location = response.header("location").expect("GitHub signed asset Location").to_owned();
        drop(response);
        location
    }

    fn assert_release_asset_endpoint(location: &str) -> nanofish::HttpEndpoint<'_> {
        let endpoint = parse_endpoint(location).expect("parse signed GitHub asset URL");
        assert_eq!(endpoint.scheme, "https");
        assert_eq!(endpoint.port, 443);
        assert!(
            matches!(endpoint.host, "release-assets.githubusercontent.com" | "objects.githubusercontent.com"),
            "unexpected signed asset host: {}",
            endpoint.host
        );
        assert!(endpoint.query.is_some(), "signed asset URL has no query");
        endpoint
    }

    let manifest_location = redirect_to_asset(
        "/Chandima-Prabhath/esp32-lunar/releases/download/dev-latest/manifest.bin",
        0x17a2_4c09_8d31_6ef5,
    );
    let manifest_endpoint = assert_release_asset_endpoint(&manifest_location);
    let mut manifest_client: HttpTlsClient<'static, TestRng, REQUEST_BYTES, TLS_READ_BYTES, TLS_WRITE_BYTES> =
        HttpTlsClient::unverified(TestRng(0x2b4d_7e10_9365_a8cf));
    let mut manifest_response_buffer = [0u8; RESPONSE_BYTES];
    let manifest_request = HttpClientRequest {
        method: HttpMethod::GET,
        host: manifest_endpoint.host,
        path: manifest_endpoint.path,
        query: manifest_endpoint.query,
        headers: &[],
        body: None,
    };
    let (manifest_response, _) = block_on(manifest_client.request(
        connect_host(manifest_endpoint.host),
        manifest_endpoint.host,
        manifest_request,
        &mut manifest_response_buffer,
    ))
    .expect("download live signed OTA manifest");
    for header in &manifest_response.headers {
        if header.name.eq_ignore_ascii_case("content-length")
            || header.name.eq_ignore_ascii_case("content-type")
        {
            println!("Live manifest response header {}: {}", header.name, header.value);
        }
    }
    lunar_core::ota_http::validate_response(
        manifest_response.status_code.as_u16(),
        manifest_response.headers.iter().map(|header| (header.name, header.value)),
        lunar_core::update::SIGNED_MANIFEST_SIZE as u32,
    )
    .expect("live manifest response must satisfy production OTA header policy");
    let manifest_bytes = manifest_response.body.as_bytes();
    println!(
        "Live manifest prefix ({} bytes): {:02x?}",
        manifest_bytes.len().min(32),
        &manifest_bytes[..manifest_bytes.len().min(32)]
    );
    let signed = lunar_core::update::SignedUpdateManifest::parse(manifest_bytes)
        .expect("parse live signed OTA manifest");
    assert!(signed.verify_release_key(), "live manifest signature is invalid");
    assert_eq!(signed.manifest.channel, lunar_core::update::UpdateChannel::Development);
    let expected_length = signed.manifest.image_size;
    let expected_digest = signed.manifest.image_sha256;
    drop(manifest_response);

    let firmware_location = redirect_to_asset(
        "/Chandima-Prabhath/esp32-lunar/releases/download/dev-latest/firmware.bin",
        0x3c51_8a2d_04f7_b69e,
    );
    let firmware_endpoint = assert_release_asset_endpoint(&firmware_location);
    let mut firmware_client: HttpTlsClient<'static, TestRng, REQUEST_BYTES, TLS_READ_BYTES, TLS_WRITE_BYTES> =
        HttpTlsClient::unverified(TestRng(0x4e63_9b20_17d5_a8cf));
    let mut firmware_response_buffer = [0u8; RESPONSE_BYTES];
    let mut sink = CountingSink::new(expected_length);
    let firmware_request = HttpClientRequest {
        method: HttpMethod::GET,
        host: firmware_endpoint.host,
        path: firmware_endpoint.path,
        query: firmware_endpoint.query,
        headers: &[],
        body: None,
    };
    let streamed = block_on(firmware_client.request_streaming(
        connect_host(firmware_endpoint.host),
        firmware_endpoint.host,
        firmware_request,
        &mut firmware_response_buffer,
        &mut sink,
    ))
    .expect("stream live signed OTA firmware image");
    assert_eq!(streamed.status_code, StatusCode::Ok);
    assert_eq!(streamed.body_len, expected_length as usize);
    assert_eq!(sink.bytes, expected_length as usize);
    let actual_digest = sink.sha256.take().expect("firmware response head validated").finalize();
    assert_eq!(actual_digest, expected_digest, "live firmware bytes do not match signed manifest");
    println!(
        "Live GitHub OTA probe passed: manifest signature valid; {} firmware bytes match signed SHA-256",
        sink.bytes
    );
}

#[test]
fn nanofish_tls_redirect_and_maximum_record_firmware_stream_fit_embedded_buffers() {
    let (_server, github_port, asset_port) = start_fixture();

    let mut client: HttpTlsClient<'static, TestRng, REQUEST_BYTES, TLS_READ_BYTES, TLS_WRITE_BYTES> =
        HttpTlsClient::unverified(TestRng(0x8f31_72a9_04d5_6c17));
    let mut response_buffer = [0u8; REDIRECT_RESPONSE_BYTES];
    let redirect_request = HttpClientRequest {
        method: HttpMethod::GET,
        host: "github.com",
        path: "/Chandima-Prabhath/esp32-lunar/releases/download/dev-latest/firmware.bin",
        query: None,
        headers: &[],
        body: None,
    };
    let redirect_future = client.request(
        connect(github_port),
        "github.com",
        redirect_request,
        &mut response_buffer,
    );
    let redirect_future_size = std::mem::size_of_val(&redirect_future);
    assert!(
        redirect_future_size <= 32 * 1024,
        "TLS redirect future exceeds 32 KiB budget: {redirect_future_size} bytes"
    );
    let (response, _) = block_on(redirect_future).expect("TLS GitHub-style redirect request");
    assert_eq!(response.status_code.as_u16(), 302);
    let location = response.header("location").expect("redirect Location header").to_owned();
    drop(response);

    let endpoint = parse_endpoint(&location).expect("parse signed release asset URL");
    assert_eq!(endpoint.scheme, "https");
    assert_eq!(endpoint.host, "release-assets.githubusercontent.com");
    assert_eq!(endpoint.port, asset_port);
    assert_eq!(endpoint.path, "/firmware.bin");
    let signed_query = endpoint.query.expect("signed asset query");
    assert!(signed_query.starts_with("token="));
    assert_eq!(signed_query.len(), 6 + 6144, "large signed URL query was truncated");

    let mut client: HttpTlsClient<'static, TestRng, REQUEST_BYTES, TLS_READ_BYTES, TLS_WRITE_BYTES> =
        HttpTlsClient::unverified(TestRng(0x3d7a_41f2_9c06_b85e));
    let mut response_buffer = [0u8; RESPONSE_BYTES];
    let mut sink = CountingSink::new(PAYLOAD_BYTES as u32);
    let asset_request = HttpClientRequest {
        method: HttpMethod::GET,
        host: endpoint.host,
        path: endpoint.path,
        query: endpoint.query,
        headers: &[],
        body: None,
    };
    let stream_future = client.request_streaming(
        connect(asset_port),
        endpoint.host,
        asset_request,
        &mut response_buffer,
        &mut sink,
    );
    let stream_future_size = std::mem::size_of_val(&stream_future);
    assert!(
        stream_future_size <= 32 * 1024,
        "TLS streaming future exceeds 32 KiB budget: {stream_future_size} bytes"
    );
    let streamed = block_on(stream_future).expect("TLS streamed firmware response");
    assert_eq!(streamed.status_code, StatusCode::Ok);
    assert_eq!(streamed.body_len, PAYLOAD_BYTES);
    assert_eq!(sink.bytes, PAYLOAD_BYTES);
    assert_eq!(sink.hash, expected_payload_hash());

    println!(
        "Nanofish TLS future sizes: redirect={redirect_future_size} bytes, stream={stream_future_size} bytes"
    );
    println!(
        "Nanofish TLS integration: 302 redirect + {} streamed firmware bytes verified",
        sink.bytes
    );
}
