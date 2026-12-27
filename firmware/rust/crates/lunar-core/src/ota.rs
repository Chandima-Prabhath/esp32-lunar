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
    TransactionNotStarted,
}

pub trait ReleaseAuthenticator {
    /// Verify both the Ed25519 signature and the manifest's key identifier.
    fn verify(&self, signed: &SignedUpdateManifest) -> bool;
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
pub fn preflight<A: ReleaseAuthenticator>(
    authenticator: &A,
    identity: DeviceIdentity,
    signed: &SignedUpdateManifest,
    target: OtaSlot,
    slot_capacity: u32,
) -> Result<PreparedUpdate, InstallError> {
    if identity.active_slot == Some(target) {
        return Err(InstallError::ActiveSlotTarget);
    }

    let manifest = &signed.manifest;
    manifest.validate().map_err(|_| InstallError::InvalidManifest)?;
    if !authenticator.verify(signed) {
        return Err(InstallError::InvalidSignature);
    }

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

    Ok(PreparedUpdate { manifest: *manifest, target, slot_capacity })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PreparedUpdate {
    manifest: UpdateManifest,
    target: OtaSlot,
    slot_capacity: u32,
}

impl PreparedUpdate {
    pub const fn image_size(&self) -> u32 { self.manifest.image_size }
    pub const fn target_slot(&self) -> OtaSlot { self.target }
    pub const fn slot_capacity(&self) -> u32 { self.slot_capacity }
}

/// Stream exactly the signed image into the inactive slot. Memory consumption
/// is fixed at two 1 KiB buffers, independent of firmware image size.
/// A validated update may be prepared before opening the image connection.
/// Constructing this transaction does not erase flash. Call `start` only
/// after the image HTTP response has passed status and exact-length checks.
pub struct OtaTransaction<'a, F, H, V>
where
    F: OtaFlash,
    H: Sha256Engine,
    V: InstalledImageValidator<F>,
{
    flash: &'a mut F,
    hashes: &'a H,
    validator: &'a mut V,
    target: OtaSlot,
    manifest: UpdateManifest,
    slot_capacity: u32,
    started: bool,
    received: u32,
    written: u32,
    buffered: usize,
    source_hash: H::State,
    write_buffer: [u8; OTA_CHUNK_SIZE],
}

impl<'a, F, H, V> OtaTransaction<'a, F, H, V>
where
    F: OtaFlash,
    H: Sha256Engine,
    V: InstalledImageValidator<F>,
{
    pub fn new(
        flash: &'a mut F,
        hashes: &'a H,
        validator: &'a mut V,
        prepared: &PreparedUpdate,
    ) -> Self {
        Self {
            flash,
            hashes,
            validator,
            target: prepared.target,
            manifest: prepared.manifest,
            slot_capacity: prepared.slot_capacity,
            started: false,
            received: 0,
            written: 0,
            buffered: 0,
            source_hash: hashes.start(),
            write_buffer: [0u8; OTA_CHUNK_SIZE],
        }
    }

    /// Erase only after the transport has accepted an unredirected 200
    /// response and verified its Content-Length against the signed manifest.
    pub fn start(&mut self) -> Result<(), TransactionError<core::convert::Infallible, F::Error>> {
        if self.started { return Ok(()); }
        self.flash.erase(self.target, self.manifest.image_size)
            .map_err(TransactionError::Flash)?;
        self.started = true;
        Ok(())
    }

    /// Accept an arbitrary response-body fragment and coalesce it into
    /// fixed, aligned 1 KiB flash writes.
    pub fn push(
        &mut self,
        bytes: &[u8],
    ) -> Result<(), TransactionError<core::convert::Infallible, F::Error>> {
        if !self.started {
            return Err(TransactionError::Preflight(InstallError::TransactionNotStarted));
        }
        let next = self.received.checked_add(bytes.len() as u32)
            .ok_or(TransactionError::Preflight(InstallError::ImageTooLarge))?;
        if next > self.manifest.image_size {
            return Err(TransactionError::Preflight(InstallError::SourceHasTrailingData));
        }

        self.hashes.update(&mut self.source_hash, bytes);
        self.received = next;
        let mut remaining = bytes;
        while !remaining.is_empty() {
            let count = core::cmp::min(OTA_CHUNK_SIZE - self.buffered, remaining.len());
            self.write_buffer[self.buffered..self.buffered + count]
                .copy_from_slice(&remaining[..count]);
            self.buffered += count;
            remaining = &remaining[count..];

            if self.buffered == OTA_CHUNK_SIZE {
                self.flash.write(self.target, self.written, &self.write_buffer)
                    .map_err(TransactionError::Flash)?;
                self.written += OTA_CHUNK_SIZE as u32;
                self.buffered = 0;
            }
        }
        Ok(())
    }

    /// Finalize only after exactly the signed image length has arrived. This
    /// pads the final flash word, checks both hashes, validates the ESP image,
    /// and finally activates the inactive slot.
    pub fn finish(
        mut self,
    ) -> Result<(), TransactionError<core::convert::Infallible, F::Error>> {
        if !self.started {
            return Err(TransactionError::Preflight(InstallError::TransactionNotStarted));
        }
        if self.received != self.manifest.image_size {
            return Err(TransactionError::Preflight(InstallError::SourceEndedEarly));
        }

        if self.hashes.finish(self.source_hash) != self.manifest.image_sha256 {
            return Err(TransactionError::Preflight(InstallError::ImageDigestMismatch));
        }

        if self.buffered != 0 {
            let programmed = (self.buffered + FLASH_WRITE_ALIGNMENT - 1)
                & !(FLASH_WRITE_ALIGNMENT - 1);
            if self.written.checked_add(programmed as u32).is_none_or(|end| end > self.slot_capacity) {
                return Err(TransactionError::Preflight(InstallError::ImageTooLarge));
            }
            self.write_buffer[self.buffered..programmed].fill(0xff);
            self.flash.write(self.target, self.written, &self.write_buffer[..programmed])
                .map_err(TransactionError::Flash)?;
            self.written += programmed as u32;
            self.buffered = 0;
        }

        let mut flash_hash = self.hashes.start();
        let mut read_buffer = [0u8; OTA_CHUNK_SIZE];
        let mut offset = 0u32;
        while offset < self.manifest.image_size {
            let remaining = (self.manifest.image_size - offset) as usize;
            let count = core::cmp::min(remaining, read_buffer.len());
            self.flash.read(self.target, offset, &mut read_buffer[..count])
                .map_err(TransactionError::Flash)?;
            self.hashes.update(&mut flash_hash, &read_buffer[..count]);
            offset += count as u32;
        }
        if self.hashes.finish(flash_hash) != self.manifest.image_sha256 {
            return Err(TransactionError::Preflight(InstallError::FlashReadbackDigestMismatch));
        }

        self.validator.validate(self.flash, self.target, &self.manifest)
            .map_err(|_| TransactionError::Preflight(InstallError::InvalidEspImage))?;
        self.flash.activate(self.target).map_err(TransactionError::Flash)?;
        Ok(())
    }

    pub const fn received_bytes(&self) -> u32 { self.received }
    pub const fn expected_bytes(&self) -> u32 { self.manifest.image_size }
}

/// Pull-based convenience wrapper for host tests and simple sources. The
/// network transport uses `OtaTransaction` directly as a streaming sink.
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
    let prepared = preflight(authenticator, identity, signed, target, slot_capacity)
        .map_err(TransactionError::Preflight)?;
    let mut transaction = OtaTransaction::new(flash, hashes, validator, &prepared);
    transaction.start().map_err(|error| match error {
        TransactionError::Flash(error) => TransactionError::Flash(error),
        TransactionError::Preflight(error) => TransactionError::Preflight(error),
        TransactionError::Source(never) => match never {},
    })?;

    let mut buffer = [0u8; OTA_CHUNK_SIZE];
    while transaction.received_bytes() < transaction.expected_bytes() {
        let remaining = (transaction.expected_bytes() - transaction.received_bytes()) as usize;
        let wanted = core::cmp::min(remaining, buffer.len());
        let count = source.read(&mut buffer[..wanted]).await
            .map_err(TransactionError::Source)?;
        if count == 0 {
            return Err(TransactionError::Preflight(InstallError::SourceEndedEarly));
        }
        if count > wanted {
            return Err(TransactionError::Preflight(InstallError::SourceHasTrailingData));
        }
        transaction.push(&buffer[..count]).map_err(|error| match error {
            TransactionError::Flash(error) => TransactionError::Flash(error),
            TransactionError::Preflight(error) => TransactionError::Preflight(error),
            TransactionError::Source(never) => match never {},
        })?;
    }

    let mut extra = [0u8; 1];
    if source.read(&mut extra).await.map_err(TransactionError::Source)? != 0 {
        return Err(TransactionError::Preflight(InstallError::SourceHasTrailingData));
    }

    transaction.finish().map_err(|error| match error {
        TransactionError::Flash(error) => TransactionError::Flash(error),
        TransactionError::Preflight(error) => TransactionError::Preflight(error),
        TransactionError::Source(never) => match never {},
    })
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
        fn verify(&self, _: &SignedUpdateManifest) -> bool { self.0 }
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
    fn transaction_construction_does_not_erase_until_http_headers_are_accepted() {
        let bytes = test_image();
        let metadata = signed(&bytes);
        let prepared = preflight(&Auth(true), identity(), &metadata, OtaSlot::B, 4096).unwrap();
        let mut flash = Flash::new(4096);
        let mut validator = Validator(true);
        {
            let mut transaction = OtaTransaction::new(
                &mut flash, &Hashes, &mut validator, &prepared
            );
            assert_eq!(
                transaction.push(b"premature"),
                Err(TransactionError::Preflight(InstallError::TransactionNotStarted))
            );
        }
        assert!(!flash.erased);
        assert!(!flash.activated);
    }

    #[test]
    fn push_transaction_accepts_arbitrary_fragment_boundaries() {
        let bytes = test_image();
        let metadata = signed(&bytes);
        let prepared = preflight(&Auth(true), identity(), &metadata, OtaSlot::B, 4096).unwrap();
        let mut flash = Flash::new(4096);
        let mut validator = Validator(true);
        let mut transaction = OtaTransaction::new(
            &mut flash, &Hashes, &mut validator, &prepared
        );
        transaction.start().unwrap();
        for fragment in bytes.chunks(13) {
            transaction.push(fragment).unwrap();
        }
        assert_eq!(transaction.received_bytes(), bytes.len() as u32);
        assert_eq!(transaction.finish(), Ok(()));
        assert!(flash.activated && flash.writes_aligned);
        assert_eq!(&flash.slots[1][..bytes.len()], bytes.as_slice());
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
