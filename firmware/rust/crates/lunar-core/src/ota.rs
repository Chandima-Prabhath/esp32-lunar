//! Hardware-independent, single-image OTA installation transaction.
//!
//! The signed manifest is the only release contract. It describes one
//! position-independent ESP-IDF application image; the device discovers its
//! active partition and selects the inactive OTA slot locally. The installer
//! authenticates and checks compatibility before erase, streams through fixed
//! buffers, verifies network and flash hashes, validates the ESP image, and
//! activates only after every check succeeds.

pub mod crypto;
pub mod esp_image;

use core::future::Future;
use crate::update::{SignedUpdateManifest, UpdateChannel, UpdateManifest, SIGNING_PAYLOAD_SIZE};

pub const OTA_CHUNK_SIZE: usize = 1024;
pub const FLASH_WRITE_ALIGNMENT: usize = 16;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OtaSlot { A, B }

impl OtaSlot {
    pub const fn other(self) -> Self {
        match self { Self::A => Self::B, Self::B => Self::A }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DeviceIdentity {
    pub product_id: [u8; 16],
    pub board_id: [u8; 24],
    pub layout_id: [u8; 16],
    pub hardware_revision: u16,
    pub mcu_family: u8,
    pub mcu_variant: u16,
    pub silicon_revision: u16,
    pub flash_bytes: u32,
    pub bootloader_abi: u16,
    pub channel: UpdateChannel,
    pub current_version: u32,
    /// Persistent security-version floor. This is not a substitute for a
    /// hardware-backed anti-rollback counter on a physically hostile device.
    pub current_security_version: u32,
    pub active_slot: Option<OtaSlot>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InstallError {
    InvalidManifest,
    InvalidSignature,
    WrongProduct,
    WrongBoard,
    WrongFlashLayout,
    WrongMcuFamily,
    WrongMcuVariant,
    UnsupportedHardwareRevision,
    UnsupportedSiliconRevision,
    InsufficientFlash,
    WrongBootloaderAbi,
    WrongReleaseChannel,
    NotNewer,
    SecurityVersionRollback,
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
    /// Return zero only at EOF. Implementations must never return more than
    /// the supplied output buffer can hold.
    fn read<'a>(&'a mut self, output: &'a mut [u8]) -> impl Future<Output = Result<usize, Self::Error>> + 'a;
}

pub trait Sha256Engine {
    type State;
    fn start(&self) -> Self::State;
    fn update(&self, state: &mut Self::State, bytes: &[u8]);
    fn finish(&self, state: Self::State) -> [u8; 32];
}

pub trait OtaFlash {
    type Error;
    /// Erase every sector intersecting image_length bytes in the target slot.
    fn erase(&mut self, slot: OtaSlot, image_length: u32) -> Result<(), Self::Error>;
    /// offset and bytes.len() must both be multiples of 16.
    fn write(&mut self, slot: OtaSlot, offset: u32, bytes: &[u8]) -> Result<(), Self::Error>;
    fn read(&mut self, slot: OtaSlot, offset: u32, output: &mut [u8]) -> Result<(), Self::Error>;
    /// Change boot selection only after all validation has succeeded.
    fn activate(&mut self, slot: OtaSlot) -> Result<(), Self::Error>;
}

pub trait InstalledImageValidator<F: OtaFlash> {
    fn validate(
        &mut self,
        flash: &mut F,
        slot: OtaSlot,
        manifest: &UpdateManifest,
    ) -> Result<(), ()>;
}

#[derive(Debug, Eq, PartialEq)]
pub enum TransactionError<SourceError, FlashError> {
    Preflight(InstallError),
    Source(SourceError),
    Flash(FlashError),
}

/// Authenticate and check every target constraint before requesting image
/// bytes or touching flash.
pub fn preflight<'a, A: ReleaseAuthenticator>(
    authenticator: &A,
    identity: DeviceIdentity,
    signed: &'a SignedUpdateManifest,
    target: OtaSlot,
    slot_capacity: u32,
) -> Result<&'a UpdateManifest, InstallError> {
    if identity.active_slot == Some(target) {
        return Err(InstallError::ActiveSlotTarget);
    }

    let manifest = &signed.manifest;
    let payload = manifest.signing_payload().map_err(|_| InstallError::InvalidManifest)?;
    if !authenticator.verify(&payload, &signed.signature) {
        return Err(InstallError::InvalidSignature);
    }
    manifest.validate().map_err(|_| InstallError::InvalidManifest)?;

    if manifest.product_id != identity.product_id { return Err(InstallError::WrongProduct); }
    if manifest.board_id != identity.board_id { return Err(InstallError::WrongBoard); }
    if manifest.layout_id != identity.layout_id { return Err(InstallError::WrongFlashLayout); }
    if manifest.mcu_family != identity.mcu_family { return Err(InstallError::WrongMcuFamily); }
    if manifest.mcu_variant != identity.mcu_variant { return Err(InstallError::WrongMcuVariant); }
    if identity.hardware_revision < manifest.hardware_revision_min
        || identity.hardware_revision > manifest.hardware_revision_max {
        return Err(InstallError::UnsupportedHardwareRevision);
    }
    if identity.silicon_revision < manifest.silicon_revision_min
        || identity.silicon_revision > manifest.silicon_revision_max {
        return Err(InstallError::UnsupportedSiliconRevision);
    }
    if identity.flash_bytes < manifest.minimum_flash_bytes {
        return Err(InstallError::InsufficientFlash);
    }
    if manifest.bootloader_abi != identity.bootloader_abi {
        return Err(InstallError::WrongBootloaderAbi);
    }
    if manifest.channel != identity.channel {
        return Err(InstallError::WrongReleaseChannel);
    }
    if manifest.firmware_version <= identity.current_version {
        return Err(InstallError::NotNewer);
    }
    if manifest.security_version < identity.current_security_version {
        return Err(InstallError::SecurityVersionRollback);
    }
    if manifest.image_size == 0 {
        return Err(InstallError::EmptyImage);
    }
    if manifest.image_size > slot_capacity {
        return Err(InstallError::ImageTooLarge);
    }

    Ok(manifest)
}

/// Stream exactly the signed image into the inactive slot. Memory consumption
/// is fixed at two 1 KiB buffers, independent of firmware image size.
pub async fn install<S, F, A, H, V>(
    source: &mut S,
    flash: &mut F,
    authenticator: &A,
    hashes: &H,
    validator: &mut V,
    identity: DeviceIdentity,
    signed: &SignedUpdateManifest,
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
    let manifest = preflight(authenticator, identity, signed, target, slot_capacity)
        .map_err(TransactionError::Preflight)?;
    let reject = |error| TransactionError::Preflight(error);
    let image_size = manifest.image_size;
    let expected_digest = manifest.image_sha256;

    // This is the first destructive operation; all signature and compatibility
    // checks above must have completed before reaching it.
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
        while count < wanted {
            let read = source.read(&mut write_buffer[count..wanted]).await
                .map_err(TransactionError::Source)?;
            if read == 0 { return Err(reject(InstallError::SourceEndedEarly)); }
            if read > wanted - count { return Err(reject(InstallError::SourceHasTrailingData)); }
            count += read;
        }

        hashes.update(&mut source_hash, &write_buffer[..count]);
        let programmed = (count + FLASH_WRITE_ALIGNMENT - 1) & !(FLASH_WRITE_ALIGNMENT - 1);
        if programmed > count { write_buffer[count..programmed].fill(0xff); }
        flash.write(target, offset, &write_buffer[..programmed])
            .map_err(TransactionError::Flash)?;
        offset += count as u32;
    }

