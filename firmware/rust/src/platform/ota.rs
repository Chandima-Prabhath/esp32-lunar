//! ESP-IDF partition-backed OTA flash adapter.
//!
//! The platform adapter discovers the actually booted app partition and asks
//! the bootloader library for the next OTA slot. The portable installer knows
//! only the canonical single-image manifest and an abstract A/B flash trait.

use esp_bootloader_esp_idf::{
    ota_updater::OtaUpdater,
    partitions::{
        read_partition_table, AppPartitionSubType, AutoFlashRegion, PartitionType,
        PARTITION_TABLE_MAX_LEN,
    },
};
use crate::storage::{FlashConfigStore, SharedFlash};
use lunar_core::ota::{OtaFlash, OtaSlot};
use lunar_core::update::{SignedUpdateManifest, UpdateChannel, UpdateManifest};

#[cfg(feature = "chip-esp32")]
pub fn prototype_identity(
    current_version: u32,
    current_security_version: u32,
    channel: UpdateChannel,
    booted_slot: Option<OtaSlot>,
    runtime: crate::platform::board::RuntimeIdentity,
) -> Result<lunar_core::ota::DeviceIdentity, crate::platform::board::RuntimeIdentityError> {
    // The current engineering prototype has no qualified physical board-
    // revision reader. Development OTA may use revision 0 as an explicit
    // unknown-revision sentinel, but only for this exact prototype profile.
    // Stable/production OTA remains blocked until a real identity source exists.
    let hardware_revision = if crate::platform::board::HARDWARE_REVISION_VERIFIED {
        runtime.hardware_revision
            .ok_or(crate::platform::board::RuntimeIdentityError::HardwareRevisionUnavailable)?
    } else if crate::platform::board::PROFILE_ID == "esp32-prototype"
        && matches!(channel, UpdateChannel::Development)
    {
        0
    } else {
        return Err(crate::platform::board::RuntimeIdentityError::HardwareRevisionUnavailable);
    };
    let flash_bytes = u32::try_from(runtime.flash_bytes)
        .map_err(|_| crate::platform::board::RuntimeIdentityError::FlashCapacityNotRepresentable)?;
    const fn fixed<const N: usize>(source: &[u8]) -> [u8; N] {
        assert!(source.len() <= N, "board profile identifier exceeds OTA manifest field width");
        let mut output = [0u8; N];
        let mut index = 0;
        while index < source.len() && index < N {
            output[index] = source[index];
            index += 1;
        }
        output
    }
    Ok(lunar_core::ota::DeviceIdentity {
        product_id: fixed(crate::platform::board::PRODUCT_ID.as_bytes()),
        board_id: fixed(crate::platform::board::BOARD_ID.as_bytes()),
        layout_id: fixed(crate::platform::board::FLASH_LAYOUT_ID.as_bytes()),
        hardware_revision,
        mcu_family: crate::platform::board::MCU_FAMILY_ID,
        mcu_variant: runtime.variant_id,
        silicon_revision: runtime.silicon_revision,
        flash_bytes,
        bootloader_abi: crate::platform::board::BOOTLOADER_ABI,
        channel,
        current_version,
        current_security_version,
        active_slot: booted_slot,
    })
}

pub struct FlashOtaAdapter<'a> {
    flash: &'static SharedFlash,
    table_buffer: &'a mut [u8; PARTITION_TABLE_MAX_LEN],
    slot: OtaSlot,
    subtype: AppPartitionSubType,
    capacity: u32,
    booted_slot: Option<OtaSlot>,
}

