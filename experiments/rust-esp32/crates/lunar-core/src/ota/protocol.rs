//! Exact parser for the repository's OTA v2 release metadata contract.
//!
//! The wire format is shared with the Go release tooling in ota/v2. Do not
//! change field offsets or the signing domain without a protocol version bump.

pub const DESCRIPTOR_SIZE: usize = 192;
pub const METADATA_SIZE: usize = 268;
pub const ENVELOPE_VERSION: u16 = 2;
pub const MAX_IMAGE_SIZE: u32 = 0x3E0000;
pub const IMAGE_PREFIX_SIZE: u32 = 152;
pub const SIGNATURE_DOMAIN: &[u8] = b"MOONLAMP-OTA-MANIFEST-V2\0";
pub const SIGNING_PAYLOAD_SIZE: usize = SIGNATURE_DOMAIN.len() + DESCRIPTOR_SIZE;

const METADATA_MAGIC: &[u8; 8] = b"LUNAROTA";
const MCU_ESP32: u8 = 1;
const MCU_ESP32S3: u8 = 2;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Channel { Stable = 1, Development = 2 }

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProtocolError {
    MalformedEnvelope,
    MalformedDescriptor,
    UnsupportedIdentity,
    InvalidDescriptor,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ReleaseDescriptor {
    pub firmware_version: u32,
    pub hardware_revision_min: u16,
    pub hardware_revision_max: u16,
    pub required_bootloader_abi: u16,
    pub channel: Channel,
    pub mcu_family: u8,
    pub mcu_variant: u16,
    pub mcu_revision_min: u16,
    pub mcu_revision_max: u16,
    pub product_id: [u8; 24],
    pub board_id: [u8; 32],
    pub flash_layout_id: [u8; 24],
    pub minimum_flash_bytes: u32,
    pub image_size: [u32; 2],
    pub image_sha256: [[u8; 32]; 2],
}

fn u16le(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([bytes[offset], bytes[offset + 1]])
}
fn u32le(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes([bytes[offset], bytes[offset + 1], bytes[offset + 2], bytes[offset + 3]])
}

fn valid_id(bytes: &[u8]) -> bool {
    let mut ended = false;
    let mut any = false;
    for byte in bytes {
        if *byte == 0 { ended = true; continue; }
        if ended || !((*byte >= b'a' && *byte <= b'z') || (*byte >= b'0' && *byte <= b'9') || *byte == b'-') {
            return false;
        }
        any = true;
    }
    any
}

impl ReleaseDescriptor {
    pub fn parse(raw: &[u8]) -> Result<Self, ProtocolError> {
        if raw.len() != DESCRIPTOR_SIZE || u16le(raw, 0) != 2 || u16le(raw, 2) as usize != DESCRIPTOR_SIZE {
            return Err(ProtocolError::MalformedDescriptor);
        }
        if raw[178..].iter().any(|b| *b != 0) {
            return Err(ProtocolError::MalformedDescriptor);
        }

        let mut product_id = [0; 24];
        let mut board_id = [0; 32];
        let mut flash_layout_id = [0; 24];
        let mut image_sha256 = [[0; 32]; 2];
        product_id.copy_from_slice(&raw[22..46]);
        board_id.copy_from_slice(&raw[46..78]);
        flash_layout_id.copy_from_slice(&raw[78..102]);
        image_sha256[0].copy_from_slice(&raw[110..142]);
        image_sha256[1].copy_from_slice(&raw[146..178]);

        let channel = match raw[14] {
            1 => Channel::Stable,
            2 => Channel::Development,
            _ => return Err(ProtocolError::UnsupportedIdentity),
        };
        let descriptor = Self {
            firmware_version: u32le(raw, 4),
            hardware_revision_min: u16le(raw, 8),
            hardware_revision_max: u16le(raw, 10),
            required_bootloader_abi: u16le(raw, 12),
            channel,
            mcu_family: raw[15],
            mcu_variant: u16le(raw, 16),
            mcu_revision_min: u16le(raw, 18),
            mcu_revision_max: u16le(raw, 20),
            product_id,
            board_id,
            flash_layout_id,
            minimum_flash_bytes: u32le(raw, 102),
            image_size: [u32le(raw, 106), u32le(raw, 142)],
            image_sha256,
        };
        descriptor.validate()?;
        Ok(descriptor)
    }

    pub fn validate(&self) -> Result<(), ProtocolError> {
        let mcu_valid = match self.mcu_family {
            MCU_ESP32 => self.mcu_variant == 1,
            MCU_ESP32S3 => self.mcu_variant == 1 || self.mcu_variant == 2,
            _ => false,
        };
        if !mcu_valid { return Err(ProtocolError::UnsupportedIdentity); }
        if self.firmware_version == 0
            || self.hardware_revision_max < self.hardware_revision_min
            || self.required_bootloader_abi == 0
            || self.mcu_revision_max < self.mcu_revision_min
            || !valid_id(&self.product_id)
            || !valid_id(&self.board_id)
            || !valid_id(&self.flash_layout_id)
            || self.minimum_flash_bytes == 0
            || self.image_size.iter().any(|size| *size < IMAGE_PREFIX_SIZE || *size > MAX_IMAGE_SIZE)
        {
            return Err(ProtocolError::InvalidDescriptor);
        }
        Ok(())
    }

    /// Re-encode the exact canonical 192-byte wire representation.
    pub fn encode(&self) -> Result<[u8; DESCRIPTOR_SIZE], ProtocolError> {
        self.validate()?;
        let mut out = [0u8; DESCRIPTOR_SIZE];
        out[0..2].copy_from_slice(&2u16.to_le_bytes());
        out[2..4].copy_from_slice(&(DESCRIPTOR_SIZE as u16).to_le_bytes());
        out[4..8].copy_from_slice(&self.firmware_version.to_le_bytes());
        out[8..10].copy_from_slice(&self.hardware_revision_min.to_le_bytes());
        out[10..12].copy_from_slice(&self.hardware_revision_max.to_le_bytes());
        out[12..14].copy_from_slice(&self.required_bootloader_abi.to_le_bytes());
        out[14] = self.channel as u8;
        out[15] = self.mcu_family;
        out[16..18].copy_from_slice(&self.mcu_variant.to_le_bytes());
        out[18..20].copy_from_slice(&self.mcu_revision_min.to_le_bytes());
        out[20..22].copy_from_slice(&self.mcu_revision_max.to_le_bytes());
        out[22..46].copy_from_slice(&self.product_id);
        out[46..78].copy_from_slice(&self.board_id);
        out[78..102].copy_from_slice(&self.flash_layout_id);
        out[102..106].copy_from_slice(&self.minimum_flash_bytes.to_le_bytes());
        out[106..110].copy_from_slice(&self.image_size[0].to_le_bytes());
        out[110..142].copy_from_slice(&self.image_sha256[0]);
        out[142..146].copy_from_slice(&self.image_size[1].to_le_bytes());
        out[146..178].copy_from_slice(&self.image_sha256[1]);
        Ok(out)
    }

    pub fn signing_payload(&self) -> Result<[u8; SIGNING_PAYLOAD_SIZE], ProtocolError> {
        let encoded = self.encode()?;
        let mut payload = [0u8; SIGNING_PAYLOAD_SIZE];
        payload[..SIGNATURE_DOMAIN.len()].copy_from_slice(SIGNATURE_DOMAIN);
        payload[SIGNATURE_DOMAIN.len()..].copy_from_slice(&encoded);
        Ok(payload)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SignedMetadata {
    pub descriptor: ReleaseDescriptor,
    pub signature: [u8; 64],
}

impl SignedMetadata {
    pub fn parse(raw: &[u8]) -> Result<Self, ProtocolError> {
        if raw.len() != METADATA_SIZE
            || &raw[..8] != METADATA_MAGIC
            || u16le(raw, 8) != ENVELOPE_VERSION
            || u16le(raw, 10) as usize != DESCRIPTOR_SIZE
        {
            return Err(ProtocolError::MalformedEnvelope);
        }
        let descriptor = ReleaseDescriptor::parse(&raw[12..12 + DESCRIPTOR_SIZE])?;
        let mut signature = [0u8; 64];
        signature.copy_from_slice(&raw[12 + DESCRIPTOR_SIZE..]);
        Ok(Self { descriptor, signature })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> ReleaseDescriptor {
        let mut product_id = [0; 24];
        let mut board_id = [0; 32];
        let mut flash_layout_id = [0; 24];
        product_id[..9].copy_from_slice(b"moon-lamp");
        board_id[..14].copy_from_slice(b"esp32-prototype");
        flash_layout_id[..10].copy_from_slice(b"esp32-4mb");
        ReleaseDescriptor {
            firmware_version: 42,
            hardware_revision_min: 1,
            hardware_revision_max: 4,
            required_bootloader_abi: 2,
            channel: Channel::Development,
            mcu_family: MCU_ESP32,
            mcu_variant: 1,
            mcu_revision_min: 3,
            mcu_revision_max: 8,
            product_id,
            board_id,
            flash_layout_id,
            minimum_flash_bytes: 4 * 1024 * 1024,
            image_size: [4096, 4096],
            image_sha256: [[0x5a; 32], [0xa5; 32]],
        }
    }

    #[test]
    fn canonical_descriptor_round_trips_exactly() {
        let descriptor = sample();
        let encoded = descriptor.encode().unwrap();
        assert_eq!(ReleaseDescriptor::parse(&encoded).unwrap(), descriptor);
        assert_eq!(encoded[178..], [0; 14]);
    }

    #[test]
    fn signing_payload_has_exact_shared_domain_and_wire_bytes() {
        let descriptor = sample();
        let payload = descriptor.signing_payload().unwrap();
        assert_eq!(&payload[..SIGNATURE_DOMAIN.len()], SIGNATURE_DOMAIN);
        assert_eq!(&payload[SIGNATURE_DOMAIN.len()..], &descriptor.encode().unwrap());
        assert_eq!(payload.len(), SIGNING_PAYLOAD_SIZE);
    }

    #[test]
    fn parser_rejects_nonzero_reserved_bytes_and_unknown_mcu() {
        let mut encoded = sample().encode().unwrap();
        encoded[190] = 1;
        assert_eq!(ReleaseDescriptor::parse(&encoded), Err(ProtocolError::MalformedDescriptor));
        let mut encoded = sample().encode().unwrap();
        encoded[15] = 99;
        assert_eq!(ReleaseDescriptor::parse(&encoded), Err(ProtocolError::UnsupportedIdentity));
    }

    #[test]
    fn metadata_envelope_requires_exact_magic_version_and_length() {
        let descriptor = sample().encode().unwrap();
        let mut metadata = [0u8; METADATA_SIZE];
        metadata[..8].copy_from_slice(METADATA_MAGIC);
        metadata[8..10].copy_from_slice(&2u16.to_le_bytes());
        metadata[10..12].copy_from_slice(&(DESCRIPTOR_SIZE as u16).to_le_bytes());
        metadata[12..12 + DESCRIPTOR_SIZE].copy_from_slice(&descriptor);
        metadata[12 + DESCRIPTOR_SIZE..].fill(0xC3);
        let parsed = SignedMetadata::parse(&metadata).unwrap();
        assert_eq!(parsed.descriptor, sample());
        assert_eq!(parsed.signature, [0xC3; 64]);
        metadata[0] ^= 1;
        assert_eq!(SignedMetadata::parse(&metadata), Err(ProtocolError::MalformedEnvelope));
    }
}
