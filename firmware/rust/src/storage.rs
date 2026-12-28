//! Shared ESP flash adapter for configuration persistence and OTA.
use core::{cell::RefCell, future::Future, sync::atomic::{AtomicBool, AtomicU32, Ordering}, task::{Context, Poll, Waker}};
use embassy_sync::blocking_mutex::{raw::CriticalSectionRawMutex, Mutex};
use esp_hal::{Blocking, flash::Flash};
use esp_bootloader_esp_idf::{
    ota::{Ota, OtaImageState},
    partitions::{read_partition_table, AppPartitionSubType, DataPartitionSubType, PartitionType, PARTITION_TABLE_MAX_LEN},
};
use static_cell::StaticCell;
use embedded_storage_async::nor_flash::{ErrorType, MultiwriteNorFlash, NorFlash, NorFlashErrorKind, ReadNorFlash};
use lunar_storage::{SettingsMap, SETTINGS_MAP_BYTES};
use lunar_core::{
    ConfigStore, DeviceConfig, CONFIG_RECORD_SIZE, CONFIG_JOURNAL_PAYLOAD_SIZE,
    CONFIG_JOURNAL_SLOT_SIZE, decode_config, decode_journal_slot, sequence_is_newer,
};
use lunar_core::ota::{
    decode_ota_version_state, encode_ota_version_state, select_newest_ota_state,
    OtaJournalSlot, OtaJournalSlotState, OtaSlot, OtaVersionState, OTA_STATE_RECORD_SIZE,
};
use lunar_core::crypto::Sha256State;
use lunar_core::update::UpdateManifest;

pub use lunar_core::DeviceConfig as Settings;

/// A single short-held lock serializes configuration and OTA flash operations.
pub type SharedFlash = Mutex<CriticalSectionRawMutex, RefCell<Flash<'static, Blocking>>>;

/// Start of the dedicated lunar_cfg data partition in the selected board map.
pub const CONFIG_OFFSET: u32 = crate::platform::board::CONFIG_PARTITION_OFFSET;
const CONFIG_PARTITION_SIZE: u32 = crate::platform::board::CONFIG_PARTITION_SIZE;
const CONFIG_SLOT_SIZE: u32 = CONFIG_JOURNAL_SLOT_SIZE as u32;
const CONFIG_SLOT_A: u32 = CONFIG_OFFSET;
const CONFIG_SLOT_B: u32 = CONFIG_OFFSET + CONFIG_SLOT_SIZE;
// The first two sectors belong to the settings journal. The next two are an
// independent OTA version-state journal and are never erased by settings saves.
const OTA_STATE_SLOT_A: u32 = CONFIG_OFFSET + CONFIG_SLOT_SIZE * 2;
const OTA_STATE_SLOT_B: u32 = CONFIG_OFFSET + CONFIG_SLOT_SIZE * 3;
const OTA_STATE_SLOT_SIZE: u32 = CONFIG_SLOT_SIZE;
const OTA_STATE_PAYLOAD_WORDS: usize = OTA_STATE_RECORD_SIZE / 4;
const OTA_STATE_COMMIT_WORD: usize = OTA_STATE_PAYLOAD_WORDS;
const OTA_STATE_LEGACY_COMMIT_WORD: usize = OTA_STATE_COMMIT_WORD - 1;
const OTA_STATE_COMMIT_MARKER: u32 = 0x4f54_4143;
const LEGACY_CONFIG_OFFSET: u32 = crate::platform::board::LEGACY_CONFIG_OFFSET;
const JOURNAL_PAYLOAD_WORDS: usize = CONFIG_JOURNAL_PAYLOAD_SIZE / 4;
const JOURNAL_COMMIT_WORD: usize = JOURNAL_PAYLOAD_WORDS;
const SETTINGS_MAP_OFFSET: u32 = CONFIG_OFFSET + CONFIG_SLOT_SIZE * 4;

static PARTITION_TABLE_BUFFER: StaticCell<[u8; PARTITION_TABLE_MAX_LEN]> = StaticCell::new();
static OTA_PARTITION_TABLE_BUFFER: StaticCell<[u8; PARTITION_TABLE_MAX_LEN]> = StaticCell::new();
static PROVISIONING_PARTITION_TABLE_BUFFER: StaticCell<[u8; PARTITION_TABLE_MAX_LEN]> = StaticCell::new();