impl<'a> FlashOtaAdapter<'a> {
    pub fn new(
        flash: &'static SharedFlash,
        table_buffer: &'a mut [u8; PARTITION_TABLE_MAX_LEN],
    ) -> Result<Self, ()> {
        let (booted_slot, subtype, capacity) = flash.lock(|flash| {
            let mut flash = flash.borrow_mut();
            let flash = &mut *flash;
            crate::storage::validate_runtime_partition_layout(flash, table_buffer).map_err(|_| { println!("OTA flash failure: runtime partition-layout validation"); () })?;
            let booted_slot = {
                let table = read_partition_table(flash, table_buffer).map_err(|_| { println!("OTA flash failure: reading partition table"); () })?;
                let booted = table.booted_partition().map_err(|_| { println!("OTA flash failure: identifying booted partition"); () })?.ok_or_else(|| { println!("OTA flash failure: booted partition unavailable"); () })?;
                match booted.partition_type() {
                    PartitionType::App(AppPartitionSubType::Factory) => None,
                    PartitionType::App(AppPartitionSubType::Ota0) => Some(OtaSlot::A),
                    PartitionType::App(AppPartitionSubType::Ota1) => Some(OtaSlot::B),
                    _ => { println!("OTA flash failure: unsupported booted app partition"); return Err(()); }
                }
            };
            let mut updater = OtaUpdater::new(flash, table_buffer).map_err(|_| { println!("OTA flash failure: initializing OTA updater"); () })?;
            let (region, subtype) = updater.next_partition().map_err(|_| { println!("OTA flash failure: selecting next OTA partition"); () })?;
            let capacity = region.capacity() as u32;
            drop(region);
            drop(updater);
            Ok((booted_slot, subtype, capacity))
        })?;
        let slot = match subtype {
            AppPartitionSubType::Ota0 => OtaSlot::A,
            AppPartitionSubType::Ota1 => OtaSlot::B,
            _ => { println!("OTA flash failure: updater selected a non-OTA target"); return Err(()); }
        };
        Ok(Self { flash, table_buffer, slot, subtype, capacity, booted_slot })
    }

    pub const fn target_slot(&self) -> OtaSlot { self.slot }
    pub const fn booted_slot(&self) -> Option<OtaSlot> { self.booted_slot }
    pub const fn slot_capacity(&self) -> u32 { self.capacity }

    fn with_region<R>(
        &mut self,
        operation: impl FnOnce(&mut AutoFlashRegion<'_, '_>) -> Result<R, ()>,
    ) -> Result<R, ()> {
        let flash = self.flash;
        let table_buffer = &mut *self.table_buffer;
        flash.lock(|flash| {
            let mut flash = flash.borrow_mut();
            let flash = &mut *flash;
            let entry = {
                let table = read_partition_table(flash, table_buffer).map_err(|_| { println!("OTA flash failure: rereading partition table"); () })?;
                table.find_partition(PartitionType::App(self.subtype))
                    .map_err(|_| { println!("OTA flash failure: searching target app partition"); () })?.ok_or_else(|| { println!("OTA flash failure: target app partition missing"); () })?
            };
            let mut region = entry.as_auto_flash_region(flash);
            operation(&mut region)
        })
    }
}

impl OtaFlash for FlashOtaAdapter<'_> {
    type Error = ();
    fn erase(&mut self, slot: OtaSlot, image_length: u32) -> Result<(), Self::Error> {
        if slot != self.slot { return Err(()); }
        let erase_length = image_length.checked_add(4095).ok_or(())? & !4095;
        if erase_length > self.capacity { return Err(()); }
        self.with_region(|region| region.erase(0, erase_length).map_err(|_| { println!("OTA flash failure: erasing inactive slot ({} bytes)", erase_length); () }))
    }
    fn write(&mut self, slot: OtaSlot, offset: u32, bytes: &[u8]) -> Result<(), Self::Error> {
        if slot != self.slot || offset % 16 != 0 || bytes.len() % 16 != 0 { return Err(()); }
        let end = offset.checked_add(bytes.len() as u32).ok_or(())?;
        if end > self.capacity { return Err(()); }
        self.with_region(|region| region.write(offset, bytes).map_err(|_| { println!("OTA flash failure: writing inactive slot at {:#x} ({} bytes)", offset, bytes.len()); () }))
    }
    fn read(&mut self, slot: OtaSlot, offset: u32, output: &mut [u8]) -> Result<(), Self::Error> {
        if slot != self.slot { return Err(()); }
        let end = offset.checked_add(output.len() as u32).ok_or(())?;
        if end > self.capacity { return Err(()); }
        self.with_region(|region| region.read(offset, output).map_err(|_| { println!("OTA flash failure: reading inactive slot at {:#x} ({} bytes)", offset, output.len()); () }))
    }
    fn before_activate(
        &mut self,
        manifest: &UpdateManifest,
        slot: OtaSlot,
    ) -> Result<(), Self::Error> {
        if slot != self.slot { return Err(()); }
        FlashConfigStore::new(self.flash, self.table_buffer)
            .map_err(|_| { println!("OTA flash failure: opening persistent config store before activation"); () })?
            .stage_pending_ota(manifest, slot)
            .map_err(|_| { println!("OTA flash failure: persisting pending OTA candidate"); () })
    }

    fn activate(&mut self, slot: OtaSlot) -> Result<(), Self::Error> {
        if slot != self.slot { return Err(()); }
        let flash = self.flash;
        let table_buffer = &mut *self.table_buffer;
        flash.lock(|flash| {
            let mut flash = flash.borrow_mut();
            let flash = &mut *flash;
            let mut updater = OtaUpdater::new(flash, table_buffer).map_err(|_| { println!("OTA flash failure: initializing updater for activation"); () })?;
            let (region, next_subtype) = updater.next_partition().map_err(|_| { println!("OTA flash failure: reselecting target before activation"); () })?;
            drop(region);
            if next_subtype != self.subtype { println!("OTA flash failure: OTA target changed between write and activation"); return Err(()); }
            updater.activate_next_partition().map_err(|_| { println!("OTA flash failure: bootloader rejected OTA partition activation"); () })
        })
    }
}

