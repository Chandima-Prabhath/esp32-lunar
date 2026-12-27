//! Compatibility adapter for the provisional OTA v2 installer.
//! Cryptographic primitives and the release trust anchor live in crate::crypto.

pub use crate::crypto::{RELEASE_PUBLIC_KEY, Sha256State, sha256, verify_ed25519};

use super::protocol::{SignedMetadata, SIGNING_PAYLOAD_SIZE};

/// Release-key adapter used by the provisional portable OTA v2 transaction.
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