/// Claim the one shared partition-table scratch buffer during startup.
pub fn partition_table_buffer() -> &'static mut [u8; PARTITION_TABLE_MAX_LEN] {
    PARTITION_TABLE_BUFFER.init([0u8; PARTITION_TABLE_MAX_LEN])
}

/// Claim an independent partition-table scratch buffer for the OTA task.
pub fn ota_partition_table_buffer() -> &'static mut [u8; PARTITION_TABLE_MAX_LEN] {
    OTA_PARTITION_TABLE_BUFFER.init([0u8; PARTITION_TABLE_MAX_LEN])
}

/// Claim a separate partition-table scratch buffer for Wi-Fi credential persistence.
pub fn provisioning_partition_table_buffer() -> &'static mut [u8; PARTITION_TABLE_MAX_LEN] {
    PROVISIONING_PARTITION_TABLE_BUFFER.init([0u8; PARTITION_TABLE_MAX_LEN])
}

/// Validate the actual partition table against the generated canonical profile
/// before any fixed-offset settings or OTA journal access.
pub(crate) fn validate_runtime_partition_layout(
    flash: &mut Flash<'static, Blocking>,
    buffer: &mut [u8; PARTITION_TABLE_MAX_LEN],
) -> Result<(), ()> {
    if flash.capacity() != crate::platform::board::FLASH_BYTES as usize {
        return Err(());
    }
    let table = read_partition_table(flash, buffer).map_err(|_| ())?;
    if table.is_empty() || table.len() != crate::platform::board::EXPECTED_PARTITIONS.len() {
        return Err(());
    }

    for (index, entry) in table.iter().enumerate() {
        let raw_label = entry.label();
        let label_len = raw_label.iter().position(|byte| *byte == 0).unwrap_or(raw_label.len());
        let label = &raw_label[..label_len];
        let expected = crate::platform::board::EXPECTED_PARTITIONS.iter()
            .find(|partition| partition.label.as_bytes() == label)
            .ok_or(())?;
        if entry.raw_type() != expected.raw_type
            || entry.raw_subtype() != expected.raw_subtype
            || entry.offset() != expected.offset
            || entry.len() != expected.size
            || entry.is_empty()
        {
            return Err(());
        }

        let end = entry.offset().checked_add(entry.len()).ok_or(())?;
        if end as usize > flash.capacity()
            || entry.offset() % 0x1000 != 0
            || entry.len() % 0x1000 != 0
        {
            return Err(());
        }
        if entry.raw_type() == 0
            && (entry.offset() % 0x10000 != 0 || entry.len() % 0x10000 != 0)
        {
            return Err(());
        }
        for previous in table.iter().take(index) {
            let previous_end = previous.offset().checked_add(previous.len()).ok_or(())?;
            if entry.offset() < previous_end && previous.offset() < end {
                return Err(());
            }
        }
    }

    for expected in crate::platform::board::EXPECTED_PARTITIONS {
        let mut matches = 0usize;
        for entry in table.iter() {
            let raw_label = entry.label();
            let label_len = raw_label.iter().position(|byte| *byte == 0).unwrap_or(raw_label.len());
            if &raw_label[..label_len] == expected.label.as_bytes() {
                matches += 1;
            }
        }
        if matches != 1 {
            return Err(());
        }
    }
    Ok(())
}


const _: () = assert!(CONFIG_OFFSET % CONFIG_SLOT_SIZE == 0);
const _: () = assert!(CONFIG_SLOT_SIZE * 4 + SETTINGS_MAP_BYTES <= CONFIG_PARTITION_SIZE);
const _: () = assert!(OTA_STATE_RECORD_SIZE % 4 == 0);
const _: () = assert!(OTA_STATE_RECORD_SIZE + 4 <= OTA_STATE_SLOT_SIZE as usize);
const _: () = assert!(CONFIG_JOURNAL_PAYLOAD_SIZE % 4 == 0);
const _: () = assert!(CONFIG_JOURNAL_PAYLOAD_SIZE + 4 <= CONFIG_SLOT_SIZE as usize);

