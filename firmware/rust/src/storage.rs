//! Shared ESP flash adapter for configuration persistence and OTA.
use core::cell::RefCell;
use embassy_sync::blocking_mutex::{raw::CriticalSectionRawMutex, Mutex};
use esp_hal::{Blocking, flash::Flash};
use esp_bootloader_esp_idf::{
    ota::{Ota, OtaImageState},
    partitions::{read_partition_table, AppPartitionSubType, DataPartitionSubType, PartitionType, PARTITION_TABLE_MAX_LEN},
};
use static_cell::StaticCell;
use lunar_core::{
    ConfigStore, DeviceConfig, CONFIG_RECORD_SIZE, CONFIG_JOURNAL_COMMIT_MARKER,
    CONFIG_JOURNAL_PAYLOAD_SIZE, CONFIG_JOURNAL_SLOT_SIZE, decode_config,
    decode_journal_slot, encode_journal_payload, sequence_is_newer,
};
use lunar_core::ota::{
    decode_ota_version_state, encode_ota_version_state, OtaSlot, OtaVersionState,
    OTA_STATE_RECORD_SIZE,
};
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
const OTA_STATE_COMMIT_MARKER: u32 = 0x4f54_4143;
const LEGACY_CONFIG_OFFSET: u32 = crate::platform::board::LEGACY_CONFIG_OFFSET;
const JOURNAL_PAYLOAD_WORDS: usize = CONFIG_JOURNAL_PAYLOAD_SIZE / 4;
const JOURNAL_COMMIT_WORD: usize = JOURNAL_PAYLOAD_WORDS;

static PARTITION_TABLE_BUFFER: StaticCell<[u8; PARTITION_TABLE_MAX_LEN]> = StaticCell::new();

/// Claim the one shared partition-table scratch buffer during startup.
pub fn partition_table_buffer() -> &'static mut [u8; PARTITION_TABLE_MAX_LEN] {
    PARTITION_TABLE_BUFFER.init([0u8; PARTITION_TABLE_MAX_LEN])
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
const _: () = assert!(CONFIG_SLOT_SIZE * 4 <= CONFIG_PARTITION_SIZE);
const _: () = assert!(OTA_STATE_RECORD_SIZE % 4 == 0);
const _: () = assert!(OTA_STATE_RECORD_SIZE + 4 <= OTA_STATE_SLOT_SIZE as usize);
const _: () = assert!(CONFIG_JOURNAL_PAYLOAD_SIZE % 4 == 0);
const _: () = assert!(CONFIG_JOURNAL_PAYLOAD_SIZE + 4 <= CONFIG_SLOT_SIZE as usize);

pub struct FlashConfigStore<'a> {
    flash: &'static SharedFlash,
    table_buffer: &'a mut [u8; PARTITION_TABLE_MAX_LEN],
}

struct FlashConfigStoreInner<'a> {
    flash: &'a mut Flash<'static, Blocking>,
}

