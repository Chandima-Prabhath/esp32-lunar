//! Hardware-independent OTA installation transaction.
//!
//! The transaction consumes the repository's signed OTA v2 descriptor. It
//! authenticates and checks every device constraint before erasing flash,
//! streams arbitrary short network reads through aligned fixed buffers,
//! verifies the signed image digest and flash readback, validates the standard
//! ESP-IDF image, and only then changes the boot selection.

pub mod crypto;
pub mod esp_image;
pub mod protocol;

use crate::ChipFamily;
use protocol::{Channel, ReleaseDescriptor, SignedMetadata, SIGNING_PAYLOAD_SIZE};

pub const OTA_CHUNK_SIZE: usize = 1024;
pub const FLASH_WRITE_ALIGNMENT: usize = 16;
pub const FLASH_ERASE_SIZE: u32 = 4096;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OtaSlot { A, B }

impl OtaSlot {
    pub const fn other(self) -> Self {
        match self { Self::A => Self::B, Self::B => Self::A }
    }
    pub const fn image_index(self) -> usize {
        match self { Self::A => 0, Self::B => 1 }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DeviceIdentity {
    pub product_id: [u8; 24],
    pub board_id: [u8; 32],
    pub flash_layout_id: [u8; 24],
    pub hardware_revision: u16,
    pub mcu_family: u8,
    pub mcu_variant: u16,
    /// MCU major silicon revision as used by the signed OTA v2 descriptor.
    pub mcu_revision: u16,
    pub flash_bytes: u32,
    pub bootloader_abi: u16,
    pub channel: Channel,
    pub current_version: u32,
    pub active_slot: Option<OtaSlot>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InstallError {
    InvalidSignature,
    WrongProduct,
    WrongBoard,
    WrongFlashLayout,
    WrongMcuFamily,
    WrongMcuVariant,
    UnsupportedHardwareRevision,
    UnsupportedMcuRevision,
    InsufficientFlash,
    WrongBootloaderAbi,
    WrongReleaseChannel,
    NotNewer,
    InvalidImageIndex,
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
    fn verify(&self, signing_payload: &[u8; SIGNING_PAYLOAD_SIZE], signature: &[u8; 64]) -> bool;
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
    /// Erase every 4 KiB sector intersecting image_length bytes in this slot.
    fn erase(&mut self, slot: OtaSlot, image_length: u32) -> Result<(), Self::Error>;
    /// offset and bytes.len() must both be multiples of 16, which also satisfies unencrypted flash.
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
    ) -> Result<(), ()>;
}

#[derive(Debug, Eq, PartialEq)]
pub enum TransactionError<SourceError, FlashError> {
    Preflight(InstallError),
    Source(SourceError),
    Flash(FlashError),
}

/// Authenticate, preflight, stream, hash, read back, validate and only then
/// activate the requested inactive A/B slot. Memory usage is fixed at two 1 KiB
/// buffers regardless of firmware image size.
pub fn install<S, F, A, H, V>(
    source: &mut S,
    flash: &mut F,
    authenticator: &A,
    hashes: &H,
    validator: &mut V,
    identity: DeviceIdentity,
    metadata: &SignedMetadata,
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
    let descriptor = &metadata.descriptor;
    let image_index = target.image_index();
    let image_size = descriptor.image_size[image_index];
    let image_digest = descriptor.image_sha256[image_index];

    if identity.active_slot == Some(target) {
        return Err(reject(InstallError::ActiveSlotTarget));
    }
    let signing_payload = descriptor.signing_payload()
        .map_err(|_| reject(InstallError::InvalidSignature))?;
    if !authenticator.verify(&signing_payload, &metadata.signature) {
        return Err(reject(InstallError::InvalidSignature));
    }
    if descriptor.product_id != identity.product_id {
        return Err(reject(InstallError::WrongProduct));
    }
    if descriptor.board_id != identity.board_id {
        return Err(reject(InstallError::WrongBoard));
    }
    if descriptor.flash_layout_id != identity.flash_layout_id {
        return Err(reject(InstallError::WrongFlashLayout));
    }
    if descriptor.mcu_family != identity.mcu_family {
        return Err(reject(InstallError::WrongMcuFamily));
    }
    if descriptor.mcu_variant != identity.mcu_variant {
        return Err(reject(InstallError::WrongMcuVariant));
    }
    if identity.hardware_revision < descriptor.hardware_revision_min
        || identity.hardware_revision > descriptor.hardware_revision_max
    {
        return Err(reject(InstallError::UnsupportedHardwareRevision));
    }
    if identity.mcu_revision < descriptor.mcu_revision_min
        || identity.mcu_revision > descriptor.mcu_revision_max
    {
        return Err(reject(InstallError::UnsupportedMcuRevision));
    }
    if identity.flash_bytes < descriptor.minimum_flash_bytes {
        return Err(reject(InstallError::InsufficientFlash));
    }
    if descriptor.required_bootloader_abi != identity.bootloader_abi {
        return Err(reject(InstallError::WrongBootloaderAbi));
    }
    if descriptor.channel != identity.channel {
        return Err(reject(InstallError::WrongReleaseChannel));
    }
    if descriptor.channel == Channel::Stable && identity.hardware_revision == 0 {
        return Err(reject(InstallError::UnsupportedHardwareRevision));
    }
    if descriptor.firmware_version <= identity.current_version {
        return Err(reject(InstallError::NotNewer));
    }
    if image_index > 1 {
        return Err(reject(InstallError::InvalidImageIndex));
    }
    if image_size == 0 {
        return Err(reject(InstallError::EmptyImage));
    }
    if image_size > slot_capacity {
        return Err(reject(InstallError::ImageTooLarge));
    }

    // No flash operation is allowed before signed metadata and compatibility
    // checks have completed.
    flash.erase(target, image_size).map_err(TransactionError::Flash)?;

    let mut source_hash = hashes.start();
    let mut flash_hash = hashes.start();
    let mut write_buffer = [0u8; OTA_CHUNK_SIZE];
    let mut read_buffer = [0u8; OTA_CHUNK_SIZE];
    let mut offset = 0u32;

    while offset < image_size {
        let remaining = (image_size - offset) as usize;
        let wanted = core::cmp::min(remaining, write_buffer.len());
        let mut count = 0usize;

        // Network readers are permitted to return any positive short read.
        // Fill the bounded staging window before programming flash.
        while count < wanted {
            let read = source.read(&mut write_buffer[count..wanted])
                .map_err(TransactionError::Source)?;
            if read == 0 {
                return Err(reject(InstallError::SourceEndedEarly));
            }
            if read > wanted - count {
                return Err(reject(InstallError::SourceHasTrailingData));
            }
            count += read;
        }

        hashes.update(&mut source_hash, &write_buffer[..count]);
        let programmed = (count + FLASH_WRITE_ALIGNMENT - 1) & !(FLASH_WRITE_ALIGNMENT - 1);
        if programmed > count {
            write_buffer[count..programmed].fill(0xff);
        }
        flash.write(target, offset, &write_buffer[..programmed])
            .map_err(TransactionError::Flash)?;
        offset += count as u32;
    }

    let mut extra = [0u8; 1];
    if source.read(&mut extra).map_err(TransactionError::Source)? != 0 {
        return Err(reject(InstallError::SourceHasTrailingData));
    }
    if hashes.finish(source_hash) != image_digest {
        return Err(reject(InstallError::ImageDigestMismatch));
    }

    // Hash the bytes actually stored in flash, not merely the network buffer.
    let mut offset = 0u32;
    while offset < image_size {
        let remaining = (image_size - offset) as usize;
        let count = core::cmp::min(remaining, read_buffer.len());
        flash.read(target, offset, &mut read_buffer[..count])
            .map_err(TransactionError::Flash)?;
        hashes.update(&mut flash_hash, &read_buffer[..count]);
        offset += count as u32;
    }
    if hashes.finish(flash_hash) != image_digest {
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
            // Simulate an HTTP reader that frequently returns short chunks.
            let count = core::cmp::min(17, core::cmp::min(
                output.len(), self.bytes.len().saturating_sub(self.offset)
            ));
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
        writes_aligned: bool,
    }
    impl Flash {
        fn new(capacity: usize) -> Self {
            Self {
                slots: [std::vec![0xff; capacity], std::vec![0xff; capacity]],
                active: OtaSlot::A,
                erased: false,
                activated: false,
                writes_aligned: true,
            }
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
            self.writes_aligned &= offset % FLASH_WRITE_ALIGNMENT as u32 == 0 && bytes.len() % FLASH_WRITE_ALIGNMENT == 0;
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
        fn verify(&self, _: &[u8; SIGNING_PAYLOAD_SIZE], _: &[u8; 64]) -> bool { self.0 }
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

    fn test_image() -> Vec<u8> { (0..2501).map(|n| (n % 251) as u8).collect() }
    fn test_digest(bytes: &[u8]) -> [u8; 32] {
        let hashes = Hashes;
        let mut state = hashes.start();
        hashes.update(&mut state, bytes);
        hashes.finish(state)
    }
    fn id<const N: usize>(value: &[u8]) -> [u8; N] {
        let mut out = [0; N];
        out[..value.len()].copy_from_slice(value);
        out
    }
    fn metadata(bytes: &[u8]) -> SignedMetadata {
        let digest = test_digest(bytes);
        SignedMetadata {
            descriptor: ReleaseDescriptor {
                firmware_version: 9,
                hardware_revision_min: 0,
                hardware_revision_max: 0,
                required_bootloader_abi: 2,
                channel: Channel::Development,
                mcu_family: 1,
                mcu_variant: 1,
                mcu_revision_min: 301,
                mcu_revision_max: 301,
                product_id: id(b"moonlamp"),
                board_id: id(b"esp32-prototype"),
                flash_layout_id: id(b"lunar-esp32-idf-ab-v1"),
                minimum_flash_bytes: 4 * 1024 * 1024,
                image_size: [bytes.len() as u32; 2],
                image_sha256: [digest; 2],
            },
            signature: [0; 64],
        }
    }
    fn identity() -> DeviceIdentity {
        DeviceIdentity {
            product_id: id(b"moonlamp"),
            board_id: id(b"esp32-prototype"),
            flash_layout_id: id(b"lunar-esp32-idf-ab-v1"),
            hardware_revision: 0,
            mcu_family: 1,
            mcu_variant: 1,
            mcu_revision: 301,
            flash_bytes: 4 * 1024 * 1024,
            bootloader_abi: 2,
            channel: Channel::Development,
            current_version: 8,
            active_slot: Some(OtaSlot::A),
        }
    }

    #[test]
    fn installs_inactive_slot_with_short_reads_and_aligned_flash_writes() {
        let bytes = test_image();
        let metadata = metadata(&bytes);
        let mut source = Source { bytes: bytes.clone(), offset: 0 };
        let mut flash = Flash::new(4096);
        let mut validator = Validator(true);
        let result = install(&mut source, &mut flash, &Auth(true), &Hashes, &mut validator,
            identity(), &metadata, OtaSlot::B, 4096);
        assert_eq!(result, Ok(()));
        assert!(flash.erased && flash.activated && flash.writes_aligned);
        assert_eq!(flash.active, OtaSlot::B);
        assert_eq!(&flash.slots[1][..bytes.len()], bytes.as_slice());
        assert_eq!(flash.slots[1][bytes.len()], 0xff);
    }

    #[test]
    fn invalid_signature_is_rejected_before_any_erase() {
        let bytes = test_image();
        let metadata = metadata(&bytes);
        let mut source = Source { bytes, offset: 0 };
        let mut flash = Flash::new(4096);
        let mut validator = Validator(true);
        let result = install(&mut source, &mut flash, &Auth(false), &Hashes, &mut validator,
            identity(), &metadata, OtaSlot::B, 4096);
        assert_eq!(result, Err(TransactionError::Preflight(InstallError::InvalidSignature)));
        assert!(!flash.erased && !flash.activated);
    }

    #[test]
    fn incompatible_mcu_is_rejected_before_any_erase() {
        let bytes = test_image();
        let mut metadata = metadata(&bytes);
        metadata.descriptor.mcu_family = 2;
        let mut source = Source { bytes, offset: 0 };
        let mut flash = Flash::new(4096);
        let mut validator = Validator(true);
        let result = install(&mut source, &mut flash, &Auth(true), &Hashes, &mut validator,
            identity(), &metadata, OtaSlot::B, 4096);
        assert_eq!(result, Err(TransactionError::Preflight(InstallError::WrongMcuFamily)));
        assert!(!flash.erased && !flash.activated);
    }

    #[test]
    fn digest_mismatch_never_changes_boot_selection() {
        let bytes = test_image();
        let mut metadata = metadata(&bytes);
        metadata.descriptor.image_sha256[1][0] ^= 1;
        let mut source = Source { bytes, offset: 0 };
        let mut flash = Flash::new(4096);
        let mut validator = Validator(true);
        let result = install(&mut source, &mut flash, &Auth(true), &Hashes, &mut validator,
            identity(), &metadata, OtaSlot::B, 4096);
        assert_eq!(result, Err(TransactionError::Preflight(InstallError::ImageDigestMismatch)));
        assert!(!flash.activated);
    }

    #[test]
    fn active_slot_and_oversized_image_are_rejected() {
        let bytes = test_image();
        let metadata = metadata(&bytes);
        let mut source = Source { bytes: bytes.clone(), offset: 0 };
        let mut flash = Flash::new(4096);
        let mut validator = Validator(true);
        let active = install(&mut source, &mut flash, &Auth(true), &Hashes, &mut validator,
            identity(), &metadata, OtaSlot::A, 4096);
        assert_eq!(active, Err(TransactionError::Preflight(InstallError::ActiveSlotTarget)));
        assert!(!flash.erased);

        let mut too_large = metadata;
        too_large.descriptor.image_size[1] = 4097;
        let mut source = Source { bytes, offset: 0 };
        let oversized = install(&mut source, &mut flash, &Auth(true), &Hashes, &mut validator,
            identity(), &too_large, OtaSlot::B, 4096);
        assert_eq!(oversized, Err(TransactionError::Preflight(InstallError::ImageTooLarge)));
        assert!(!flash.erased);
    }
}
