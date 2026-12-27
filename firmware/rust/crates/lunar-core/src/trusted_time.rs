//! Nonce-bound signed time bootstrap shared by the device and delivery service.
//!
//! The response is authenticated independently of TLS so it can safely establish
//! the clock used by the subsequent certificate-validating TLS connection.

use ed25519_dalek::{Signature, VerifyingKey};

pub const RESPONSE_SIZE: usize = 116;
pub const STATEMENT_SIZE: usize = 52;
pub const SIGNATURE_DOMAIN: &[u8] = b"MOONLAMP-TIME-V1\0";
const MAGIC: &[u8; 8] = b"LUNARTIM";
const MIN_TIME: u64 = 1_704_067_200;
const MAX_TIME: u64 = 4_102_444_800;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TimeResponseError {
    Malformed,
    ImplausibleTime,
    NonceMismatch,
    InvalidPublicKey,
    InvalidSignature,
}

/// Verify exact framing, freshness nonce and Ed25519 signature before returning time.
pub fn verify_response(
    response: &[u8],
    expected_nonce: &[u8; 32],
    public_key: &[u8; 32],
) -> Result<u64, TimeResponseError> {
    if response.len() != RESPONSE_SIZE
        || &response[..8] != MAGIC
        || u16::from_le_bytes([response[8], response[9]]) != 1
        || response[10] != 0
        || response[11] != 0
    {
        return Err(TimeResponseError::Malformed);
    }

    let unix_seconds = u64::from_le_bytes(
        response[12..20].try_into().map_err(|_| TimeResponseError::Malformed)?,
    );
    if !(MIN_TIME..=MAX_TIME).contains(&unix_seconds) {
        return Err(TimeResponseError::ImplausibleTime);
    }
    if &response[20..52] != expected_nonce {
        return Err(TimeResponseError::NonceMismatch);
    }

    let key = VerifyingKey::from_bytes(public_key)
        .map_err(|_| TimeResponseError::InvalidPublicKey)?;
    let signature_bytes: [u8; 64] = response[52..116]
        .try_into()
        .map_err(|_| TimeResponseError::Malformed)?;
    let signature = Signature::from_bytes(&signature_bytes);

    let mut payload = [0u8; SIGNATURE_DOMAIN.len() + STATEMENT_SIZE];
    payload[..SIGNATURE_DOMAIN.len()].copy_from_slice(SIGNATURE_DOMAIN);
    payload[SIGNATURE_DOMAIN.len()..].copy_from_slice(&response[..STATEMENT_SIZE]);
    key.verify_strict(&payload, &signature)
        .map_err(|_| TimeResponseError::InvalidSignature)?;

    Ok(unix_seconds)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PUBLIC_KEY: [u8; 32] = [
        0x08, 0xaa, 0x19, 0x2b, 0x78, 0xc7, 0xdd, 0x80,
        0x62, 0xb0, 0x56, 0x9f, 0x1b, 0x38, 0x22, 0x1d,
        0x07, 0x20, 0x3c, 0xfe, 0xe5, 0x4a, 0x94, 0xbc,
        0x83, 0x0b, 0xa5, 0x0d, 0xb8, 0x6b, 0x59, 0x81,
    ];

    fn signed_fixture() -> [u8; RESPONSE_SIZE] {
        let mut response = [0u8; RESPONSE_SIZE];
        response[..52].copy_from_slice(&[
            0x4c,0x55,0x4e,0x41,0x52,0x54,0x49,0x4d,
            0x01,0x00,0x00,0x00,0x90,0xd3,0x30,0x6b,
            0x00,0x00,0x00,0x00,
            0x42,0x42,0x42,0x42,0x42,0x42,0x42,0x42,
            0x42,0x42,0x42,0x42,0x42,0x42,0x42,0x42,
            0x42,0x42,0x42,0x42,0x42,0x42,0x42,0x42,
            0x42,0x42,0x42,0x42,0x42,0x42,0x42,0x42,
        ]);
        response[52..].copy_from_slice(&[
            0x99,0x08,0x53,0xe2,0xd8,0x77,0x63,0xdd,
            0x2e,0xdc,0xeb,0xc6,0x5c,0xff,0x50,0x3c,
            0xb9,0x79,0x4c,0x87,0x8b,0xf0,0x1f,0x38,
            0x48,0x27,0x0e,0x2f,0xf8,0x92,0xd0,0xe1,
            0x95,0x9f,0xe1,0x9f,0xb6,0xbc,0x74,0x9a,
            0xc7,0xdc,0x7d,0x53,0x74,0x79,0x5a,0x29,
            0x44,0xef,0x28,0x1e,0xf2,0xda,0x4e,0xf4,
            0x9d,0x9d,0xd1,0x66,0x94,0x59,0xc4,0x02,
        ]);
        response
    }

    #[test]
    fn verifies_nonce_bound_time_statement() {
        let response = signed_fixture();
        assert_eq!(
            verify_response(&response, &[0x42; 32], &PUBLIC_KEY),
            Ok(1_798_362_000),
        );
    }

    #[test]
    fn rejects_replayed_nonce_and_tampered_time() {
        let mut response = signed_fixture();
        assert_eq!(
            verify_response(&response, &[0x24; 32], &PUBLIC_KEY),
            Err(TimeResponseError::NonceMismatch),
        );
        response[12] ^= 1;
        assert_eq!(
            verify_response(&response, &[0x42; 32], &PUBLIC_KEY),
            Err(TimeResponseError::InvalidSignature),
        );
    }

    #[test]
    fn rejects_bad_framing_and_implausible_clock_values() {
        let mut response = signed_fixture();
        response[8] = 2;
        assert_eq!(
            verify_response(&response, &[0x42; 32], &PUBLIC_KEY),
            Err(TimeResponseError::Malformed),
        );
        response = signed_fixture();
        response[12..20].copy_from_slice(&1u64.to_le_bytes());
        assert_eq!(
            verify_response(&response, &[0x42; 32], &PUBLIC_KEY),
            Err(TimeResponseError::ImplausibleTime),
        );
    }
}
