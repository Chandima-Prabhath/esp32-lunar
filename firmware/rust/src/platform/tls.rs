//! TLS 1.3 cryptographic platform support.
//!
//! This module deliberately does not provide an insecure verifier or an
//! unauthenticated clock. OTA networking must wait until an authenticated
//! time source has been accepted, then use `TrustedClock` for certificate
//! validity checks. The time bootstrap and certificate-root policy are
//! not yet implemented. OTA must remain disabled until they are complete.

use core::sync::atomic::{AtomicU32, Ordering};

use embassy_crypto::driver::Rng as CryptoRngDriver;

/// ESP32 hardware RNG adapter used by the Embassy TLS cryptography drivers.
///
/// The ESP hardware RNG is suitable for cryptographic use while the RF
/// subsystem is active; OTA TLS is only started after Wi-Fi association.
struct EspHardwareRng;

impl CryptoRngDriver for EspHardwareRng {
    fn fill_bytes(output: &mut [u8]) {
        esp_hal::rng::Rng::new().read(output);
    }
}

embassy_crypto::rng_impl!(EspHardwareRng);

// Register the software AES-GCM, SHA-256 and P-256 implementations required
// by the TLS 1.3 client. These are separate from OTA's Ed25519 release signer.
use embassy_crypto_rustcrypto as _;

pub use embedded_tls::{Aes128GcmSha256, TlsConfig, TlsConnection, TlsContext};

/// The TLS verifier's clock. It returns no time until the OTA time bootstrap
/// has authenticated an epoch value; the transport must not start TLS before
/// `time_is_authenticated()` becomes true.
pub struct TrustedClock;

static AUTHENTICATED_UNIX_TIME: AtomicU32 = AtomicU32::new(0);

impl embedded_tls::TlsClock for TrustedClock {
    fn now() -> Option<u64> {
        let value = AUTHENTICATED_UNIX_TIME.load(Ordering::Acquire);
        (value != 0).then_some(value as u64)
    }
}

/// Errors when publishing authenticated wall-clock time.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TimeUpdateError {
    /// Reject dates outside the product's supported operational window.
    Implausible,
    /// Time may advance but may not move backwards during one boot.
    Rollback,
}

/// Publish a time value only after an authenticated bootstrap has verified it.
///
/// A plain unauthenticated NTP response is not sufficient. The OTA transport
/// will supply a signed time statement and persist the accepted value before
/// invoking this function.
fn publish_authenticated_time(unix_seconds: u64) -> Result<(), TimeUpdateError> {
    // Product support window: 2024-01-01 through 2100-01-01.
    const MIN_TIME: u64 = 1_704_067_200;
    const MAX_TIME: u64 = 4_102_444_800;
    if !(MIN_TIME..=MAX_TIME).contains(&unix_seconds) {
        return Err(TimeUpdateError::Implausible);
    }

    let unix_seconds = unix_seconds as u32;
    let mut previous = AUTHENTICATED_UNIX_TIME.load(Ordering::Acquire);
    loop {
        if previous != 0 && unix_seconds < previous {
            return Err(TimeUpdateError::Rollback);
        }
        match AUTHENTICATED_UNIX_TIME.compare_exchange_weak(
            previous,
            unix_seconds,
            Ordering::AcqRel,
            Ordering::Acquire,
        ) {
            Ok(_) => return Ok(()),
            Err(observed) => previous = observed,
        }
    }
}

/// Dedicated Ed25519 public key for the nonce-bound time service.
/// Its private counterpart is configured only as a Cloudflare Worker secret.
pub const TIME_SIGNING_PUBLIC_KEY: [u8; 32] = [
    0x08, 0xaa, 0x19, 0x2b, 0x78, 0xc7, 0xdd, 0x80,
    0x62, 0xb0, 0x56, 0x9f, 0x1b, 0x38, 0x22, 0x1d,
    0x07, 0x20, 0x3c, 0xfe, 0xe5, 0x4a, 0x94, 0xbc,
    0x83, 0x0b, 0xa5, 0x0d, 0xb8, 0x6b, 0x59, 0x81,
];

/// Authenticate a complete signed time response against the request nonce.
/// This is intentionally the only public path that can publish TLS time.
pub fn authenticate_time_response(
    response: &[u8],
    request_nonce: &[u8; 32],
) -> Result<u64, TimeBootstrapError> {
    let unix_seconds = lunar_core::trusted_time::verify_response(
        response,
        request_nonce,
        &TIME_SIGNING_PUBLIC_KEY,
    ).map_err(TimeBootstrapError::Signature)?;
    publish_authenticated_time(unix_seconds).map_err(TimeBootstrapError::Clock)?;
    Ok(unix_seconds)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TimeBootstrapError {
    Signature(lunar_core::trusted_time::TimeResponseError),
    Clock(TimeUpdateError),
}

/// Whether a cryptographically authenticated wall-clock value is available.
pub fn time_is_authenticated() -> bool {
    AUTHENTICATED_UNIX_TIME.load(Ordering::Acquire) != 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_fails_closed_until_authenticated_time_is_published() {
        assert_eq!(TrustedClock::now(), None);
    }

    #[test]
    fn clock_rejects_implausible_time() {
        assert_eq!(publish_authenticated_time(1), Err(TimeUpdateError::Implausible));
    }
}


/// DER-encoded GTS Root R4 trust anchor used for the current workers.dev chain.
/// SHA-256: 349dfa4058c5e263123b398ae795573c4e1313c83fe68f93556cd5e8031b3c7d.
pub const WORKERS_DEV_ROOT_DER: &[u8] = include_bytes!("../../certs/gts-root-r4.der");

pub type WorkersDevVerifier =
    embedded_tls::webpki::CertVerifier<'static, Aes128GcmSha256, TrustedClock, 2048>;

/// Construct a strict WebPKI verifier. The caller must set the exact Worker hostname
/// in TlsConfig and must authenticate time before opening this TLS connection.
pub fn workers_dev_verifier() -> WorkersDevVerifier {
    embedded_tls::webpki::CertVerifier::new(
        embedded_tls::Certificate::X509(WORKERS_DEV_ROOT_DER),
    )
}