struct FirmwareSha256;
impl lunar_core::ota::Sha256Engine for FirmwareSha256 {
    type State = lunar_core::crypto::Sha256State;
    fn start(&self) -> Self::State { Self::State::new() }
    fn update(&self, state: &mut Self::State, bytes: &[u8]) { state.update(bytes); }
    fn finish(&self, state: Self::State) -> [u8; 32] { state.finalize() }
}

struct FlashImageReader<'a, F> { flash: &'a mut F, slot: OtaSlot }
impl<F: OtaFlash> lunar_core::ota::esp_image::ImageReader for FlashImageReader<'_, F> {
    type Error = F::Error;
    fn read_exact_at(&mut self, offset: u32, output: &mut [u8]) -> Result<(), Self::Error> {
        self.flash.read(self.slot, offset, output)
    }
}

struct EspImageValidator { chip_id: u16, silicon_revision: u16 }
impl<F: OtaFlash> lunar_core::ota::InstalledImageValidator<F> for EspImageValidator {
    fn validate(&mut self, flash: &mut F, slot: OtaSlot, manifest: &UpdateManifest) -> Result<(), ()> {
        let mut reader = FlashImageReader { flash, slot };
        lunar_core::ota::esp_image::validate(
            &mut reader, &FirmwareSha256, manifest.image_size,
            self.chip_id, self.silicon_revision,
        ).map(|_| ()).map_err(|_| ())
    }
}

#[cfg(feature = "chip-esp32")]
pub async fn install_signed_update<S: lunar_core::ota::ImageSource>(
    source: &mut S,
    flash: &'static SharedFlash,
    table_buffer: &mut [u8; PARTITION_TABLE_MAX_LEN],
    metadata: &SignedUpdateManifest,
    current_version: u32,
    current_security_version: u32,
    channel: UpdateChannel,
) -> Result<(), lunar_core::ota::TransactionError<S::Error, ()>> {
    use lunar_core::ota::crypto::Ed25519ReleaseAuthenticator;
    use lunar_core::ota::install as install_transaction;
    let mut adapter = FlashOtaAdapter::new(flash, table_buffer)
        .map_err(lunar_core::ota::TransactionError::Flash)?;
    let target = adapter.target_slot();
    let capacity = adapter.slot_capacity();
    let (flash_bytes, flash_jedec_id) = flash.lock(|flash| {
        let flash = flash.borrow();
        (flash.capacity(), flash.chip_info().chip_id)
    });
    let runtime = crate::platform::board::verify_runtime_identity(flash_bytes, flash_jedec_id)
        .map_err(|_| lunar_core::ota::TransactionError::Flash(()))?;
    let identity = prototype_identity(
        current_version, current_security_version, channel, adapter.booted_slot(), runtime,
    ).map_err(|_| lunar_core::ota::TransactionError::Flash(()))?;
    let mut validator = EspImageValidator {
        chip_id: crate::platform::board::ESP_IMAGE_CHIP_ID,
        silicon_revision: runtime.silicon_revision,
    };
    install_transaction(
        source, &mut adapter, &Ed25519ReleaseAuthenticator, &FirmwareSha256,
        &mut validator, identity, metadata, target, capacity,
    ).await
}

