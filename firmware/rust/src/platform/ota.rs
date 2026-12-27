//! ESP-IDF partition-backed OTA flash adapter.
//!
//! All operations are bounded to the inactive OTA partition selected by
//! esp-bootloader-esp-idf. AutoFlashRegion preserves flash-encryption behavior
//! and prevents writes to the currently running application.

use esp_bootloader_esp_idf::{
    ota_updater::OtaUpdater,
    partitions::{
        read_partition_table, AppPartitionSubType, AutoFlashRegion, PartitionType,
        PARTITION_TABLE_MAX_LEN,
    },
};
use crate::storage::SharedFlash;
use lunar_core::ota::{OtaFlash, OtaSlot};


/// Build the immutable identity for the hardware-confirmed classic ESP32
/// prototype. The running slot is supplied from the actual booted partition,
/// not inferred from the OTA-data selection record.
#[cfg(feature = "chip-esp32")]
pub fn prototype_identity(
    current_version: u32,
    channel: lunar_core::ota::protocol::Channel,
    booted_slot: Option<OtaSlot>,
) -> lunar_core::ota::DeviceIdentity {
    const fn fixed<const N: usize>(source: &[u8]) -> [u8; N] {
        let mut output = [0u8; N];
        let mut index = 0;
        while index < source.len() && index < N {
            output[index] = source[index];
            index += 1;
        }
        output
    }

    lunar_core::ota::DeviceIdentity {
        product_id: fixed(crate::platform::board::PRODUCT_ID.as_bytes()),
        board_id: fixed(crate::platform::board::BOARD_ID.as_bytes()),
        flash_layout_id: fixed(crate::platform::board::FLASH_LAYOUT_ID.as_bytes()),
        hardware_revision: crate::platform::board::HARDWARE_REVISION_MIN,
        mcu_family: crate::platform::board::MCU_FAMILY_ID,
        mcu_variant: crate::platform::board::MCU_VARIANT_ID,
        mcu_revision: crate::platform::board::MCU_REVISION_MIN,
        flash_bytes: crate::platform::board::FLASH_BYTES,
        bootloader_abi: crate::platform::board::BOOTLOADER_ABI,
        channel,
        current_version,
        active_slot: booted_slot,
    }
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
    /// Select the next safe OTA slot using the bootloader crate's own
    /// selection logic. The returned booted_slot is None when factory runs.
    pub fn new(
        flash: &'static SharedFlash,
        table_buffer: &'a mut [u8; PARTITION_TABLE_MAX_LEN],
    ) -> Result<Self, ()> {
        let (booted_slot, subtype, capacity) = flash.lock(|flash| {
            let mut flash = flash.borrow_mut();
            let flash = &mut *flash;
            let booted_slot = {
                let table = read_partition_table(flash, table_buffer).map_err(|_| ())?;
                let booted = table.booted_partition().map_err(|_| ())?.ok_or(())?;
                match booted.partition_type() {
                    PartitionType::App(AppPartitionSubType::Factory) => None,
                    PartitionType::App(AppPartitionSubType::Ota0) => Some(OtaSlot::A),
                    PartitionType::App(AppPartitionSubType::Ota1) => Some(OtaSlot::B),
                    _ => return Err(()),
                }
            };

            let mut updater = OtaUpdater::new(flash, table_buffer).map_err(|_| ())?;
            let (region, subtype) = updater.next_partition().map_err(|_| ())?;
            let capacity = region.capacity() as u32;
            drop(region);
            drop(updater);
            Ok((booted_slot, subtype, capacity))
        })?;

        let slot = match subtype {
            AppPartitionSubType::Ota0 => OtaSlot::A,
            AppPartitionSubType::Ota1 => OtaSlot::B,
            _ => return Err(()),
        };

        Ok(Self {
            flash,
            table_buffer,
            slot,
            subtype,
            capacity,
            booted_slot,
        })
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
                let table = read_partition_table(flash, table_buffer).map_err(|_| ())?;
                table.find_partition(PartitionType::App(self.subtype))
                    .map_err(|_| ())?
                    .ok_or(())?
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
        self.with_region(|region| region.erase(0, erase_length).map_err(|_| ()))
    }

    fn write(&mut self, slot: OtaSlot, offset: u32, bytes: &[u8]) -> Result<(), Self::Error> {
        if slot != self.slot || offset % 16 != 0 || bytes.len() % 16 != 0 {
            return Err(());
        }
        let end = offset.checked_add(bytes.len() as u32).ok_or(())?;
        if end > self.capacity { return Err(()); }
        self.with_region(|region| region.write(offset, bytes).map_err(|_| ()))
    }

    fn read(&mut self, slot: OtaSlot, offset: u32, output: &mut [u8]) -> Result<(), Self::Error> {
        if slot != self.slot { return Err(()); }
        let end = offset.checked_add(output.len() as u32).ok_or(())?;
        if end > self.capacity { return Err(()); }
        self.with_region(|region| region.read(offset, output).map_err(|_| ()))
    }

    fn activate(&mut self, slot: OtaSlot) -> Result<(), Self::Error> {
        if slot != self.slot { return Err(()); }
        let flash = self.flash;
        let table_buffer = &mut *self.table_buffer;
        flash.lock(|flash| {
            let mut flash = flash.borrow_mut();
            let flash = &mut *flash;
            let mut updater = OtaUpdater::new(flash, table_buffer).map_err(|_| ())?;
            let (region, next_subtype) = updater.next_partition().map_err(|_| ())?;
            drop(region);
            if next_subtype != self.subtype { return Err(()); }
            updater.activate_next_partition().map_err(|_| ())
        })
    }
}