impl<'a> FlashConfigStore<'a> {
    pub fn new(
        flash: &'static SharedFlash,
        table_buffer: &'a mut [u8; PARTITION_TABLE_MAX_LEN],
    ) -> Self {
        Self { flash, table_buffer }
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

    /// Load the persistent firmware/security floor. An erased journal starts
    /// at version zero; a partially written slot is ignored.
    pub fn load_ota_version_state(&mut self) -> Result<OtaVersionState, ()> {
        let shared_flash = self.flash;
        let buffer = &mut *self.table_buffer;
        shared_flash.lock(|flash| {
            let mut flash = flash.borrow_mut();
            validate_runtime_partition_layout(&mut *flash, buffer)?;
            FlashConfigStoreInner { flash: &mut *flash }.load_ota_state()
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
            let mut state = inner.load_ota_state()?;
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
            let (booted_slot, ota_partition) = {
                let table = read_partition_table(flash, table_bytes).map_err(|_| ())?;
                let booted = table.booted_partition().map_err(|_| ())?.ok_or(())?;
                let slot = match booted.partition_type() {
                    PartitionType::App(AppPartitionSubType::Ota0) => OtaSlot::A,
                    PartitionType::App(AppPartitionSubType::Ota1) => OtaSlot::B,
                    _ => return Ok(false),
                };
                let ota = table
                    .find_partition(PartitionType::Data(DataPartitionSubType::Ota))
                    .map_err(|_| ())?
                    .ok_or(())?;
                (slot, ota)
            };

            let mut next_state = FlashConfigStoreInner { flash: &mut *flash }.load_ota_state()?;
            let original_state = next_state;
            let mut confirmed = false;
            let mut ota = Ota::new(ota_partition.as_auto_flash_region(flash), 2).map_err(|_| ())?;
            match ota.current_ota_state().map_err(|_| ())? {
                OtaImageState::PendingVerify => {
                    if next_state.pending().is_some_and(|pending| pending.target_slot == booted_slot) {
                        ota.set_current_ota_state(OtaImageState::Valid).map_err(|_| ())?;
                        if ota.current_ota_state().map_err(|_| ())? != OtaImageState::Valid {
                            return Err(());
                        }
                        confirmed = next_state.confirm_pending(booted_slot);
                    }
                }
                OtaImageState::Valid => {
                    if let Some(pending) = next_state.pending() {
                        if pending.target_slot == booted_slot {
                            confirmed = next_state.confirm_pending(booted_slot);
                        } else {
                            next_state.discard_pending();
                        }
                    }
                }
                _ => {
                    if next_state.pending().is_some() {
                        next_state.discard_pending();
                    }
                }
            }
            drop(ota);

            if next_state != original_state {
                FlashConfigStoreInner { flash: &mut *flash }.save_ota_state(&next_state)?;
            }
            Ok(confirmed)
        })
    }
}

impl FlashConfigStoreInner<'_> {
    fn read_ota_state_slot(&mut self, offset: u32) -> Result<Option<(u32, OtaVersionState)>, ()> {
        let mut words = [0u32; OTA_STATE_PAYLOAD_WORDS + 1];
        self.flash.read(offset, &mut words).map_err(|_| ())?;
        if words[OTA_STATE_COMMIT_WORD] != OTA_STATE_COMMIT_MARKER {
            return Ok(None);
        }
        let mut payload = [0u8; OTA_STATE_RECORD_SIZE];
        for (index, word) in words[..OTA_STATE_PAYLOAD_WORDS].iter().enumerate() {
            payload[index * 4..index * 4 + 4].copy_from_slice(&word.to_le_bytes());
        }
        Ok(decode_ota_version_state(&payload))
    }

    fn newest_ota_state(&mut self) -> Result<Option<(u32, OtaVersionState, u32)>, ()> {
        let a = self.read_ota_state_slot(OTA_STATE_SLOT_A)?;
        let b = self.read_ota_state_slot(OTA_STATE_SLOT_B)?;
        Ok(match (a, b) {
            (Some((ga, sa)), Some((gb, sb))) => {
                if sequence_is_newer(gb, ga) {
                    Some((gb, sb, OTA_STATE_SLOT_B))
                } else {
                    Some((ga, sa, OTA_STATE_SLOT_A))
                }
            }
            (Some((generation, state)), None) => Some((generation, state, OTA_STATE_SLOT_A)),
            (None, Some((generation, state))) => Some((generation, state, OTA_STATE_SLOT_B)),
            (None, None) => None,
        })
    }