/// Network update entry point. It reads the persistent version/security floor
/// and remains unscheduled until the surrounding product policy enables it.
#[cfg(feature = "chip-esp32")]
pub async fn check_and_install(
    stack: embassy_net::Stack<'static>,
    flash: &'static SharedFlash,
    table_buffer: &mut [u8; PARTITION_TABLE_MAX_LEN],
    channel: UpdateChannel,
) -> Result<(), super::ota_transport::OtaTransportError> {
    use lunar_core::ota::{preflight, OtaTransaction};
    use lunar_core::ota::crypto::Ed25519ReleaseAuthenticator;

    let mut state_store = FlashConfigStore::new(flash, table_buffer)
        .map_err(|_| super::ota_transport::OtaTransportError::FlashFailure)?;
    let running_version = crate::ESP_APP_DESC.version().parse::<u32>()
        .map_err(|_| super::ota_transport::OtaTransportError::PersistentStateFailure)?;
    let running_security_version = crate::ESP_APP_DESC.secure_version();
    let mut version_state = state_store.load_ota_version_state()
        .map_err(|_| super::ota_transport::OtaTransportError::PersistentStateFailure)?;
    let version_state = match version_state.as_mut() {
        Some(state) => {
            if state.pending().is_some() {
                return Err(super::ota_transport::OtaTransportError::PendingCandidate);
            }
            let changed = state.reconcile_running_image(running_version, running_security_version)
                .map_err(|_| super::ota_transport::OtaTransportError::PersistentStateFailure)?;
            if changed {
                state_store.save_ota_version_state(state)
                    .map_err(|_| super::ota_transport::OtaTransportError::PersistentStateFailure)?;
            }
            *state
        }
        None => {
            let seeded = lunar_core::ota::OtaVersionState::from_running_image(
                running_version, running_security_version,
            ).map_err(|_| super::ota_transport::OtaTransportError::PersistentStateFailure)?;
            state_store.seed_ota_version_state(&seeded)
                .map_err(|_| super::ota_transport::OtaTransportError::PersistentStateFailure)?;
            seeded
        }
    };
    let runtime = crate::platform::board::verify_runtime_identity(
        state_store.flash_capacity(),
        state_store.flash_jedec_id(),
    ).map_err(|_| super::ota_transport::OtaTransportError::HardwareIdentityMismatch)?;
    drop(state_store);
    let mut adapter = FlashOtaAdapter::new(flash, table_buffer)
        .map_err(|_| super::ota_transport::OtaTransportError::FlashFailure)?;
    let identity = prototype_identity(
        version_state.confirmed_firmware_version(),
        version_state.confirmed_security_version(),
        channel,
        adapter.booted_slot(),
        runtime,
    ).map_err(|_| super::ota_transport::OtaTransportError::HardwareRevisionUnavailable)?;
    // Fail closed on unknown physical board revision before any network request.
    let signed = super::ota_transport::fetch_manifest(stack, channel).await?;
    let prepared = preflight(
        &Ed25519ReleaseAuthenticator, identity, &signed,
        adapter.target_slot(), adapter.slot_capacity(),
    ).map_err(super::ota_transport::OtaTransportError::Install)?;

    let hashes = FirmwareSha256;
    let mut validator = EspImageValidator {
        chip_id: crate::platform::board::ESP_IMAGE_CHIP_ID,
        silicon_revision: identity.silicon_revision,
    };
    let transaction = OtaTransaction::new(&mut adapter, &hashes, &mut validator, &prepared);
    super::ota_transport::stream_image(stack, channel, &prepared, transaction).await
}