static SETTINGS_MAP_BUSY: AtomicBool = AtomicBool::new(false);
static MAX_SETTINGS_SAVE_MS: AtomicU32 = AtomicU32::new(0);

struct SettingsMapAccessGuard;

impl SettingsMapAccessGuard {
    fn acquire() -> Result<Self, ()> {
        SETTINGS_MAP_BUSY.compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .map(|_| Self)
            .map_err(|_| ())
    }
}

impl Drop for SettingsMapAccessGuard {
    fn drop(&mut self) {
        SETTINGS_MAP_BUSY.store(false, Ordering::Release);
    }
}

pub struct FlashConfigStore<'a> {
    flash: &'static SharedFlash,
    table_buffer: &'a mut [u8; PARTITION_TABLE_MAX_LEN],
    settings_map: SettingsMap<FlashRegion>,
    settings_map_faulted: bool,
}

struct FlashConfigStoreInner<'a> {
    flash: &'a mut Flash<'static, Blocking>,
}

/// A bounded view of the settings-map sectors. All offsets exposed to the
/// storage engine are relative to this region, never absolute flash offsets.
struct FlashRegion {
    flash: &'static SharedFlash,
    base: u32,
    length: u32,
}

impl FlashRegion {
    fn new(flash: &'static SharedFlash, base: u32, length: u32) -> Result<Self, ()> {
        let capacity = flash.lock(|flash| flash.borrow().capacity());
        let end = base.checked_add(length).ok_or(())?;
        if base % 4096 != 0 || length == 0 || length % 4096 != 0 || end as usize > capacity {
            return Err(());
        }
        Ok(Self { flash, base, length })
    }

    fn absolute_offset(
        &self,
        offset: u32,
        length: usize,
        alignment: u32,
    ) -> Result<u32, NorFlashErrorKind> {
        if offset % alignment != 0 || length % alignment as usize != 0 {
            return Err(NorFlashErrorKind::NotAligned);
        }
        let length = u32::try_from(length).map_err(|_| NorFlashErrorKind::OutOfBounds)?;
        let end = offset.checked_add(length).ok_or(NorFlashErrorKind::OutOfBounds)?;
        if end > self.length {
            return Err(NorFlashErrorKind::OutOfBounds);
        }
        self.base.checked_add(offset).ok_or(NorFlashErrorKind::OutOfBounds)
    }
}

impl ErrorType for FlashRegion {
    type Error = NorFlashErrorKind;
}

impl ReadNorFlash for FlashRegion {
    const READ_SIZE: usize = 4;

    async fn read(&mut self, offset: u32, bytes: &mut [u8]) -> Result<(), Self::Error> {
        let absolute = self.absolute_offset(offset, bytes.len(), Self::READ_SIZE as u32)?;
        self.flash.lock(|flash| {
            let mut flash = flash.borrow_mut();
            let mut cursor = absolute;
            let mut words = [0u32; 64];
            for chunk in bytes.chunks_mut(256) {
                let count = chunk.len() / 4;
                flash.read(cursor, &mut words[..count]).map_err(|_| NorFlashErrorKind::Other)?;
                for (word, output) in words[..count].iter().zip(chunk.chunks_exact_mut(4)) {
                    output.copy_from_slice(&word.to_le_bytes());
                }
                cursor += chunk.len() as u32;
            }
            Ok(())
        })
    }

    fn capacity(&self) -> usize {
        self.length as usize
    }
}

impl NorFlash for FlashRegion {
    const WRITE_SIZE: usize = 4;
    const ERASE_SIZE: usize = 4096;

    async fn erase(&mut self, from: u32, to: u32) -> Result<(), Self::Error> {
        if from > to {
            return Err(NorFlashErrorKind::OutOfBounds);
        }
        let absolute_from = self.absolute_offset(
            from,
            (to - from) as usize,
            Self::ERASE_SIZE as u32,
        )?;
        let absolute_to = absolute_from.checked_add(to - from)
            .ok_or(NorFlashErrorKind::OutOfBounds)?;
        self.flash.lock(|flash| {
            let mut flash = flash.borrow_mut();
            // SAFETY: FlashRegion bounds the operation to the validated,
            // dedicated settings-map data sectors; no executable mapping lives here.
            unsafe { flash.erase(absolute_from, absolute_to) }
                .map_err(|_| NorFlashErrorKind::Other)
        })
    }