    // The source is length-limited by the HTTP response's authenticated
    // Content-Length. Ask once for EOF so a transport adapter that observes
    // bytes beyond that boundary can fail closed rather than truncate them.
    let mut extra = [0u8; 1];
    if source.read(&mut extra).await.map_err(TransactionError::Source)? != 0 {
        return Err(reject(InstallError::SourceHasTrailingData));
    }
    if hashes.finish(source_hash) != expected_digest {
        return Err(reject(InstallError::ImageDigestMismatch));
    }

    // Hash what is physically stored, not only the bytes received over TCP.
    let mut offset = 0u32;
    while offset < image_size {
        let remaining = (image_size - offset) as usize;
        let count = core::cmp::min(remaining, read_buffer.len());
        flash.read(target, offset, &mut read_buffer[..count])
            .map_err(TransactionError::Flash)?;
        hashes.update(&mut flash_hash, &read_buffer[..count]);
        offset += count as u32;
    }
    if hashes.finish(flash_hash) != expected_digest {
        return Err(reject(InstallError::FlashReadbackDigestMismatch));
    }

    validator.validate(flash, target, manifest)
        .map_err(|_| reject(InstallError::InvalidEspImage))?;
    flash.activate(target).map_err(TransactionError::Flash)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    extern crate std;
    use std::vec::Vec;
    use core::future::Future;
    use std::sync::Arc;
    use std::task::{Context, Poll, Wake, Waker};