/// SHA-256 engine used by the portable installer on the ESP32 platform.
struct FirmwareSha256;

impl lunar_core::ota::Sha256Engine for FirmwareSha256 {
    type State = lunar_core::ota::crypto::Sha256State;

    fn start(&self) -> Self::State { Self::State::new() }
    fn update(&self, state: &mut Self::State, bytes: &[u8]) { state.update(bytes); }
    fn finish(&self, state: Self::State) -> [u8; 32] { state.finalize() }
}

/// Read-only view of the selected inactive partition for ESP image validation.
struct FlashImageReader<'a, F> {
    flash: &'a mut F,
    slot: OtaSlot,
}

impl<F: OtaFlash> lunar_core::ota::esp_image::ImageReader for FlashImageReader<'_, F> {
    type Error = F::Error;

    fn read_exact_at(&mut self, offset: u32, output: &mut [u8]) -> Result<(), Self::Error> {
        self.flash.read(self.slot, offset, output)
    }
}

/// Validates the actual bytes programmed into the inactive partition.
struct EspImageValidator {
    chip_id: u16,
    silicon_revision: u16,
}

impl<F: OtaFlash> lunar_core::ota::InstalledImageValidator<F> for EspImageValidator {
    fn validate(
        &mut self,
        flash: &mut F,
        slot: OtaSlot,
        descriptor: &lunar_core::ota::protocol::ReleaseDescriptor,
    ) -> Result<(), ()> {
        let mut reader = FlashImageReader { flash, slot };
        lunar_core::ota::esp_image::validate(
            &mut reader,
            &FirmwareSha256,
            descriptor.image_size[slot.image_index()],
            self.chip_id,
            self.silicon_revision,
        ).map(|_| ()).map_err(|_| ())
    }
}

/// Run the complete signed OTA v2 flash transaction on the confirmed
/// classic ESP32 prototype. The source must enforce the signed image length.
#[cfg(feature = "chip-esp32")]
pub async fn install_signed_update<S: lunar_core::ota::ImageSource>(
    source: &mut S,
    flash: &'static SharedFlash,
    table_buffer: &mut [u8; PARTITION_TABLE_MAX_LEN],
    metadata: &lunar_core::ota::protocol::SignedMetadata,
    current_version: u32,
    channel: lunar_core::ota::protocol::Channel,
) -> Result<(), lunar_core::ota::TransactionError<S::Error, ()>> {
    use lunar_core::ota::crypto::Ed25519ReleaseAuthenticator;
    use lunar_core::ota::install as install_transaction;

    let mut adapter = FlashOtaAdapter::new(flash, table_buffer)
        .map_err(lunar_core::ota::TransactionError::Flash)?;
    let target = adapter.target_slot();
    let capacity = adapter.slot_capacity();
    let identity = prototype_identity(current_version, channel, adapter.booted_slot());
    let mut validator = EspImageValidator {
        // ESP-IDF image chip ID zero identifies the classic ESP32.
        chip_id: crate::platform::board::ESP_IMAGE_CHIP_ID,
        silicon_revision: identity.mcu_revision,
    };

    install_transaction(
        source, &mut adapter, &Ed25519ReleaseAuthenticator, &FirmwareSha256,
        &mut validator, identity, metadata, target, capacity,
    ).await
}