    async fn write(&mut self, offset: u32, bytes: &[u8]) -> Result<(), Self::Error> {
        let absolute = self.absolute_offset(offset, bytes.len(), Self::WRITE_SIZE as u32)?;
        self.flash.lock(|flash| {
            let mut flash = flash.borrow_mut();
            let mut cursor = absolute;
            let mut words = [0u32; 64];
            for chunk in bytes.chunks(256) {
                let count = chunk.len() / 4;
                for (index, input) in chunk.chunks_exact(4).enumerate() {
                    words[index] = u32::from_le_bytes([input[0], input[1], input[2], input[3]]);
                }
                // SAFETY: FlashRegion bounds the operation to the validated,
                // dedicated settings-map data sectors; the source is aligned RAM.
                unsafe { flash.write(cursor, &words[..count]) }
                    .map_err(|_| NorFlashErrorKind::Other)?;
                cursor += chunk.len() as u32;
            }
            Ok(())
        })
    }
}

impl MultiwriteNorFlash for FlashRegion {}

fn block_on_storage<F: Future>(future: F) -> F::Output {
    let waker = Waker::noop();
    let mut context = Context::from_waker(waker);
    let mut future = core::pin::pin!(future);
    loop {
        match future.as_mut().poll(&mut context) {
            Poll::Ready(value) => return value,
            // FlashRegion's async methods are deliberately immediate wrappers
            // around blocking flash operations. The storage future must run to
            // completion; dropping it between flash operations is prohibited.
            Poll::Pending => core::hint::spin_loop(),
        }
    }
}

impl<'a> FlashConfigStore<'a> {
    pub fn new(
        flash: &'static SharedFlash,
        table_buffer: &'a mut [u8; PARTITION_TABLE_MAX_LEN],
    ) -> Result<Self, ()> {
        let region = FlashRegion::new(flash, SETTINGS_MAP_OFFSET, SETTINGS_MAP_BYTES)?;
        let settings_map = SettingsMap::new(region).map_err(|_| ())?;
        Ok(Self { flash, table_buffer, settings_map, settings_map_faulted: false })
    }

    /// Validate physical partition ownership before fixed-offset flash access.
    pub fn validate_partition_layout(&mut self) -> Result<(), ()> {
        let shared_flash = self.flash;
        let buffer = &mut *self.table_buffer;
        shared_flash.lock(|flash| {
            let mut flash = flash.borrow_mut();
            validate_runtime_partition_layout(&mut *flash, buffer)
        })
    }

    /// JEDEC-decoded physical flash capacity in bytes.
    pub fn flash_capacity(&self) -> usize {
        self.flash.lock(|flash| flash.borrow().capacity())
    }

    /// Full JEDEC ID, including manufacturer ID in bits 23:16.
    pub fn flash_jedec_id(&self) -> u32 {
        self.flash.lock(|flash| flash.borrow().chip_info().chip_id)
    }

    fn read_legacy_backup(&mut self) -> Result<Option<DeviceConfig>, ()> {
        let shared_flash = self.flash;
        let buffer = &mut *self.table_buffer;
        shared_flash.lock(|flash| {
            let mut flash = flash.borrow_mut();
            validate_runtime_partition_layout(&mut *flash, buffer)?;
            FlashConfigStoreInner { flash: &mut *flash }.load_legacy_read_only()
        })
    }

    /// Load the persistent firmware/security floor. An erased journal starts
    /// at version zero; a partially written slot is ignored.
    pub fn load_ota_version_state(&mut self) -> Result<Option<OtaVersionState>, ()> {
        let shared_flash = self.flash;
        let buffer = &mut *self.table_buffer;
        shared_flash.lock(|flash| {
            let mut flash = flash.borrow_mut();
            validate_runtime_partition_layout(&mut *flash, buffer)?;
            FlashConfigStoreInner { flash: &mut *flash }.load_ota_state()
        })
    }

