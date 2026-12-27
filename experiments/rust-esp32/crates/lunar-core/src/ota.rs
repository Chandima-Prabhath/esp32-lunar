//! Hardware-independent OTA installation transaction.
//!
//! This module owns the ordering and bounds of an update. Platform adapters
//! provide authenticated metadata verification, SHA-256, flash access and
//! ESP-image validation. No flash erase is permitted until the signed release
//! descriptor and every device compatibility requirement have passed.

pub mod crypto;
pub mod esp_image;
pub mod protocol;

use crate::ChipFamily;

pub const OTA_CHUNK_SIZE: usize = 1024;
pub const RELEASE_DESCRIPTOR_SIZE: usize = 64;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OtaSlot { A, B }

impl OtaSlot {
    pub const fn other(self) -> Self {
        match self { Self::A => Self::B, Self::B => Self::A }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum ReleaseChannel { Development = 1, Stable = 2 }

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DeviceIdentity {
    pub product_id: u32,
    pub board_id: u32,
    pub chip: ChipFamily,
    pub silicon_revision: u8,
    pub flash_bytes: u32,
    pub layout_id: u32,
    pub bootloader_abi: u16,
    pub channel: ReleaseChannel,
    pub current_version: u32,
    pub active_slot: OtaSlot,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ReleaseDescriptor {
    pub product_id: u32,
    pub board_id: u32,
    pub chip: ChipFamily,
    pub minimum_revision: u8,
    pub maximum_revision: u8,
    pub channel: ReleaseChannel,
    pub minimum_flash_bytes: u32,
    pub layout_id: u32,
    pub bootloader_abi: u16,
    pub version: u32,
    pub image_size: u32,
    pub image_sha256: [u8; 32],
}

impl ReleaseDescriptor {
    /// Canonical little-endian signing representation. Never sign the in-memory
    /// Rust struct: padding and target ABI are not part of the wire protocol.
    pub fn signing_bytes(&self) -> [u8; RELEASE_DESCRIPTOR_SIZE] {
        let mut out = [0u8; RELEASE_DESCRIPTOR_SIZE];
        out[0..4].copy_from_slice(&self.product_id.to_le_bytes());
        out[4..8].copy_from_slice(&self.board_id.to_le_bytes());
        out[8] = self.chip as u8;
        out[9] = self.minimum_revision;
        out[10] = self.maximum_revision;
        out[11] = self.channel as u8;
        out[12..16].copy_from_slice(&self.minimum_flash_bytes.to_le_bytes());
        out[16..20].copy_from_slice(&self.layout_id.to_le_bytes());
        out[20..22].copy_from_slice(&self.bootloader_abi.to_le_bytes());
        // Bytes 22..24 are reserved and must remain zero.
        out[24..28].copy_from_slice(&self.version.to_le_bytes());
        out[28..32].copy_from_slice(&self.image_size.to_le_bytes());
        out[32..64].copy_from_slice(&self.image_sha256);
        out
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InstallError {
    InvalidSignature,
    WrongProduct,
    WrongBoard,
    WrongChip,
    UnsupportedSiliconRevision,
    InsufficientFlash,
    WrongFlashLayout,
    WrongBootloaderAbi,
    WrongReleaseChannel,
    NotNewer,
    EmptyImage,
    ImageTooLarge,
    ActiveSlotTarget,
    SourceEndedEarly,
    SourceHasTrailingData,
    ImageDigestMismatch,
    FlashReadbackDigestMismatch,
    InvalidEspImage,
}

pub trait ReleaseAuthenticator {
    fn verify(&self, canonical_descriptor: &[u8; RELEASE_DESCRIPTOR_SIZE], signature: &[u8; 64]) -> bool;
}

pub trait ImageSource {
    type Error;
    /// Return zero only at EOF. Implementations must not return more bytes
    /// than the supplied output buffer can hold.
    fn read(&mut self, output: &mut [u8]) -> Result<usize, Self::Error>;
}

pub trait Sha256Engine {
    type State;
    fn start(&self) -> Self::State;
    fn update(&self, state: &mut Self::State, bytes: &[u8]);
    fn finish(&self, state: Self::State) -> [u8; 32];
}

pub trait OtaFlash {
    type Error;
    fn erase(&mut self, slot: OtaSlot, image_length: u32) -> Result<(), Self::Error>;
    fn write(&mut self, slot: OtaSlot, offset: u32, bytes: &[u8]) -> Result<(), Self::Error>;
    fn read(&mut self, slot: OtaSlot, offset: u32, output: &mut [u8]) -> Result<(), Self::Error>;
    /// Change the boot selection only after all validation has succeeded.
    fn activate(&mut self, slot: OtaSlot) -> Result<(), Self::Error>;
}

pub trait InstalledImageValidator<F: OtaFlash> {
    fn validate(
        &mut self,
        flash: &mut F,
        slot: OtaSlot,
        descriptor: &ReleaseDescriptor,
    ) -> Result<(), F::Error>;
}

#[derive(Debug, Eq, PartialEq)]
pub enum TransactionError<SourceError, FlashError> {
    Preflight(InstallError),
    Source(SourceError),
    Flash(FlashError),
}

/// Authenticate, preflight, stream, hash, read back, validate and only then
/// activate an update. The target must be the inactive OTA slot. Memory use is
/// fixed at two 1 KiB buffers regardless of firmware image size.
///
/// The platform SHA-256 and Ed25519 implementations are injected so the
/// portable transaction can be exhaustively host-tested without hardware.
pub fn install<S, F, A, H, V>(
    source: &mut S,
    flash: &mut F,
    authenticator: &A,
    hashes: &H,
    validator: &mut V,
    identity: DeviceIdentity,
    descriptor: &ReleaseDescriptor,
    signature: &[u8; 64],
    target: OtaSlot,
    slot_capacity: u32,
) -> Result<(), TransactionError<S::Error, F::Error>>
where
    S: ImageSource,
    F: OtaFlash,
    A: ReleaseAuthenticator,
    H: Sha256Engine,
    V: InstalledImageValidator<F>,
{
    let reject = |error| TransactionError::Preflight(error);

    if target == identity.active_slot {
        return Err(reject(InstallError::ActiveSlotTarget));
    }
    if !authenticator.verify(&descriptor.signing_bytes(), signature) {
        return Err(reject(InstallError::InvalidSignature));
    }
    if descriptor.product_id != identity.product_id {
        return Err(reject(InstallError::WrongProduct));
    }
    if descriptor.board_id != identity.board_id {
        return Err(reject(InstallError::WrongBoard));
    }
    if descriptor.chip != identity.chip {
        return Err(reject(InstallError::WrongChip));
    }
    if identity.silicon_revision < descriptor.minimum_revision
        || identity.silicon_revision > descriptor.maximum_revision
    {
        return Err(reject(InstallError::UnsupportedSiliconRevision));
    }
    if identity.flash_bytes < descriptor.minimum_flash_bytes {
        return Err(reject(InstallError::InsufficientFlash));
    }
    if descriptor.layout_id != identity.layout_id {
        return Err(reject(InstallError::WrongFlashLayout));
    }
    if descriptor.bootloader_abi != identity.bootloader_abi {
        return Err(reject(InstallError::WrongBootloaderAbi));
    }
    if descriptor.channel != identity.channel {
        return Err(reject(InstallError::WrongReleaseChannel));
    }
    if descriptor.version <= identity.current_version {
        return Err(reject(InstallError::NotNewer));
    }
    if descriptor.image_size == 0 {
        return Err(reject(InstallError::EmptyImage));
    }
    if descriptor.image_size > slot_capacity {
        return Err(reject(InstallError::ImageTooLarge));
    }

    // The descriptor is authenticated and compatible. Only now may flash be
    // erased. A later failure leaves the active slot and boot selection intact.
    flash.erase(target, descriptor.image_size).map_err(TransactionError::Flash)?;

    let mut source_hash = hashes.start();
    let mut flash_hash = hashes.start();
    let mut write_buffer = [0u8; OTA_CHUNK_SIZE];
    let mut read_buffer = [0u8; OTA_CHUNK_SIZE];
    let mut offset = 0u32;

    while offset < descriptor.image_size {
        let remaining = (descriptor.image_size - offset) as usize;
        let wanted = core::cmp::min(remaining, write_buffer.len());
        // Fill the bounded staging window despite arbitrarily short network reads.
        // Every flash write is word-aligned; only the final word is padded.
        let mut count = 0usize;
        while count < wanted {
            let read = source.read(&mut write_buffer[count..wanted]).map_err(TransactionError::Source)?;
            if read == 0 {
                return Err(reject(InstallError::SourceEndedEarly));
            }
            if read > wanted - count {
                return Err(reject(InstallError::SourceHasTrailingData));
            }
            count += read;
        }
        hashes.update(&mut source_hash, &write_buffer[..count]);
        let programmed = (count + 3) & !3;
        if programmed > count {
            write_buffer[count..programmed].fill(0xff);
        }
        flash.write(target, offset, &write_buffer[..programmed]).map_err(TransactionError::Flash)?;
        offset += count as u32;
    }

    let mut extra = [0u8; 1];
    if source.read(&mut extra).map_err(TransactionError::Source)? != 0 {
        return Err(reject(InstallError::SourceHasTrailingData));
    }
    if hashes.finish(source_hash) != descriptor.image_sha256 {
        return Err(reject(InstallError::ImageDigestMismatch));
    }

    // Hash the bytes actually stored in flash, not merely the network buffer.
    let mut offset = 0u32;
    while offset < descriptor.image_size {
        let remaining = (descriptor.image_size - offset) as usize;
        let count = core::cmp::min(remaining, read_buffer.len());
        flash.read(target, offset, &mut read_buffer[..count]).map_err(TransactionError::Flash)?;
        hashes.update(&mut flash_hash, &read_buffer[..count]);
        offset += count as u32;
    }
    if hashes.finish(flash_hash) != descriptor.image_sha256 {
        return Err(reject(InstallError::FlashReadbackDigestMismatch));
    }

    validator.validate(flash, target, descriptor)
        .map_err(|_| reject(InstallError::InvalidEspImage))?;
    flash.activate(target).map_err(TransactionError::Flash)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    extern crate std;
    use std::vec::Vec;

    struct Source { bytes: Vec<u8>, offset: usize }
    impl ImageSource for Source {
        type Error = ();
        fn read(&mut self, output: &mut [u8]) -> Result<usize, Self::Error> {
            let count = core::cmp::min(17, core::cmp::min(output.len(), self.bytes.len().saturating_sub(self.offset)));
            output[..count].copy_from_slice(&self.bytes[self.offset..self.offset + count]);
            self.offset += count;
            Ok(count)
        }
    }

    struct Flash {
        slots: [Vec<u8>; 2],
        active: OtaSlot,
        erased: bool,
        activated: bool,
    }
    impl Flash {
        fn new(capacity: usize) -> Self {
            Self { slots: [std::vec![0xff; capacity], std::vec![0xff; capacity]], active: OtaSlot::A, erased: false, activated: false }
        }
        fn index(slot: OtaSlot) -> usize { match slot { OtaSlot::A => 0, OtaSlot::B => 1 } }
    }
    impl OtaFlash for Flash {
        type Error = ();
        fn erase(&mut self, slot: OtaSlot, length: u32) -> Result<(), Self::Error> {
            self.erased = true;
            self.slots[Self::index(slot)][..length as usize].fill(0xff);
            Ok(())
        }
        fn write(&mut self, slot: OtaSlot, offset: u32, bytes: &[u8]) -> Result<(), Self::Error> {
            let start = offset as usize;
            self.slots[Self::index(slot)][start..start + bytes.len()].copy_from_slice(bytes);
            Ok(())
        }
        fn read(&mut self, slot: OtaSlot, offset: u32, output: &mut [u8]) -> Result<(), Self::Error> {
            let start = offset as usize;
            output.copy_from_slice(&self.slots[Self::index(slot)][start..start + output.len()]);
            Ok(())
        }
        fn activate(&mut self, slot: OtaSlot) -> Result<(), Self::Error> {
            self.active = slot;
            self.activated = true;
            Ok(())
        }
    }

    struct Auth(bool);
    impl ReleaseAuthenticator for Auth {
        fn verify(&self, _: &[u8; RELEASE_DESCRIPTOR_SIZE], _: &[u8; 64]) -> bool { self.0 }
    }

    struct Hashes;
    impl Sha256Engine for Hashes {
        type State = u32;
        fn start(&self) -> Self::State { 0x811c9dc5 }
        fn update(&self, state: &mut Self::State, bytes: &[u8]) {
            for byte in bytes { *state = (*state ^ *byte as u32).wrapping_mul(0x01000193); }
        }
        fn finish(&self, state: Self::State) -> [u8; 32] {
            let mut out = [0u8; 32];
            for (i, chunk) in out.chunks_exact_mut(4).enumerate() {
                chunk.copy_from_slice(&state.wrapping_add(i as u32).to_le_bytes());
            }
            out
        }
    }

    struct Validator(bool);
    impl InstalledImageValidator<Flash> for Validator {
        fn validate(&mut self, _: &mut Flash, _: OtaSlot, _: &ReleaseDescriptor) -> Result<(), ()> {
            if self.0 { Ok(()) } else { Err(()) }
        }
    }

    fn test_image() -> Vec<u8> { (0..2500).map(|n| (n % 251) as u8).collect() }
    fn test_digest(bytes: &[u8]) -> [u8; 32] {
        let hashes = Hashes;
        let mut state = hashes.start();
        hashes.update(&mut state, bytes);
        hashes.finish(state)
    }
    fn descriptor(bytes: &[u8]) -> ReleaseDescriptor {
        ReleaseDescriptor {
            product_id: 1, board_id: 2, chip: ChipFamily::Esp32,
            minimum_revision: 3, maximum_revision: 4,
            channel: ReleaseChannel::Development, minimum_flash_bytes: 4 * 1024 * 1024,
            layout_id: 7, bootloader_abi: 2, version: 9,
            image_size: bytes.len() as u32, image_sha256: test_digest(bytes),
        }
    }
    fn identity() -> DeviceIdentity {
        DeviceIdentity {
            product_id: 1, board_id: 2, chip: ChipFamily::Esp32,
            silicon_revision: 3, flash_bytes: 4 * 1024 * 1024,
            layout_id: 7, bootloader_abi: 2,
            channel: ReleaseChannel::Development, current_version: 8,
            active_slot: OtaSlot::A,
        }
    }

    #[test]
    fn installs_inactive_slot_only_after_stream_and_readback_validation() {
        let bytes = test_image();
        let release = descriptor(&bytes);
        let mut source = Source { bytes: bytes.clone(), offset: 0 };
        let mut flash = Flash::new(4096);
        let mut validator = Validator(true);
        let result = install(&mut source, &mut flash, &Auth(true), &Hashes, &mut validator,
            identity(), &release, &[0; 64], OtaSlot::B, 4096);
        assert_eq!(result, Ok(()));
        assert!(flash.erased && flash.activated);
        assert_eq!(flash.active, OtaSlot::B);
        assert_eq!(&flash.slots[1][..bytes.len()], bytes.as_slice());
    }

    #[test]
    fn invalid_signature_is_rejected_before_any_erase() {
        let bytes = test_image();
        let release = descriptor(&bytes);
        let mut source = Source { bytes, offset: 0 };
        let mut flash = Flash::new(4096);
        let mut validator = Validator(true);
        let result = install(&mut source, &mut flash, &Auth(false), &Hashes, &mut validator,
            identity(), &release, &[0; 64], OtaSlot::B, 4096);
        assert_eq!(result, Err(TransactionError::Preflight(InstallError::InvalidSignature)));
        assert!(!flash.erased && !flash.activated);
    }

    #[test]
    fn incompatible_release_is_rejected_before_any_erase() {
        let bytes = test_image();
        let mut release = descriptor(&bytes);
        release.chip = ChipFamily::Esp32S3;
        let mut source = Source { bytes, offset: 0 };
        let mut flash = Flash::new(4096);
        let mut validator = Validator(true);
        let result = install(&mut source, &mut flash, &Auth(true), &Hashes, &mut validator,
            identity(), &release, &[0; 64], OtaSlot::B, 4096);
        assert_eq!(result, Err(TransactionError::Preflight(InstallError::WrongChip)));
        assert!(!flash.erased && !flash.activated);
    }

    #[test]
    fn digest_mismatch_never_changes_boot_selection() {
        let bytes = test_image();
        let mut release = descriptor(&bytes);
        release.image_sha256[0] ^= 1;
        let mut source = Source { bytes, offset: 0 };
        let mut flash = Flash::new(4096);
        let mut validator = Validator(true);
        let result = install(&mut source, &mut flash, &Auth(true), &Hashes, &mut validator,
            identity(), &release, &[0; 64], OtaSlot::B, 4096);
        assert_eq!(result, Err(TransactionError::Preflight(InstallError::ImageDigestMismatch)));
        assert!(!flash.activated);
    }

    #[test]
    fn active_slot_and_oversized_image_are_rejected() {
        let bytes = test_image();
        let release = descriptor(&bytes);
        let mut source = Source { bytes: bytes.clone(), offset: 0 };
        let mut flash = Flash::new(4096);
        let mut validator = Validator(true);
        let active = install(&mut source, &mut flash, &Auth(true), &Hashes, &mut validator,
            identity(), &release, &[0; 64], OtaSlot::A, 4096);
        assert_eq!(active, Err(TransactionError::Preflight(InstallError::ActiveSlotTarget)));
        assert!(!flash.erased);

        let mut too_large = descriptor(&bytes);
        too_large.image_size = 4097;
        let mut source = Source { bytes, offset: 0 };
        let oversized = install(&mut source, &mut flash, &Auth(true), &Hashes, &mut validator,
            identity(), &too_large, &[0; 64], OtaSlot::B, 4096);
        assert_eq!(oversized, Err(TransactionError::Preflight(InstallError::ImageTooLarge)));
        assert!(!flash.erased);
    }
}