    fn load_ota_state(&mut self) -> Result<OtaVersionState, ()> {
        Ok(self.newest_ota_state()?.map(|(_, state, _)| state).unwrap_or_else(OtaVersionState::empty))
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
            Some((saved_generation, saved_state))
                if saved_generation == generation && saved_state == *state => Ok(()),
            _ => Err(()),
        }
    }

    /// Read and validate a committed journal slot.
    fn read_slot(&mut self, offset: u32) -> Result<Option<(u32, DeviceConfig)>, ()> {
        let mut words = [0u32; JOURNAL_PAYLOAD_WORDS + 1];
        self.flash.read(offset, &mut words).map_err(|_| ())?;

        let mut payload = [0u8; CONFIG_JOURNAL_PAYLOAD_SIZE];
        for (index, word) in words[..JOURNAL_PAYLOAD_WORDS].iter().enumerate() {
            payload[index * 4..index * 4 + 4].copy_from_slice(&word.to_le_bytes());
        }

        Ok(decode_journal_slot(&payload, words[JOURNAL_COMMIT_WORD]))
    }

    /// Read the pre-journal record used by earlier experimental firmware.
    fn read_legacy(&mut self) -> Result<Option<DeviceConfig>, ()> {
        let mut words = [0u32; CONFIG_RECORD_SIZE / 4];
        self.flash.read(LEGACY_CONFIG_OFFSET, &mut words).map_err(|_| ())?;
        let mut record = [0u8; CONFIG_RECORD_SIZE];
        for (index, word) in words.iter().enumerate() {
            record[index * 4..index * 4 + 4].copy_from_slice(&word.to_le_bytes());
        }
        Ok(decode_config(&record))
    }

    fn newest_slot(&mut self) -> Result<Option<(u32, DeviceConfig, u32)>, ()> {
        let a = self.read_slot(CONFIG_SLOT_A)?;
        let b = self.read_slot(CONFIG_SLOT_B)?;
        Ok(match (a, b) {
            (Some((ga, ca)), Some((gb, cb))) => {
                if sequence_is_newer(gb, ga) {
                    Some((gb, cb, CONFIG_SLOT_B))
                } else {
                    Some((ga, ca, CONFIG_SLOT_A))
                }
            }
            (Some((generation, config)), None) => Some((generation, config, CONFIG_SLOT_A)),
            (None, Some((generation, config))) => Some((generation, config, CONFIG_SLOT_B)),
            (None, None) => None,
        })
    }
}

impl ConfigStore for FlashConfigStoreInner<'_> {
    fn load(&mut self) -> Result<Option<DeviceConfig>, ()> {
        if let Some((_, config, _)) = self.newest_slot()? {
            return Ok(Some(config));
        }

        // Migrate records written by earlier experimental firmware at 0xA000.
        // The legacy address is read-only from this version onward.
        if let Some(config) = self.read_legacy()? {
            self.save(&config)?;
            return Ok(Some(config));
        }

        Ok(None)
    }

    fn save(&mut self, config: &DeviceConfig) -> Result<(), ()> {
        let current = self.newest_slot()?;
        let (generation, target) = match current {
            Some((generation, _, active)) => (
                generation.wrapping_add(1),
                if active == CONFIG_SLOT_A { CONFIG_SLOT_B } else { CONFIG_SLOT_A },
            ),
            None => (1, CONFIG_SLOT_A),
        };

        let mut payload = [0u8; CONFIG_JOURNAL_PAYLOAD_SIZE];
        encode_journal_payload(config, generation, &mut payload)?;
        let mut words = [0xffff_ffffu32; JOURNAL_PAYLOAD_WORDS];
        for (index, chunk) in payload.chunks_exact(4).enumerate() {
            words[index] = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        }

        // Erase only the inactive slot; the previous committed slot remains intact.
        unsafe { self.flash.erase(target, target + CONFIG_SLOT_SIZE).map_err(|_| ())?; }
        unsafe { self.flash.write(target, &words).map_err(|_| ())?; }

        let mut verify = [0u32; JOURNAL_PAYLOAD_WORDS];
        self.flash.read(target, &mut verify).map_err(|_| ())?;
        if verify != words { return Err(()); }

        let marker = [CONFIG_JOURNAL_COMMIT_MARKER];
        unsafe {
            self.flash.write(target + (JOURNAL_COMMIT_WORD as u32 * 4), &marker).map_err(|_| ())?;
        }

        match self.read_slot(target)? {
            Some((saved_generation, saved_config))
                if saved_generation == generation && saved_config == *config => Ok(()),
            _ => Err(()),
        }
    }
}

impl ConfigStore for FlashConfigStore<'_> {
    fn load(&mut self) -> Result<Option<DeviceConfig>, ()> {
        let shared_flash = self.flash;
        let buffer = &mut *self.table_buffer;
        shared_flash.lock(|flash| {
            let mut flash = flash.borrow_mut();
            validate_runtime_partition_layout(&mut *flash, buffer)?;
            FlashConfigStoreInner { flash: &mut *flash }.load()
        })
    }

    fn save(&mut self, config: &DeviceConfig) -> Result<(), ()> {
        let shared_flash = self.flash;
        let buffer = &mut *self.table_buffer;
        shared_flash.lock(|flash| {
            let mut flash = flash.borrow_mut();
            validate_runtime_partition_layout(&mut *flash, buffer)?;
            FlashConfigStoreInner { flash: &mut *flash }.save(config)
        })
    }
}
