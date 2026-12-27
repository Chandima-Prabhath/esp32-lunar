//! Release-signature adapter for the canonical single-image update manifest.

pub use crate::crypto::{RELEASE_PUBLIC_KEY, Sha256State, sha256, verify_ed25519};

use crate::update::{SignedUpdateManifest, SIGNING_PAYLOAD_SIZE};

/// Verifies manifests against the one public trust anchor embedded in firmware.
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

pub fn verify_release_manifest(manifest: &SignedUpdateManifest) -> bool {
    let Ok(payload) = manifest.manifest.signing_payload() else { return false; };
    verify_ed25519(&RELEASE_PUBLIC_KEY, &payload, &manifest.signature)
}
