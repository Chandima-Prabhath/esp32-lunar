//! Small no_std cryptographic adapters used by the OTA pipeline.
//! The embedded public key is the release verification key from ota/pubkey.go.
//! Signing keys must never be placed in firmware or repository source.

use ed25519_dalek::{Signature, VerifyingKey};
use sha2::{Digest, Sha256};

use super::protocol::{SignedMetadata, SIGNING_PAYLOAD_SIZE};

pub const RELEASE_PUBLIC_KEY: [u8; 32] = [
    0x2d, 0xd7, 0xe2, 0xa1, 0x42, 0x0b, 0x32, 0xab,
    0x63, 0x3a, 0xec, 0x59, 0x96, 0x6a, 0x23, 0x40,
    0xa7, 0x27, 0xfc, 0xc0, 0x5f, 0xb8, 0x16, 0x28,
    0x8d, 0x6f, 0xf9, 0x5a, 0x75, 0x4c, 0x07, 0x84,
];

pub fn verify_ed25519(public_key: &[u8; 32], message: &[u8], signature: &[u8; 64]) -> bool {
    let Ok(key) = VerifyingKey::from_bytes(public_key) else { return false; };
    let signature = Signature::from_bytes(signature);
    key.verify_strict(message, &signature).is_ok()
}


/// Release-key adapter used by the portable OTA transaction.
pub struct Ed25519ReleaseAuthenticator;

impl super::ReleaseAuthenticator for Ed25519ReleaseAuthenticator {
    fn verify(
        &self,
        signing_payload: &[u8; SIGNING_PAYLOAD_SIZE],
        signature: &[u8; 64],
    ) -> bool {
        verify_ed25519(&RELEASE_PUBLIC_KEY, signing_payload, signature)
    }
}

pub fn verify_release_metadata(metadata: &SignedMetadata) -> bool {
    let Ok(payload) = metadata.descriptor.signing_payload() else { return false; };
    verify_ed25519(&RELEASE_PUBLIC_KEY, &payload, &metadata.signature)
}

/// A streaming SHA-256 state. The caller can update it as network chunks arrive.
pub struct Sha256State(Sha256);

impl Sha256State {
    pub fn new() -> Self { Self(Sha256::new()) }
    pub fn update(&mut self, bytes: &[u8]) { self.0.update(bytes); }
    pub fn finalize(self) -> [u8; 32] { self.0.finalize().into() }
}

pub fn sha256(bytes: &[u8]) -> [u8; 32] {
    let mut state = Sha256State::new();
    state.update(bytes);
    state.finalize()
}

#[cfg(test)]
mod tests {
    use super::*;

    // RFC 8032, section 7.1, test vector 1 (empty message).
    #[test]
    fn ed25519_matches_rfc8032_known_answer() {
        let public_key = [
            0xd7,0x5a,0x98,0x01,0x82,0xb1,0x0a,0xb7,
            0xd5,0x4b,0xfe,0xd3,0xc9,0x64,0x07,0x3a,
            0x0e,0xe1,0x72,0xf3,0xda,0xa6,0x23,0x25,
            0xaf,0x02,0x1a,0x68,0xf7,0x07,0x51,0x1a,
        ];
        let signature = [
            0xe5,0x56,0x43,0x00,0xc3,0x60,0xac,0x72,
            0x90,0x86,0xe2,0xcc,0x80,0x6e,0x82,0x8a,
            0x84,0x87,0x7f,0x1e,0xb8,0xe5,0xd9,0x74,
            0xd8,0x73,0xe0,0x65,0x22,0x49,0x01,0x55,
            0x5f,0xb8,0x82,0x15,0x90,0xa3,0x3b,0xac,
            0xc6,0x1e,0x39,0x70,0x1c,0xf9,0xb4,0x6b,
            0xd2,0x5b,0xf5,0xf0,0x59,0x5b,0xbe,0x24,
            0x65,0x51,0x41,0x43,0x8e,0x7a,0x10,0x0b,
        ];
        assert!(verify_ed25519(&public_key, b"", &signature));
        let mut altered = signature;
        altered[0] ^= 1;
        assert!(!verify_ed25519(&public_key, b"", &altered));
    }

    #[test]
    fn sha256_matches_nist_known_answer() {
        assert_eq!(
            sha256(b"abc"),
            [
                0xba,0x78,0x16,0xbf,0x8f,0x01,0xcf,0xea,
                0x41,0x41,0x40,0xde,0x5d,0xae,0x22,0x23,
                0xb0,0x03,0x61,0xa3,0x96,0x17,0x7a,0x9c,
                0xb4,0x10,0xff,0x61,0xf2,0x00,0x15,0xad,
            ]
        );
    }

    #[test]
    fn streaming_sha256_matches_single_shot() {
        let mut state = Sha256State::new();
        state.update(b"Moon");
        state.update(b"Lamp");
        assert_eq!(state.finalize(), sha256(b"MoonLamp"));
    }
}