    /// Seed an erased OTA journal from the descriptor of the image actually
    /// running. Both journal slots must be genuinely erased.
    pub fn seed_ota_version_state(&mut self, state: &OtaVersionState) -> Result<(), ()> {
        let shared_flash = self.flash;
        let buffer = &mut *self.table_buffer;
        shared_flash.lock(|flash| {
            let mut flash = flash.borrow_mut();
            validate_runtime_partition_layout(&mut *flash, buffer)?;
            if state.confirmed_firmware_version() == 0 || state.pending().is_some() {
                return Err(());
            }
            let mut inner = FlashConfigStoreInner { flash: &mut *flash };
            if inner.load_ota_state()?.is_some() {
                return Err(());
            }
            inner.save_ota_state(state)
        })
    }

    /// Persist a reconciled running-image floor over an existing journal.
    pub fn save_ota_version_state(&mut self, state: &OtaVersionState) -> Result<(), ()> {
        let shared_flash = self.flash;
        let buffer = &mut *self.table_buffer;
        shared_flash.lock(|flash| {
            let mut flash = flash.borrow_mut();
            validate_runtime_partition_layout(&mut *flash, buffer)?;
            let mut inner = FlashConfigStoreInner { flash: &mut *flash };
            let Some(current) = inner.load_ota_state()? else {
                return Err(());
            };
            if current.pending().is_some()
                || state.pending().is_some()
                || state.confirmed_firmware_version() < current.confirmed_firmware_version()
                || state.confirmed_security_version() < current.confirmed_security_version()
            {
                return Err(());
            }
            inner.save_ota_state(state)
        })
    }

    /// Persist a verified candidate before the OTA boot partition is changed.
    pub fn stage_pending_ota(
        &mut self,
        manifest: &UpdateManifest,
        target: OtaSlot,
    ) -> Result<(), ()> {
        let shared_flash = self.flash;
        let buffer = &mut *self.table_buffer;
        shared_flash.lock(|flash| {
            let mut flash = flash.borrow_mut();
            validate_runtime_partition_layout(&mut *flash, buffer)?;
            let mut inner = FlashConfigStoreInner { flash: &mut *flash };
            let mut state = inner.load_ota_state()?.ok_or(())?;
            state.stage(manifest, target).map_err(|_| ())?;
            inner.save_ota_state(&state)
        })
    }

