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

pub use lunar_core::DeviceConfig as Settings;

/// A single short-held lock serializes configuration and OTA flash operations.
pub type SharedFlash = Mutex<CriticalSectionRawMutex, RefCell<Flash<'static, Blocking>>>;

/// Start of the dedicated lunar_cfg data partition in the selected board map.
pub const CONFIG_OFFSET: u32 = crate::platform::board::CONFIG_PARTITION_OFFSET;
const CONFIG_PARTITION_SIZE: u32 = 0x1_0000;
const CONFIG_SLOT_SIZE: u32 = CONFIG_JOURNAL_SLOT_SIZE as u32;
const CONFIG_SLOT_A: u32 = CONFIG_OFFSET;
const CONFIG_SLOT_B: u32 = CONFIG_OFFSET + CONFIG_SLOT_SIZE;
const LEGACY_CONFIG_OFFSET: u32 = crate::platform::board::LEGACY_CONFIG_OFFSET;
const JOURNAL_PAYLOAD_WORDS: usize = CONFIG_JOURNAL_PAYLOAD_SIZE / 4;
const JOURNAL_COMMIT_WORD: usize = JOURNAL_PAYLOAD_WORDS;

static PARTITION_TABLE_BUFFER: StaticCell<[u8; PARTITION_TABLE_MAX_LEN]> = StaticCell::new();

const _: () = assert!(CONFIG_OFFSET % CONFIG_SLOT_SIZE == 0);
const _: () = assert!(CONFIG_SLOT_SIZE * 2 <= CONFIG_PARTITION_SIZE);
const _: () = assert!(CONFIG_JOURNAL_PAYLOAD_SIZE % 4 == 0);
const _: () = assert!(CONFIG_JOURNAL_PAYLOAD_SIZE + 4 <= CONFIG_SLOT_SIZE as usize);

pub struct FlashConfigStore {
    flash: &'static SharedFlash,
}

struct FlashConfigStoreInner<'a> {
    flash: &'a mut Flash<'static, Blocking>,
}

impl FlashConfigStore {
    pub fn new(flash: &'static SharedFlash) -> Self {
        Self { flash }
    }

    /// Confirm the running OTA image only after startup health checks complete.
    pub fn confirm_pending_ota(&mut self) -> Result<bool, ()> {
        self.flash.lock(|flash| {
            let mut flash = flash.borrow_mut();
            let flash = &mut *flash;
            let table_bytes = PARTITION_TABLE_BUFFER.init([0u8; PARTITION_TABLE_MAX_LEN]);
            let (booted_partition, ota_partition) = {
                let table = read_partition_table(flash, table_bytes).map_err(|_| ())?;
                let booted = table.booted_partition().map_err(|_| ())?.ok_or(())?;
                let ota = table
                    .find_partition(PartitionType::Data(DataPartitionSubType::Ota))
                    .map_err(|_| ())?
                    .ok_or(())?;
                (booted, ota)
            };

            if !matches!(
                booted_partition.partition_type(),
                PartitionType::App(AppPartitionSubType::Ota0 | AppPartitionSubType::Ota1)
            ) {
                return Ok(false);
            }

            let region = ota_partition.as_auto_flash_region(flash);
            let mut ota = Ota::new(region, 2).map_err(|_| ())?;
            match ota.current_ota_state().map_err(|_| ())? {
                OtaImageState::PendingVerify => {
                    ota.set_current_ota_state(OtaImageState::Valid).map_err(|_| ())?;
                    match ota.current_ota_state().map_err(|_| ())? {
                        OtaImageState::Valid => Ok(true),
                        _ => Err(()),
                    }
                }
                OtaImageState::Valid => Ok(false),
                _ => Ok(false),
            }
        })
    }
}

impl FlashConfigStoreInner<'_> {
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

impl ConfigStore for FlashConfigStore {
    fn load(&mut self) -> Result<Option<DeviceConfig>, ()> {
        self.flash.lock(|flash| {
            let mut flash = flash.borrow_mut();
            FlashConfigStoreInner { flash: &mut *flash }.load()
        })
    }

    fn save(&mut self, config: &DeviceConfig) -> Result<(), ()> {
        self.flash.lock(|flash| {
            let mut flash = flash.borrow_mut();
            FlashConfigStoreInner { flash: &mut *flash }.save(config)
        })
    }
}
