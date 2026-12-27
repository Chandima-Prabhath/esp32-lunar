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
pub fn publish_authenticated_time(unix_seconds: u64) -> Result<(), TimeUpdateError> {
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