    /// Confirm only a candidate whose pending journal record matches the
    /// currently booted slot. Commit the version floor after bootloader
    /// confirmation; a reset between those writes is reconciled next boot.
    pub fn confirm_pending_ota(&mut self) -> Result<bool, ()> {
        let shared_flash = self.flash;
        let table_bytes = &mut *self.table_buffer;
        shared_flash.lock(|flash| {
            let mut flash = flash.borrow_mut();
            let flash = &mut *flash;
            validate_runtime_partition_layout(flash, table_bytes)?;
            let (booted_slot, booted_offset, booted_size, ota_partition) = {
                let table = read_partition_table(flash, table_bytes).map_err(|_| ())?;
                let booted = table.booted_partition().map_err(|_| ())?.ok_or(())?;
                let slot = match booted.partition_type() {
                    PartitionType::App(AppPartitionSubType::Factory) => None,
                    PartitionType::App(AppPartitionSubType::Ota0) => Some(OtaSlot::A),
                    PartitionType::App(AppPartitionSubType::Ota1) => Some(OtaSlot::B),
                    _ => return Err(()),
                };
                let offset = booted.offset();
                let size = booted.len();
                let ota = table
                    .find_partition(PartitionType::Data(DataPartitionSubType::Ota))
                    .map_err(|_| ())?
                    .ok_or(())?;
                (slot, offset, size, ota)
            };

            let Some(mut next_state) =
                FlashConfigStoreInner { flash: &mut *flash }.load_ota_state()?
            else {
                return Ok(false);
            };
            let Some(pending) = next_state.pending() else {
                return Ok(false);
            };

            // Factory/previous-slot boot means the bootloader rolled back.
            // Clear orphan metadata so a later recovery update is not blocked.
            if booted_slot != Some(pending.target_slot) {
                next_state.discard_pending();
                FlashConfigStoreInner { flash: &mut *flash }.save_ota_state(&next_state)?;
                return Ok(false);
            }

            // Schema-1 pending records lack an image length and cannot be
            // authenticated against the actual running partition.
            crate::log_info_auto!("storage", 
                "OTA confirmation: booted={:?} offset={:#x} partition={} pending={:?} image={} bytes",
                booted_slot, booted_offset, booted_size, pending.target_slot, pending.image_size
            );
            if pending.image_size == 0 || pending.image_size > booted_size {
                crate::log_error_auto!("storage", "OTA confirmation rejected: pending image size is absent or exceeds the booted partition.");
                return Err(());
            }
            let descriptor_version = crate::ESP_APP_DESC.version().parse::<u32>().map_err(|_| {
                crate::log_error_auto!("storage", "OTA confirmation rejected: running application descriptor version is not numeric.");
            })?;
            let descriptor_security = crate::ESP_APP_DESC.secure_version();
            if descriptor_version != pending.firmware_version
                || descriptor_security != pending.security_version
            {
                crate::log_error_auto!("storage", 
                    "OTA confirmation rejected: descriptor version/security {}/{} does not match pending {}/{}.",
                    descriptor_version, descriptor_security,
                    pending.firmware_version, pending.security_version
                );
                return Err(());
            }
            let actual_digest = hash_flash_image(flash, booted_offset, pending.image_size)?;
            if actual_digest != pending.image_sha256 {
                crate::log_error_auto!("storage", "OTA confirmation rejected: booted image digest does not match signed pending digest.");
                return Err(());
            }
            crate::log_info_auto!("storage", "OTA confirmation: descriptor and booted-image digest verified.");

            let mut ota = Ota::new(ota_partition.as_auto_flash_region(flash), 2).map_err(|_| ())?;
            match ota.current_ota_state().map_err(|_| ())? {
                OtaImageState::PendingVerify => {
                    ota.set_current_ota_state(OtaImageState::Valid).map_err(|_| ())?;
                    if ota.current_ota_state().map_err(|_| ())? != OtaImageState::Valid {
                        return Err(());
                    }
                }
                OtaImageState::Valid => {}
                _ => {
                    drop(ota);
                    next_state.discard_pending();
                    FlashConfigStoreInner { flash: &mut *flash }.save_ota_state(&next_state)?;
                    return Ok(false);
                }
            }
            drop(ota);

            if !next_state.confirm_pending(pending.target_slot) {
                return Err(());
            }
            FlashConfigStoreInner { flash: &mut *flash }.save_ota_state(&next_state)?;
            Ok(true)
        })
    }
}

fn hash_flash_image(
    flash: &mut Flash<'static, Blocking>,
    offset: u32,
    image_size: u32,
) -> Result<[u8; 32], ()> {
    let mut hash = Sha256State::new();
    let mut words = [0u32; 64];
    let mut consumed = 0u32;
    while consumed < image_size {
        let count = core::cmp::min(256, image_size - consumed) as usize;
        let read_bytes = (count + 3) & !3;
        flash.read(offset.checked_add(consumed).ok_or(())?, &mut words[..read_bytes / 4])
            .map_err(|_| ())?;
        let mut remaining = count;
        for word in words[..read_bytes / 4].iter() {
            if remaining == 0 { break; }
            let bytes = word.to_le_bytes();
            let take = core::cmp::min(remaining, 4);
            hash.update(&bytes[..take]);
            remaining -= take;
        }
        consumed += count as u32;
    }
    Ok(hash.finalize())
}

enum LegacySlotState {
    Erased,
    Valid(u32, DeviceConfig),
    Corrupt,
}

