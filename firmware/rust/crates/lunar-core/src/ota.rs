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
use crate::update::{SignedUpdateManifest, UpdateChannel, UpdateManifest};

pub const OTA_CHUNK_SIZE: usize = 1024;
pub const FLASH_WRITE_ALIGNMENT: usize = 16;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OtaSlot { A, B }

impl OtaSlot {
    pub const fn other(self) -> Self {
        match self { Self::A => Self::B, Self::B => Self::A }
    }
}

/// Persistent OTA version state. This is a flash-journal floor, not a
/// hardware-backed anti-rollback counter; physical flash rewriting remains
/// outside its threat model.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PendingOta {
    pub firmware_version: u32,
    pub security_version: u32,
    pub target_slot: OtaSlot,
    pub image_size: u32,
    pub image_sha256: [u8; 32],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct OtaVersionState {
    confirmed_firmware_version: u32,
    confirmed_security_version: u32,
    pending: Option<PendingOta>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OtaStateError {
    PendingAlreadyExists,
    FirmwareVersionNotNewer,
    SecurityVersionRollback,
    InvalidRunningImage,
}

pub const OTA_STATE_RECORD_SIZE: usize = 72;
const OTA_STATE_MAGIC: [u8; 4] = *b"LSTA";
const OTA_STATE_SCHEMA: u16 = 2;
const OTA_STATE_LEGACY_SCHEMA: u16 = 1;

impl OtaVersionState {
    pub const fn empty() -> Self {
        Self {
            confirmed_firmware_version: 0,
            confirmed_security_version: 0,
            pending: None,
        }
    }

    pub const fn confirmed_firmware_version(&self) -> u32 {
        self.confirmed_firmware_version
    }

    pub const fn confirmed_security_version(&self) -> u32 {
        self.confirmed_security_version
    }

    pub const fn pending(&self) -> Option<PendingOta> {
        self.pending
    }

    /// Seed an erased journal from the descriptor embedded in the image that
    /// is actually running. The caller must persist this before allowing OTA.
    pub fn from_running_image(
        firmware_version: u32,
        security_version: u32,
    ) -> Result<Self, OtaStateError> {
        if firmware_version == 0 {
            return Err(OtaStateError::InvalidRunningImage);
        }
        Ok(Self {
            confirmed_firmware_version: firmware_version,
            confirmed_security_version: security_version,
            pending: None,
        })
    }

    /// Reconcile a valid journal with the running image descriptor. A pending
    /// candidate is handled only by bootloader confirmation, never by seeding.
    pub fn reconcile_running_image(
        &mut self,
        firmware_version: u32,
        security_version: u32,
    ) -> Result<bool, OtaStateError> {
        if self.pending.is_some() {
            return Err(OtaStateError::PendingAlreadyExists);
        }
        if firmware_version == 0
            || firmware_version < self.confirmed_firmware_version
            || security_version < self.confirmed_security_version
        {
            return Err(OtaStateError::InvalidRunningImage);
        }
        let changed = firmware_version > self.confirmed_firmware_version
            || security_version > self.confirmed_security_version;
        self.confirmed_firmware_version = firmware_version;
        self.confirmed_security_version = security_version;
        Ok(changed)
    }

    pub fn stage(
        &mut self,
        manifest: &UpdateManifest,
        target_slot: OtaSlot,
    ) -> Result<(), OtaStateError> {
        if self.pending.is_some() {
            return Err(OtaStateError::PendingAlreadyExists);
        }
        if manifest.firmware_version <= self.confirmed_firmware_version {
            return Err(OtaStateError::FirmwareVersionNotNewer);
        }
        if manifest.security_version < self.confirmed_security_version {
            return Err(OtaStateError::SecurityVersionRollback);
        }
        self.pending = Some(PendingOta {
            firmware_version: manifest.firmware_version,
            security_version: manifest.security_version,
            target_slot,
            image_size: manifest.image_size,
            image_sha256: manifest.image_sha256,
        });
        Ok(())
    }

    /// Commit the pending version only when the bootloader reports that the
    /// corresponding target slot is the image which passed startup health.
    /// A slot mismatch means the bootloader rolled back; discard the candidate.
    pub fn confirm_pending(&mut self, booted_slot: OtaSlot) -> bool {
        let Some(pending) = self.pending else { return false; };
        if pending.target_slot != booted_slot {
            self.pending = None;
            return false;
        }
        self.confirmed_firmware_version = pending.firmware_version;
        self.confirmed_security_version = pending.security_version;
        self.pending = None;
        true
    }

    pub fn discard_pending(&mut self) {
        self.pending = None;
    }
}

pub fn encode_ota_version_state(
    generation: u32,
    state: &OtaVersionState,
    output: &mut [u8; OTA_STATE_RECORD_SIZE],
) -> Result<(), OtaStateError> {
    output.fill(0);
    output[0..4].copy_from_slice(&OTA_STATE_MAGIC);
    output[4..6].copy_from_slice(&OTA_STATE_SCHEMA.to_le_bytes());
    output[8..12].copy_from_slice(&generation.to_le_bytes());
    output[12..16].copy_from_slice(&state.confirmed_firmware_version.to_le_bytes());
    output[16..20].copy_from_slice(&state.confirmed_security_version.to_le_bytes());
    if let Some(pending) = state.pending {
        if pending.firmware_version <= state.confirmed_firmware_version {
            return Err(OtaStateError::FirmwareVersionNotNewer);
        }
        if pending.security_version < state.confirmed_security_version {
            return Err(OtaStateError::SecurityVersionRollback);
        }
        if pending.image_size == 0 || pending.image_sha256.iter().all(|byte| *byte == 0) {
            return Err(OtaStateError::InvalidRunningImage);
        }
        output[20..24].copy_from_slice(&pending.firmware_version.to_le_bytes());
        output[24..28].copy_from_slice(&pending.security_version.to_le_bytes());
        output[28] = match pending.target_slot { OtaSlot::A => 1, OtaSlot::B => 2 };
        output[32..64].copy_from_slice(&pending.image_sha256);
        output[64..68].copy_from_slice(&pending.image_size.to_le_bytes());
    }
    let crc = ota_state_crc32(&output[..68]);
    output[68..72].copy_from_slice(&crc.to_le_bytes());
    Ok(())
}

pub fn decode_ota_version_state(
    input: &[u8; OTA_STATE_RECORD_SIZE],
) -> Option<(u32, OtaVersionState)> {
    if input[0..4] != OTA_STATE_MAGIC
        || input[6..8] != [0, 0]
        || input[29..32] != [0, 0, 0]
    {
        return None;
    }

    let schema = u16::from_le_bytes([input[4], input[5]]);
    let (crc_offset, crc_end) = match schema {
        OTA_STATE_LEGACY_SCHEMA => (64, 68),
        OTA_STATE_SCHEMA => (68, 72),
        _ => return None,
    };
    let crc = u32::from_le_bytes(input[crc_offset..crc_end].try_into().ok()?);
    if crc != ota_state_crc32(&input[..crc_offset]) {
        return None;
    }

    let generation = u32::from_le_bytes(input[8..12].try_into().ok()?);
    let confirmed_firmware_version = u32::from_le_bytes(input[12..16].try_into().ok()?);
    let confirmed_security_version = u32::from_le_bytes(input[16..20].try_into().ok()?);
    let pending_firmware_version = u32::from_le_bytes(input[20..24].try_into().ok()?);
    let pending_security_version = u32::from_le_bytes(input[24..28].try_into().ok()?);
    let pending_image_size = if schema == OTA_STATE_SCHEMA {
        u32::from_le_bytes(input[64..68].try_into().ok()?)
    } else {
        // Schema 1 did not persist the signed image length. Such a pending
        // record is retained for recovery but cannot be confirmed by digest.
        0
    };
    let pending = match input[28] {
        0 if pending_firmware_version == 0
            && pending_security_version == 0
            && input[32..64].iter().all(|byte| *byte == 0)
            && pending_image_size == 0 => None,
        1 | 2 if pending_firmware_version > confirmed_firmware_version
            && pending_security_version >= confirmed_security_version
            && input[32..64].iter().any(|byte| *byte != 0)
            && (schema == OTA_STATE_LEGACY_SCHEMA || pending_image_size > 0) => Some(PendingOta {
                firmware_version: pending_firmware_version,
                security_version: pending_security_version,
                target_slot: if input[28] == 1 { OtaSlot::A } else { OtaSlot::B },
                image_size: pending_image_size,
                image_sha256: input[32..64].try_into().ok()?,
            }),
        _ => return None,
    };
    Some((generation, OtaVersionState {
        confirmed_firmware_version,
        confirmed_security_version,
        pending,
    }))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OtaJournalSlot {
    A,
    B,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OtaJournalSlotState {
    Erased,
    Valid(u32, OtaVersionState),
    Corrupt,
}

/// Select the newest recoverable OTA journal slot. A torn peer does not hide
/// a valid committed record; two invalid/non-erased slots are a hard error.
pub fn select_newest_ota_state(
    a: OtaJournalSlotState,
    b: OtaJournalSlotState,
) -> Result<Option<(u32, OtaVersionState, OtaJournalSlot)>, ()> {
    match (a, b) {
        (OtaJournalSlotState::Valid(ga, sa), OtaJournalSlotState::Valid(gb, sb)) => {
            if crate::sequence_is_newer(gb, ga) {
                Ok(Some((gb, sb, OtaJournalSlot::B)))
            } else {
                Ok(Some((ga, sa, OtaJournalSlot::A)))
            }
        }
        (OtaJournalSlotState::Valid(generation, state), _) =>
            Ok(Some((generation, state, OtaJournalSlot::A))),
        (_, OtaJournalSlotState::Valid(generation, state)) =>
            Ok(Some((generation, state, OtaJournalSlot::B))),
        (OtaJournalSlotState::Erased, OtaJournalSlotState::Erased) => Ok(None),
        _ => Err(()),
    }
}


fn ota_state_crc32(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for byte in bytes {
        crc ^= *byte as u32;
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xedb8_8320 & 0u32.wrapping_sub(crc & 1));
        }
    }
    !crc
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DeviceIdentity {
    pub product_id: [u8; 16],
    pub board_id: [u8; 16],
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
    /// Persist the signed candidate version before changing boot selection.
    /// Platform implementations use this hook for power-loss-safe rollback
    /// reconciliation; host/emulator adapters may keep the default no-op.
    fn before_activate(
        &mut self,
        _manifest: &UpdateManifest,
        _slot: OtaSlot,
    ) -> Result<(), Self::Error> { Ok(()) }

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
        self.flash.before_activate(&self.manifest, self.target)
            .map_err(TransactionError::Flash)?;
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

    // A NOR-like test fixture: erased bytes are 0xff, programming may only
    // clear bits (1 -> 0), and erase operates on 4 KiB sectors.
    const TEST_FLASH_SECTOR_SIZE: usize = 4096;

    struct Flash {
        slots: [Vec<u8>; 2],
        active: OtaSlot,
        erased: bool,
        activated: bool,
        writes_aligned: bool,
        pending_staged: bool,
    }
    impl Flash {
        fn new(capacity: usize) -> Self {
            Self {
                slots: [std::vec![0xff; capacity], std::vec![0xff; capacity]],
                active: OtaSlot::A,
                erased: false,
                activated: false,
                writes_aligned: true,
                pending_staged: false,
            }
        }
        fn index(slot: OtaSlot) -> usize { match slot { OtaSlot::A => 0, OtaSlot::B => 1 } }
    }
    impl OtaFlash for Flash {
        type Error = ();
        fn erase(&mut self, slot: OtaSlot, length: u32) -> Result<(), Self::Error> {
            let bytes = length as usize;
            let capacity = self.slots[Self::index(slot)].len();
            let rounded = bytes.checked_add(TEST_FLASH_SECTOR_SIZE - 1)
                .ok_or(())? / TEST_FLASH_SECTOR_SIZE * TEST_FLASH_SECTOR_SIZE;
            if rounded > capacity { return Err(()); }
            self.erased = true;
            self.slots[Self::index(slot)][..rounded].fill(0xff);
            Ok(())
        }
        fn write(&mut self, slot: OtaSlot, offset: u32, bytes: &[u8]) -> Result<(), Self::Error> {
            let aligned = offset % FLASH_WRITE_ALIGNMENT as u32 == 0
                && bytes.len() % FLASH_WRITE_ALIGNMENT == 0;
            self.writes_aligned &= aligned;
            if !aligned { return Err(()); }
            let start = offset as usize;
            let end = start.checked_add(bytes.len()).ok_or(())?;
            let destination = self.slots[Self::index(slot)].get_mut(start..end).ok_or(())?;
            if destination.iter().zip(bytes).any(|(old, new)| old & new != *new) {
                return Err(()); // NOR cannot change a programmed zero back to one.
            }
            for (old, new) in destination.iter_mut().zip(bytes) { *old &= *new; }
            Ok(())
        }
        fn read(&mut self, slot: OtaSlot, offset: u32, output: &mut [u8]) -> Result<(), Self::Error> {
            let start = offset as usize;
            let end = start.checked_add(output.len()).ok_or(())?;
            output.copy_from_slice(self.slots[Self::index(slot)].get(start..end).ok_or(())?);
            Ok(())
        }
        fn before_activate(&mut self, _: &UpdateManifest, _: OtaSlot) -> Result<(), Self::Error> {
            self.pending_staged = true;
            Ok(())
        }
        fn activate(&mut self, slot: OtaSlot) -> Result<(), Self::Error> {
            if !self.pending_staged { return Err(()); }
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
        let digest = crate::crypto::sha256(value);
        let mut out = [0; N];
        out[0] = 1;
        out[1..].copy_from_slice(&digest[..N - 1]);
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
            layout_id: id(b"lunar-esp32-idf-"),
            image_sha256: test_digest(bytes),
            key_id: [1; 8],
        };
        SignedUpdateManifest { manifest, signature: [0; 64] }
    }
    fn identity() -> DeviceIdentity {
        DeviceIdentity {
            product_id: id(b"moonlamp"),
            board_id: id(b"esp32-prototype"),
            layout_id: id(b"lunar-esp32-idf-"),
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
    fn ota_version_state_commits_floor_only_for_the_booted_candidate_slot() {
        let bytes = test_image();
        let metadata = signed(&bytes);
        let mut state = OtaVersionState::empty();
        state.stage(&metadata.manifest, OtaSlot::B).unwrap();
        assert_eq!(state.confirmed_firmware_version(), 0);
        assert!(state.pending().is_some());
        assert!(!state.confirm_pending(OtaSlot::A));
        assert_eq!(state.confirmed_firmware_version(), 0);
        assert!(state.pending().is_none());

        state.stage(&metadata.manifest, OtaSlot::B).unwrap();
        assert!(state.confirm_pending(OtaSlot::B));
        assert_eq!(state.confirmed_firmware_version(), 9);
        assert_eq!(state.confirmed_security_version(), 1);
        assert!(state.pending().is_none());
    }

    #[test]
    fn ota_version_state_rejects_duplicate_and_downgrade_candidates() {
        let bytes = test_image();
        let metadata = signed(&bytes);
        let mut state = OtaVersionState::empty();
        state.stage(&metadata.manifest, OtaSlot::B).unwrap();
        assert_eq!(
            state.stage(&metadata.manifest, OtaSlot::A),
            Err(OtaStateError::PendingAlreadyExists)
        );
        state.confirm_pending(OtaSlot::B);

        let mut older = metadata.manifest;
        older.firmware_version = 9;
        assert_eq!(state.stage(&older, OtaSlot::A), Err(OtaStateError::FirmwareVersionNotNewer));
        let mut rollback = metadata.manifest;
        rollback.firmware_version = 10;
        rollback.security_version = 0;
        assert_eq!(state.stage(&rollback, OtaSlot::A), Err(OtaStateError::SecurityVersionRollback));
    }

    #[test]
    fn ota_version_state_journal_round_trips_and_rejects_corruption() {
        let bytes = test_image();
        let metadata = signed(&bytes);
        let mut state = OtaVersionState::empty();
        state.stage(&metadata.manifest, OtaSlot::B).unwrap();
        let mut encoded = [0u8; OTA_STATE_RECORD_SIZE];
        encode_ota_version_state(17, &state, &mut encoded).unwrap();
        let (generation, decoded) = decode_ota_version_state(&encoded).unwrap();
        assert_eq!(generation, 17);
        assert_eq!(decoded, state);
        assert_eq!(decoded.pending().unwrap().image_size, bytes.len() as u32);
        encoded[20] ^= 1;
        assert!(decode_ota_version_state(&encoded).is_none());
    }

    #[test]
    fn schema_one_pending_record_is_read_but_cannot_be_digest_confirmed() {
        let mut legacy = [0u8; OTA_STATE_RECORD_SIZE];
        legacy[0..4].copy_from_slice(&OTA_STATE_MAGIC);
        legacy[4..6].copy_from_slice(&OTA_STATE_LEGACY_SCHEMA.to_le_bytes());
        legacy[8..12].copy_from_slice(&7u32.to_le_bytes());
        legacy[12..16].copy_from_slice(&6u32.to_le_bytes());
        legacy[16..20].copy_from_slice(&1u32.to_le_bytes());
        legacy[20..24].copy_from_slice(&8u32.to_le_bytes());
        legacy[24..28].copy_from_slice(&1u32.to_le_bytes());
        legacy[28] = 2;
        legacy[32..64].copy_from_slice(&[0x5a; 32]);
        let crc = ota_state_crc32(&legacy[..64]);
        legacy[64..68].copy_from_slice(&crc.to_le_bytes());
        let (generation, state) = decode_ota_version_state(&legacy).unwrap();
        assert_eq!(generation, 7);
        assert_eq!(state.pending().unwrap().image_size, 0);
        assert_eq!(state.pending().unwrap().target_slot, OtaSlot::B);
    }

    #[test]
    fn ota_journal_selection_fails_closed_without_a_valid_committed_slot() {
        let state = OtaVersionState::from_running_image(4, 1).unwrap();
        assert_eq!(
            select_newest_ota_state(
                OtaJournalSlotState::Valid(9, state),
                OtaJournalSlotState::Corrupt,
            ),
            Ok(Some((9, state, OtaJournalSlot::A))),
        );
        assert_eq!(
            select_newest_ota_state(
                OtaJournalSlotState::Erased,
                OtaJournalSlotState::Corrupt,
            ),
            Err(()),
        );
        assert_eq!(
            select_newest_ota_state(
                OtaJournalSlotState::Erased,
                OtaJournalSlotState::Erased,
            ),
            Ok(None),
        );
    }

    #[test]
    fn running_image_seeds_and_reconciles_the_confirmed_floor() {
        let mut state = OtaVersionState::from_running_image(10, 2).unwrap();
        assert_eq!(state.confirmed_firmware_version(), 10);
        assert_eq!(state.confirmed_security_version(), 2);
        assert_eq!(state.reconcile_running_image(11, 2), Ok(true));
        assert_eq!(state.confirmed_firmware_version(), 11);
        assert_eq!(state.reconcile_running_image(10, 1), Err(OtaStateError::InvalidRunningImage));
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
        assert!(flash.erased && flash.activated && flash.writes_aligned && flash.pending_staged);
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

    // Deterministic hardware fault injection. These adapters wrap the same
    // production OtaFlash contract used by the ESP32 platform implementation.
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    enum InjectedFlashFault { Erase, Write, Read, StagePending, Activate }

    struct FaultInjectingFlash {
        inner: Flash,
        fault: InjectedFlashFault,
    }

    // A reset is injected immediately after a persistent flash operation.
    // The wrapped Flash is the retained non-volatile state; dropping the
    // adapter and constructing a new one models a cold reboot.
    struct PowerCutFlash {
        inner: Flash,
        cut_after: usize,
        operations: usize,
    }

    impl PowerCutFlash {
        fn boundary(&mut self) -> Result<(), usize> {
            self.operations += 1;
            if self.operations == self.cut_after {
                return Err(self.cut_after);
            }
            Ok(())
        }
    }

    impl OtaFlash for PowerCutFlash {
        type Error = usize;

        fn erase(&mut self, slot: OtaSlot, length: u32) -> Result<(), Self::Error> {
            self.inner.erase(slot, length).map_err(|_| self.operations)?;
            self.boundary()
        }

        fn write(&mut self, slot: OtaSlot, offset: u32, bytes: &[u8]) -> Result<(), Self::Error> {
            self.inner.write(slot, offset, bytes).map_err(|_| self.operations)?;
            self.boundary()
        }

        fn read(&mut self, slot: OtaSlot, offset: u32, output: &mut [u8]) -> Result<(), Self::Error> {
            self.inner.read(slot, offset, output).map_err(|_| self.operations)?;
            self.boundary()
        }

        fn before_activate(&mut self, manifest: &UpdateManifest, slot: OtaSlot) -> Result<(), Self::Error> {
            self.inner.before_activate(manifest, slot).map_err(|_| self.operations)?;
            self.boundary()
        }

        fn activate(&mut self, slot: OtaSlot) -> Result<(), Self::Error> {
            self.inner.activate(slot).map_err(|_| self.operations)?;
            self.boundary()
        }
    }

    struct PowerCutValidator;
    impl InstalledImageValidator<PowerCutFlash> for PowerCutValidator {
        fn validate(&mut self, _: &mut PowerCutFlash, _: OtaSlot, _: &UpdateManifest) -> Result<(), ()> {
            Ok(())
        }
    }

    // Simulate power disappearing during a program operation: only a
    // prefix of the requested bytes reaches NOR before the adapter reports
    // failure. The prefix is deliberately write-aligned.
    struct TornWriteFlash {
        inner: Flash,
        programmed_prefix: usize,
    }
    impl OtaFlash for TornWriteFlash {
        type Error = usize;
        fn erase(&mut self, slot: OtaSlot, length: u32) -> Result<(), Self::Error> {
            self.inner.erase(slot, length).map_err(|_| 0)
        }
        fn write(&mut self, slot: OtaSlot, offset: u32, bytes: &[u8]) -> Result<(), Self::Error> {
            let prefix = core::cmp::min(self.programmed_prefix, bytes.len());
            if prefix > 0 {
                self.inner.write(slot, offset, &bytes[..prefix]).map_err(|_| 0usize)?;
            }
            Err(prefix)
        }
        fn read(&mut self, slot: OtaSlot, offset: u32, output: &mut [u8]) -> Result<(), Self::Error> {
            self.inner.read(slot, offset, output).map_err(|_| 0)
        }
        fn before_activate(&mut self, manifest: &UpdateManifest, slot: OtaSlot) -> Result<(), Self::Error> {
            self.inner.before_activate(manifest, slot).map_err(|_| 0)
        }
        fn activate(&mut self, slot: OtaSlot) -> Result<(), Self::Error> {
            self.inner.activate(slot).map_err(|_| 0)
        }
    }
    struct TornWriteValidator;
    impl InstalledImageValidator<TornWriteFlash> for TornWriteValidator {
        fn validate(&mut self, _: &mut TornWriteFlash, _: OtaSlot, _: &UpdateManifest) -> Result<(), ()> {
            Ok(())
        }
    }


    fn run_with_power_cut(cut_after: usize) ->
        (Result<(), TransactionError<(), usize>>, Flash, usize)
    {
        let bytes = test_image();
        let metadata = signed(&bytes);
        let mut source = Source { bytes, offset: 0 };
        let mut flash = PowerCutFlash {
            inner: Flash::new(4096),
            cut_after,
            operations: 0,
        };
        let mut validator = PowerCutValidator;
        let result = block_on(install(
            &mut source, &mut flash, &Auth(true), &Hashes, &mut validator,
            identity(), &metadata, OtaSlot::B, 4096,
        ));
        (result, flash.inner, flash.operations)
    }

    // Model the bootloader's unconfirmed-candidate rollback after a reset.
    // A pending record without an activated OTA slot is orphaned and cleared;
    // an activated but unhealthy candidate rolls back to the old slot.
    fn recover_unconfirmed_candidate(flash: &mut Flash) {
        if flash.pending_staged && flash.active != OtaSlot::A {
            flash.active = OtaSlot::A;
        }
        flash.pending_staged = false;
        flash.activated = false;
    }

    impl OtaFlash for FaultInjectingFlash {
        type Error = InjectedFlashFault;

        fn erase(&mut self, slot: OtaSlot, length: u32) -> Result<(), Self::Error> {
            if self.fault == InjectedFlashFault::Erase { return Err(self.fault); }
            self.inner.erase(slot, length).map_err(|_| InjectedFlashFault::Erase)
        }

        fn write(&mut self, slot: OtaSlot, offset: u32, bytes: &[u8]) -> Result<(), Self::Error> {
            if self.fault == InjectedFlashFault::Write { return Err(self.fault); }
            self.inner.write(slot, offset, bytes).map_err(|_| InjectedFlashFault::Write)
        }

        fn read(&mut self, slot: OtaSlot, offset: u32, output: &mut [u8]) -> Result<(), Self::Error> {
            if self.fault == InjectedFlashFault::Read { return Err(self.fault); }
            self.inner.read(slot, offset, output).map_err(|_| InjectedFlashFault::Read)
        }

        fn before_activate(&mut self, manifest: &UpdateManifest, slot: OtaSlot) -> Result<(), Self::Error> {
            if self.fault == InjectedFlashFault::StagePending { return Err(self.fault); }
            self.inner.before_activate(manifest, slot).map_err(|_| InjectedFlashFault::StagePending)
        }

        fn activate(&mut self, slot: OtaSlot) -> Result<(), Self::Error> {
            if self.fault == InjectedFlashFault::Activate { return Err(self.fault); }
            self.inner.activate(slot).map_err(|_| InjectedFlashFault::Activate)
        }
    }

    struct FaultValidator;
    impl InstalledImageValidator<FaultInjectingFlash> for FaultValidator {
        fn validate(&mut self, _: &mut FaultInjectingFlash, _: OtaSlot, _: &UpdateManifest) -> Result<(), ()> {
            Ok(())
        }
    }

    fn run_with_flash_fault(fault: InjectedFlashFault) ->
        Result<(), TransactionError<(), InjectedFlashFault>>
    {
        let bytes = test_image();
        let metadata = signed(&bytes);
        let mut source = Source { bytes, offset: 0 };
        let mut flash = FaultInjectingFlash {
            inner: Flash::new(4096),
            fault,
        };
        let mut validator = FaultValidator;
        block_on(install(
            &mut source, &mut flash, &Auth(true), &Hashes, &mut validator,
            identity(), &metadata, OtaSlot::B, 4096,
        ))
    }

    #[test]
    fn nor_flash_rejects_zero_to_one_programming_and_unaligned_writes() {
        let mut flash = Flash::new(TEST_FLASH_SECTOR_SIZE);
        assert!(flash.write(OtaSlot::B, 0, &[0x00; 16]).is_ok());
        assert!(flash.write(OtaSlot::B, 0, &[0xff; 16]).is_err());
        assert!(flash.write(OtaSlot::B, 1, &[0x00; 16]).is_err());
        assert_eq!(&flash.slots[1][..16], &[0x00; 16]);
        assert!(flash.erase(OtaSlot::B, 1).is_ok());
        assert_eq!(&flash.slots[1][..16], &[0xff; 16]);
    }

    #[test]
    fn interrupted_nor_program_leaves_partial_target_but_never_activates_it() {
        let bytes = test_image();
        let metadata = signed(&bytes);
        let mut source = Source { bytes: bytes.clone(), offset: 0 };
        let mut flash = TornWriteFlash {
            inner: Flash::new(4096),
            programmed_prefix: 512,
        };
        let mut validator = TornWriteValidator;
        let result = block_on(install(
            &mut source, &mut flash, &Auth(true), &Hashes, &mut validator,
            identity(), &metadata, OtaSlot::B, 4096,
        ));
        assert_eq!(result, Err(TransactionError::Flash(512)));
        assert_eq!(flash.inner.active, OtaSlot::A);
        assert!(!flash.inner.pending_staged);
        assert!(!flash.inner.activated);
        assert_eq!(&flash.inner.slots[1][..512], &bytes[..512]);
        assert!(flash.inner.slots[1][512..].iter().all(|byte| *byte == 0xff));
        assert!(flash.inner.slots[0].iter().all(|byte| *byte == 0xff));
    }

    #[test]
    fn ota_power_loss_at_every_flash_boundary_recovers_without_losing_factory_slot() {
        // First run without a cut to learn the exact number of persistent
        // boundaries in this transaction (erase, writes, readbacks, journal,
        // and boot selection). The test adapts if chunking changes.
        let (baseline, _, boundary_count) = run_with_power_cut(usize::MAX);
        assert_eq!(baseline, Ok(()));
        assert!(boundary_count >= 5);

        for cut_after in 1..=boundary_count {
            let (result, mut persisted, observed_boundaries) =
                run_with_power_cut(cut_after);
            assert_eq!(observed_boundaries, cut_after);
            assert_eq!(result, Err(TransactionError::Flash(cut_after)));

            // Until boot selection is the final persistent operation, the
            // currently selected slot must remain the original factory slot.
            if cut_after < boundary_count {
                assert_eq!(persisted.active, OtaSlot::A, "cut after boundary {cut_after}");
                assert!(!persisted.activated, "cut after boundary {cut_after}");
            } else {
                // A cut immediately after selection leaves an unconfirmed
                // candidate. The next boot must roll it back if unhealthy.
                assert_eq!(persisted.active, OtaSlot::B);
                assert!(persisted.pending_staged);
            }

            recover_unconfirmed_candidate(&mut persisted);
            assert_eq!(persisted.active, OtaSlot::A, "reboot recovery at boundary {cut_after}");
            assert!(!persisted.pending_staged, "orphan pending state at boundary {cut_after}");
        }
    }

    #[test]
    fn ota_fault_injection_erase_failure_never_stages_or_activates() {
        assert_eq!(
            run_with_flash_fault(InjectedFlashFault::Erase),
            Err(TransactionError::Flash(InjectedFlashFault::Erase)),
        );
    }

    #[test]
    fn ota_fault_injection_write_failure_never_activates_candidate() {
        assert_eq!(
            run_with_flash_fault(InjectedFlashFault::Write),
            Err(TransactionError::Flash(InjectedFlashFault::Write)),
        );
    }

    #[test]
    fn ota_fault_injection_readback_failure_never_activates_candidate() {
        assert_eq!(
            run_with_flash_fault(InjectedFlashFault::Read),
            Err(TransactionError::Flash(InjectedFlashFault::Read)),
        );
    }

    #[test]
    fn ota_fault_injection_pending_journal_failure_never_changes_boot_selection() {
        assert_eq!(
            run_with_flash_fault(InjectedFlashFault::StagePending),
            Err(TransactionError::Flash(InjectedFlashFault::StagePending)),
        );
    }

    #[test]
    fn ota_fault_injection_boot_selection_failure_is_reported_after_durable_pending_stage() {
        assert_eq!(
            run_with_flash_fault(InjectedFlashFault::Activate),
            Err(TransactionError::Flash(InjectedFlashFault::Activate)),
        );
    }

}