    fn block_on<F: Future>(future: F) -> F::Output {
        struct NoopWake;
        impl Wake for NoopWake { fn wake(self: Arc<Self>) {} }
        let waker = Waker::from(Arc::new(NoopWake));
        let mut context = Context::from_waker(&waker);
        let mut future = std::pin::pin!(future);
        loop {
            match future.as_mut().poll(&mut context) {
                Poll::Ready(value) => return value,
                Poll::Pending => std::thread::yield_now(),
            }
        }
    }

    struct Source { bytes: Vec<u8>, offset: usize }
    impl ImageSource for Source {
        type Error = ();
        fn read<'a>(&'a mut self, output: &'a mut [u8]) -> impl Future<Output = Result<usize, Self::Error>> + 'a {
            async move {
                let count = core::cmp::min(17, core::cmp::min(
                    output.len(), self.bytes.len().saturating_sub(self.offset)
                ));
                output[..count].copy_from_slice(&self.bytes[self.offset..self.offset + count]);
                self.offset += count;
                Ok(count)
            }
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
            self.writes_aligned &= offset % FLASH_WRITE_ALIGNMENT as u32 == 0
                && bytes.len() % FLASH_WRITE_ALIGNMENT == 0;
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
        fn validate(&mut self, _: &mut Flash, _: OtaSlot, _: &UpdateManifest) -> Result<(), ()> {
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
    fn signed(bytes: &[u8]) -> SignedUpdateManifest {
        let manifest = UpdateManifest {
            firmware_version: 9,
            security_version: 1,
            channel: UpdateChannel::Development,
            mcu_family: 1,
            mcu_variant: 1,
            hardware_revision_min: 0,
            hardware_revision_max: 0,
            silicon_revision_min: 301,
            silicon_revision_max: 301,
            bootloader_abi: 2,
            minimum_flash_bytes: 4 * 1024 * 1024,
            image_size: bytes.len() as u32,
            product_id: id(b"moonlamp"),
            board_id: id(b"esp32-prototype"),
            layout_id: id(b"lunar-esp32-ab"),
            image_sha256: test_digest(bytes),
            key_id: [1; 8],
        };
        SignedUpdateManifest { manifest, signature: [0; 64] }
    }
    fn identity() -> DeviceIdentity {
        DeviceIdentity {
            product_id: id(b"moonlamp"),
            board_id: id(b"esp32-prototype"),
            layout_id: id(b"lunar-esp32-ab"),
            hardware_revision: 0,
            mcu_family: 1,
            mcu_variant: 1,
            silicon_revision: 301,
            flash_bytes: 4 * 1024 * 1024,
            bootloader_abi: 2,
            channel: UpdateChannel::Development,
            current_version: 8,
            current_security_version: 1,
            active_slot: Some(OtaSlot::A),
        }
    }

    #[test]
    fn installs_signed_single_image_into_device_selected_inactive_slot() {
        let bytes = test_image();
        let metadata = signed(&bytes);
        let mut source = Source { bytes: bytes.clone(), offset: 0 };
        let mut flash = Flash::new(4096);
        let mut validator = Validator(true);
        let result = block_on(install(&mut source, &mut flash, &Auth(true), &Hashes,
            &mut validator, identity(), &metadata, OtaSlot::B, 4096));
        assert_eq!(result, Ok(()));
        assert!(flash.erased && flash.activated && flash.writes_aligned);
        assert_eq!(flash.active, OtaSlot::B);
        assert_eq!(&flash.slots[1][..bytes.len()], bytes.as_slice());
        assert_eq!(flash.slots[1][bytes.len()], 0xff);
    }

    #[test]
    fn invalid_signature_is_rejected_before_any_erase() {
        let bytes = test_image();
        let metadata = signed(&bytes);
        let mut source = Source { bytes, offset: 0 };
        let mut flash = Flash::new(4096);
        let mut validator = Validator(true);
        let result = block_on(install(&mut source, &mut flash, &Auth(false), &Hashes,
            &mut validator, identity(), &metadata, OtaSlot::B, 4096));
        assert_eq!(result, Err(TransactionError::Preflight(InstallError::InvalidSignature)));
        assert!(!flash.erased && !flash.activated);
    }

    #[test]
    fn wrong_board_is_rejected_before_any_erase() {
        let bytes = test_image();
        let mut metadata = signed(&bytes);
        metadata.manifest.board_id = id(b"wrong-board");
        let mut source = Source { bytes, offset: 0 };
        let mut flash = Flash::new(4096);
        let mut validator = Validator(true);
        let result = block_on(install(&mut source, &mut flash, &Auth(true), &Hashes,
            &mut validator, identity(), &metadata, OtaSlot::B, 4096));
        assert_eq!(result, Err(TransactionError::Preflight(InstallError::WrongBoard)));
        assert!(!flash.erased && !flash.activated);
    }

    #[test]
    fn security_version_downgrade_is_rejected_before_erase() {
        let bytes = test_image();
        let mut metadata = signed(&bytes);
        metadata.manifest.security_version = 0;
        let mut source = Source { bytes, offset: 0 };
        let mut flash = Flash::new(4096);
        let mut validator = Validator(true);
        let mut device = identity();
        device.current_security_version = 1;
        let result = block_on(install(&mut source, &mut flash, &Auth(true), &Hashes,
            &mut validator, device, &metadata, OtaSlot::B, 4096));
        assert_eq!(result, Err(TransactionError::Preflight(InstallError::SecurityVersionRollback)));
        assert!(!flash.erased && !flash.activated);
    }

    #[test]
    fn digest_mismatch_never_changes_boot_selection() {
        let bytes = test_image();
        let mut metadata = signed(&bytes);
        metadata.manifest.image_sha256[0] ^= 1;
        let mut source = Source { bytes, offset: 0 };
        let mut flash = Flash::new(4096);
        let mut validator = Validator(true);
        let result = block_on(install(&mut source, &mut flash, &Auth(true), &Hashes,
            &mut validator, identity(), &metadata, OtaSlot::B, 4096));
        assert_eq!(result, Err(TransactionError::Preflight(InstallError::ImageDigestMismatch)));
        assert!(!flash.activated);
    }

    #[test]
    fn active_slot_and_oversized_image_are_rejected() {
        let bytes = test_image();
        let metadata = signed(&bytes);
        let mut source = Source { bytes: bytes.clone(), offset: 0 };
        let mut flash = Flash::new(4096);
        let mut validator = Validator(true);
        let active = block_on(install(&mut source, &mut flash, &Auth(true), &Hashes,
            &mut validator, identity(), &metadata, OtaSlot::A, 4096));
        assert_eq!(active, Err(TransactionError::Preflight(InstallError::ActiveSlotTarget)));
        assert!(!flash.erased);

        let mut oversized = signed(&bytes);
        oversized.manifest.image_size = 4097;
        let mut source = Source { bytes, offset: 0 };
        let result = block_on(install(&mut source, &mut flash, &Auth(true), &Hashes,
            &mut validator, identity(), &oversized, OtaSlot::B, 4096));
        assert_eq!(result, Err(TransactionError::Preflight(InstallError::ImageTooLarge)));
        assert!(!flash.erased);
    }
}