impl FlashConfigStoreInner<'_> {
    fn read_ota_state_slot(&mut self, offset: u32) -> Result<OtaJournalSlotState, ()> {
        let mut words = [0u32; OTA_STATE_PAYLOAD_WORDS + 1];
        self.flash.read(offset, &mut words).map_err(|_| ())?;
        if words.iter().all(|word| *word == u32::MAX) {
            return Ok(OtaJournalSlotState::Erased);
        }

        let mut payload = [0u8; OTA_STATE_RECORD_SIZE];
        for (index, word) in words[..OTA_STATE_PAYLOAD_WORDS].iter().enumerate() {
            payload[index * 4..index * 4 + 4].copy_from_slice(&word.to_le_bytes());
        }
        let schema = u16::from_le_bytes([payload[4], payload[5]]);
        let commit_word = match schema {
            1 => OTA_STATE_LEGACY_COMMIT_WORD,
            2 => OTA_STATE_COMMIT_WORD,
            _ => return Ok(OtaJournalSlotState::Corrupt),
        };
        if words[commit_word] != OTA_STATE_COMMIT_MARKER {
            return Ok(OtaJournalSlotState::Corrupt);
        }
        Ok(match decode_ota_version_state(&payload) {
            Some((generation, state)) => OtaJournalSlotState::Valid(generation, state),
            None => OtaJournalSlotState::Corrupt,
        })
    }

    fn newest_ota_state(&mut self) -> Result<Option<(u32, OtaVersionState, u32)>, ()> {
        let a = self.read_ota_state_slot(OTA_STATE_SLOT_A)?;
        let b = self.read_ota_state_slot(OTA_STATE_SLOT_B)?;
        let selected = select_newest_ota_state(a, b)?;
        Ok(selected.map(|(generation, state, slot)| (
            generation,
            state,
            match slot {
                OtaJournalSlot::A => OTA_STATE_SLOT_A,
                OtaJournalSlot::B => OTA_STATE_SLOT_B,
            },
        )))
    }

    fn load_ota_state(&mut self) -> Result<Option<OtaVersionState>, ()> {
        Ok(self.newest_ota_state()?.map(|(_, state, _)| state))
    }

    fn save_ota_state(&mut self, state: &OtaVersionState) -> Result<(), ()> {
        let (generation, target) = match self.newest_ota_state()? {
            Some((generation, _, active)) => (
                generation.wrapping_add(1),
                if active == OTA_STATE_SLOT_A { OTA_STATE_SLOT_B } else { OTA_STATE_SLOT_A },
            ),
            None => (1, OTA_STATE_SLOT_A),
        };
        let mut payload = [0u8; OTA_STATE_RECORD_SIZE];
        encode_ota_version_state(generation, state, &mut payload).map_err(|_| ())?;
        let mut words = [0xffff_ffffu32; OTA_STATE_PAYLOAD_WORDS];
        for (index, chunk) in payload.chunks_exact(4).enumerate() {
            words[index] = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        }

        unsafe { self.flash.erase(target, target + OTA_STATE_SLOT_SIZE).map_err(|_| ())?; }
        unsafe { self.flash.write(target, &words).map_err(|_| ())?; }

        let mut verify = [0u32; OTA_STATE_PAYLOAD_WORDS];
        self.flash.read(target, &mut verify).map_err(|_| ())?;
        if verify != words { return Err(()); }

        let marker = [OTA_STATE_COMMIT_MARKER];
        unsafe {
            self.flash.write(target + (OTA_STATE_COMMIT_WORD as u32 * 4), &marker)
                .map_err(|_| ())?;
        }
        match self.read_ota_state_slot(target)? {
            OtaJournalSlotState::Valid(saved_generation, saved_state)
                if saved_generation == generation && saved_state == *state => Ok(()),
            _ => Err(()),
        }
    }

    /// Read and validate a committed journal slot.
    fn read_slot(&mut self, offset: u32) -> Result<LegacySlotState, ()> {
        let mut words = [0u32; JOURNAL_PAYLOAD_WORDS + 1];
        self.flash.read(offset, &mut words).map_err(|_| ())?;
        if words.iter().all(|word| *word == u32::MAX) {
            return Ok(LegacySlotState::Erased);
        }

        let mut payload = [0u8; CONFIG_JOURNAL_PAYLOAD_SIZE];
        for (index, word) in words[..JOURNAL_PAYLOAD_WORDS].iter().enumerate() {
            payload[index * 4..index * 4 + 4].copy_from_slice(&word.to_le_bytes());
        }

        Ok(match decode_journal_slot(&payload, words[JOURNAL_COMMIT_WORD]) {
            Some((generation, config)) => LegacySlotState::Valid(generation, config),
            None => LegacySlotState::Corrupt,
        })
    }

    /// Read old settings without mutating either legacy journal sector.
    /// A torn/corrupt journal is not equivalent to a blank device. One valid
    /// slot is sufficient to recover from an interrupted update; if neither
    /// slot is valid, every slot must be fully erased before legacy fallback.
    fn load_legacy_read_only(&mut self) -> Result<Option<DeviceConfig>, ()> {
        if let Some((_, config, _)) = self.newest_slot()? {
            return Ok(Some(config));
        }
        self.read_legacy()
    }

    /// Read the pre-journal record used by earlier experimental firmware.
    /// Only an all-0xFF record is considered genuinely unprovisioned.
    fn read_legacy(&mut self) -> Result<Option<DeviceConfig>, ()> {
        let mut words = [0u32; CONFIG_RECORD_SIZE / 4];
        self.flash.read(LEGACY_CONFIG_OFFSET, &mut words).map_err(|_| ())?;
        if words.iter().all(|word| *word == u32::MAX) {
            return Ok(None);
        }
        let mut record = [0u8; CONFIG_RECORD_SIZE];
        for (index, word) in words.iter().enumerate() {
            record[index * 4..index * 4 + 4].copy_from_slice(&word.to_le_bytes());
        }
        decode_config(&record).map(Some).ok_or(())
    }

    fn newest_slot(&mut self) -> Result<Option<(u32, DeviceConfig, u32)>, ()> {
        let a = self.read_slot(CONFIG_SLOT_A)?;
        let b = self.read_slot(CONFIG_SLOT_B)?;
        match (a, b) {
            (LegacySlotState::Valid(ga, ca), LegacySlotState::Valid(gb, cb)) => {
                if sequence_is_newer(gb, ga) {
                    Ok(Some((gb, cb, CONFIG_SLOT_B)))
                } else {
                    Ok(Some((ga, ca, CONFIG_SLOT_A)))
                }
            }
            (LegacySlotState::Valid(generation, config), _) =>
                Ok(Some((generation, config, CONFIG_SLOT_A))),
            (_, LegacySlotState::Valid(generation, config)) =>
                Ok(Some((generation, config, CONFIG_SLOT_B))),
            (LegacySlotState::Erased, LegacySlotState::Erased) => Ok(None),
            _ => Err(()),
        }
    }
}

