//! Rust-native signed single-image update manifest.
//!
//! The manifest is independent of OTA slot topology. It authenticates one
//! application image; the device chooses its own inactive slot.

pub mod http;

use crate::crypto::{RELEASE_PUBLIC_KEY, sha256, verify_ed25519};

pub const MANIFEST_BODY_SIZE: usize = 152;
pub const SIGNATURE_SIZE: usize = 64;
pub const SIGNED_MANIFEST_SIZE: usize = MANIFEST_BODY_SIZE + SIGNATURE_SIZE;
pub const SIGNATURE_DOMAIN: &[u8] = b"MOONLAMP-UPDATE-MANIFEST-V1\0";
pub const SIGNING_PAYLOAD_SIZE: usize = SIGNATURE_DOMAIN.len() + MANIFEST_BODY_SIZE;
pub const MIN_IMAGE_SIZE: u32 = 152;
pub const MAX_IMAGE_SIZE: u32 = 0x3E0000;

const MAGIC: &[u8; 8] = b"LUNARUP1";
const FORMAT_VERSION: u16 = 1;
const RESERVED_START: usize = 140;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum UpdateChannel { Stable = 1, Development = 2 }

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ManifestError {
    WrongLength,
    BadMagic,
    UnsupportedVersion,
    NonzeroReservedBytes,
    InvalidIdentity,
    InvalidFields,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UpdateManifest {
    pub firmware_version: u32,
    pub security_version: u32,
    pub channel: UpdateChannel,
    pub mcu_family: u8,
    pub mcu_variant: u16,
    pub hardware_revision_min: u16,
    pub hardware_revision_max: u16,
    pub silicon_revision_min: u16,
    pub silicon_revision_max: u16,
    pub bootloader_abi: u16,
    pub minimum_flash_bytes: u32,
    pub image_size: u32,
    pub product_id: [u8; 16],
    pub board_id: [u8; 24],
    pub layout_id: [u8; 16],
    pub image_sha256: [u8; 32],
    pub key_id: [u8; 8],
}

fn read_u16(raw: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([raw[offset], raw[offset + 1]])
}
fn read_u32(raw: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes([raw[offset], raw[offset + 1], raw[offset + 2], raw[offset + 3]])
}
fn valid_id(bytes: &[u8]) -> bool {
    let mut ended = false;
    let mut any = false;
    for byte in bytes {
        if *byte == 0 { ended = true; continue; }
        if ended || !((*byte >= b'a' && *byte <= b'z')
            || (*byte >= b'0' && *byte <= b'9') || *byte == b'-') {
            return false;
        }
        any = true;
    }
    any
}

impl UpdateManifest {
    pub fn validate(&self) -> Result<(), ManifestError> {
        if self.firmware_version == 0
            || self.hardware_revision_max < self.hardware_revision_min
            || self.silicon_revision_max < self.silicon_revision_min
            || self.mcu_family == 0
            || self.mcu_variant == 0
            || self.bootloader_abi == 0
            || self.minimum_flash_bytes == 0
            || self.image_size < MIN_IMAGE_SIZE
            || self.image_size > MAX_IMAGE_SIZE
            || !valid_id(&self.product_id)
            || !valid_id(&self.board_id)
            || !valid_id(&self.layout_id)
            || self.image_sha256.iter().all(|byte| *byte == 0)
            || self.key_id.iter().all(|byte| *byte == 0)
        {
            return Err(ManifestError::InvalidFields);
        }
        Ok(())
    }

    pub fn encode(&self) -> Result<[u8; MANIFEST_BODY_SIZE], ManifestError> {
        self.validate()?;
        let mut out = [0u8; MANIFEST_BODY_SIZE];
        out[..8].copy_from_slice(MAGIC);
        out[8..10].copy_from_slice(&FORMAT_VERSION.to_le_bytes());
        out[10..12].copy_from_slice(&(MANIFEST_BODY_SIZE as u16).to_le_bytes());
        out[12..16].copy_from_slice(&self.firmware_version.to_le_bytes());
        out[16..20].copy_from_slice(&self.security_version.to_le_bytes());
        out[20] = self.channel as u8;
        out[21] = self.mcu_family;
        out[22..24].copy_from_slice(&self.mcu_variant.to_le_bytes());
        out[24..26].copy_from_slice(&self.hardware_revision_min.to_le_bytes());
        out[26..28].copy_from_slice(&self.hardware_revision_max.to_le_bytes());
        out[28..30].copy_from_slice(&self.silicon_revision_min.to_le_bytes());
        out[30..32].copy_from_slice(&self.silicon_revision_max.to_le_bytes());
        out[32..34].copy_from_slice(&self.bootloader_abi.to_le_bytes());
        // bytes 34..36 are reserved flags and must remain zero.
        out[36..40].copy_from_slice(&self.minimum_flash_bytes.to_le_bytes());
        out[40..44].copy_from_slice(&self.image_size.to_le_bytes());
        out[44..60].copy_from_slice(&self.product_id);
        out[60..84].copy_from_slice(&self.board_id);
        out[84..100].copy_from_slice(&self.layout_id);
        out[100..132].copy_from_slice(&self.image_sha256);
        out[132..140].copy_from_slice(&self.key_id);
        Ok(out)
    }

    pub fn parse(raw: &[u8]) -> Result<Self, ManifestError> {
        if raw.len() != MANIFEST_BODY_SIZE { return Err(ManifestError::WrongLength); }
        if &raw[..8] != MAGIC { return Err(ManifestError::BadMagic); }
        if read_u16(raw, 8) != FORMAT_VERSION || read_u16(raw, 10) as usize != MANIFEST_BODY_SIZE {
            return Err(ManifestError::UnsupportedVersion);
        }
        if raw[34..36].iter().any(|byte| *byte != 0)
            || raw[RESERVED_START..].iter().any(|byte| *byte != 0)
        {
            return Err(ManifestError::NonzeroReservedBytes);
        }
        let channel = match raw[20] {
            1 => UpdateChannel::Stable,
            2 => UpdateChannel::Development,
            _ => return Err(ManifestError::InvalidIdentity),
        };
        let mut product_id = [0; 16];
        let mut board_id = [0; 24];
        let mut layout_id = [0; 16];
        let mut image_sha256 = [0; 32];
        let mut key_id = [0; 8];
        product_id.copy_from_slice(&raw[44..60]);
        board_id.copy_from_slice(&raw[60..84]);
        layout_id.copy_from_slice(&raw[84..100]);
        image_sha256.copy_from_slice(&raw[100..132]);
        key_id.copy_from_slice(&raw[132..140]);
        let manifest = Self {
            firmware_version: read_u32(raw, 12),
            security_version: read_u32(raw, 16),
            channel,
            mcu_family: raw[21],
            mcu_variant: read_u16(raw, 22),
            hardware_revision_min: read_u16(raw, 24),
            hardware_revision_max: read_u16(raw, 26),
            silicon_revision_min: read_u16(raw, 28),
            silicon_revision_max: read_u16(raw, 30),
            bootloader_abi: read_u16(raw, 32),
            minimum_flash_bytes: read_u32(raw, 36),
            image_size: read_u32(raw, 40),
            product_id,
            board_id,
            layout_id,
            image_sha256,
            key_id,
        };
        manifest.validate()?;
        Ok(manifest)
    }

    pub fn signing_payload(&self) -> Result<[u8; SIGNING_PAYLOAD_SIZE], ManifestError> {
        let body = self.encode()?;
        let mut payload = [0u8; SIGNING_PAYLOAD_SIZE];
        payload[..SIGNATURE_DOMAIN.len()].copy_from_slice(SIGNATURE_DOMAIN);
        payload[SIGNATURE_DOMAIN.len()..].copy_from_slice(&body);
        Ok(payload)
    }

    pub fn key_id_for(public_key: &[u8; 32]) -> [u8; 8] {
        let digest = sha256(public_key);
        let mut key_id = [0u8; 8];
        key_id.copy_from_slice(&digest[..8]);
        key_id
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SignedUpdateManifest {
    pub manifest: UpdateManifest,
    pub signature: [u8; SIGNATURE_SIZE],
}

impl SignedUpdateManifest {
    pub fn encode(&self) -> Result<[u8; SIGNED_MANIFEST_SIZE], ManifestError> {
        let body = self.manifest.encode()?;
        let mut out = [0u8; SIGNED_MANIFEST_SIZE];
        out[..MANIFEST_BODY_SIZE].copy_from_slice(&body);
        out[MANIFEST_BODY_SIZE..].copy_from_slice(&self.signature);
        Ok(out)
    }

    pub fn parse(raw: &[u8]) -> Result<Self, ManifestError> {
        if raw.len() != SIGNED_MANIFEST_SIZE { return Err(ManifestError::WrongLength); }
        let manifest = UpdateManifest::parse(&raw[..MANIFEST_BODY_SIZE])?;
        let mut signature = [0u8; SIGNATURE_SIZE];
        signature.copy_from_slice(&raw[MANIFEST_BODY_SIZE..]);
        Ok(Self { manifest, signature })
    }

    pub fn verify(&self, public_key: &[u8; 32]) -> bool {
        if self.manifest.key_id != UpdateManifest::key_id_for(public_key) { return false; }
        let Ok(payload) = self.manifest.signing_payload() else { return false; };
        verify_ed25519(public_key, &payload, &self.signature)
    }

    pub fn verify_release_key(&self) -> bool {
        self.verify(&RELEASE_PUBLIC_KEY)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> UpdateManifest {
        let mut product_id = [0u8; 16];
        product_id[..8].copy_from_slice(b"moonlamp");
        let mut board_id = [0u8; 24];
        board_id[..15].copy_from_slice(b"esp32-prototype");
        let mut layout_id = [0u8; 16];
        layout_id[..14].copy_from_slice(b"lunar-esp32-ab");
        UpdateManifest {
            firmware_version: 42,
            security_version: 1,
            channel: UpdateChannel::Development,
            mcu_family: 1,
            mcu_variant: 1,
            hardware_revision_min: 0,
            hardware_revision_max: 2,
            silicon_revision_min: 301,
            silicon_revision_max: 399,
            bootloader_abi: 2,
            minimum_flash_bytes: 4 * 1024 * 1024,
            image_size: 4096,
            product_id,
            board_id,
            layout_id,
            image_sha256: [0x5a; 32],
            key_id: [0x11; 8],
        }
    }

    #[test]
    fn canonical_manifest_round_trips_with_exact_size() {
        let manifest = sample();
        let encoded = manifest.encode().unwrap();
        assert_eq!(encoded.len(), MANIFEST_BODY_SIZE);
        assert_eq!(UpdateManifest::parse(&encoded), Ok(manifest));
        assert_eq!(&encoded[..8], MAGIC);
        assert_eq!(&encoded[34..36], &[0, 0]);
        assert_eq!(&encoded[RESERVED_START..], &[0; 12]);
    }

    #[test]
    fn parser_rejects_bad_magic_version_reserved_and_lengths() {
        let mut encoded = sample().encode().unwrap();
        assert_eq!(UpdateManifest::parse(&encoded[..151]), Err(ManifestError::WrongLength));
        encoded[0] ^= 1;
        assert_eq!(UpdateManifest::parse(&encoded), Err(ManifestError::BadMagic));
        encoded[0] ^= 1;
        encoded[8] = 9;
        assert_eq!(UpdateManifest::parse(&encoded), Err(ManifestError::UnsupportedVersion));
        encoded[8] = 1;
        encoded[34] = 1;
        assert_eq!(UpdateManifest::parse(&encoded), Err(ManifestError::NonzeroReservedBytes));
    }

    #[test]
    fn parser_rejects_invalid_ranges_and_identifiers() {
        let mut manifest = sample();
        manifest.hardware_revision_min = 3;
        manifest.hardware_revision_max = 2;
        assert_eq!(manifest.validate(), Err(ManifestError::InvalidFields));
        let mut manifest = sample();
        manifest.board_id[0] = b'B';
        assert_eq!(manifest.validate(), Err(ManifestError::InvalidFields));
        let mut manifest = sample();
        manifest.image_size = MAX_IMAGE_SIZE + 1;
        assert_eq!(manifest.validate(), Err(ManifestError::InvalidFields));
    }

    #[test]
    fn key_identifier_is_derived_from_public_key() {
        let key = [0x42; 32];
        let id = UpdateManifest::key_id_for(&key);
        assert_eq!(id, UpdateManifest::key_id_for(&key));
        assert_ne!(id, UpdateManifest::key_id_for(&[0x43; 32]));
    }
}