impl ConfigStore for FlashConfigStore<'_> {
    fn load(&mut self) -> Result<Option<DeviceConfig>, ()> {
        let _map_guard = SettingsMapAccessGuard::acquire()?;
        self.validate_partition_layout()?;
        match block_on_storage(self.settings_map.load()) {
            Ok(Some(config)) => Ok(Some(config)),
            Ok(None) => {
                let Some(config) = self.read_legacy_backup()? else {
                    // A genuinely blank device remains unprovisioned. Do not
                    // persist defaults or make the CI emulator look configured.
                    return Ok(None);
                };
                if block_on_storage(self.settings_map.migrate_legacy(&config)).is_err() {
                    self.settings_map_faulted = true;
                    crate::log_warn_auto!("storage", "Settings-map migration failed; using legacy settings read-only until reboot.");
                }
                Ok(Some(config))
            }
            Err(_) => {
                // Once a committed map exists, an invalid read must not silently
                // resurrect the pre-migration journal: it may contain stale user
                // preferences. Distinguish corruption/I/O failure from an erased
                // map (Ok(None)) and fail closed.
                self.settings_map_faulted = true;
                crate::log_error_auto!("storage", "Settings map is invalid or unreadable; refusing stale legacy fallback.");
                Err(())
            }
        }
    }

    fn save(&mut self, config: &DeviceConfig) -> Result<(), ()> {
        if self.settings_map_faulted {
            return Err(());
        }
        let _map_guard = SettingsMapAccessGuard::acquire()?;
        self.validate_partition_layout()?;
        let started = embassy_time::Instant::now();
        let result = block_on_storage(self.settings_map.save(config)).map_err(|_| ());
        let elapsed = embassy_time::Instant::now().as_millis().saturating_sub(started.as_millis());
        let elapsed_ms = elapsed.min(u32::MAX as u64) as u32;
        let previous_max = MAX_SETTINGS_SAVE_MS.fetch_max(elapsed_ms, Ordering::Relaxed);
        crate::log_debug_auto!("storage", 
            "Settings persistence latency: {} ms (session max {} ms)",
            elapsed_ms,
            previous_max.max(elapsed_ms)
        );
        result
    }
}
