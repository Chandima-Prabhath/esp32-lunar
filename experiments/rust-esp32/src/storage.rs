//! ESP flash adapter for the portable configuration store.
use esp_hal::{Blocking, flash::Flash};
use lunar_core::{ConfigStore, DeviceConfig, CONFIG_RECORD_SIZE, decode_config, encode_config};

pub use lunar_core::DeviceConfig as Settings;

/// Start of the dedicated lunar_cfg data partition in the selected board map.
pub const CONFIG_OFFSET: u32 = crate::platform::board::CONFIG_PARTITION_OFFSET;
const CONFIG_SECTOR_SIZE: u32 = 0x1000;
const CONFIG_END: u32 = CONFIG_OFFSET + CONFIG_SECTOR_SIZE;
const _: () = assert!(CONFIG_OFFSET % CONFIG_SECTOR_SIZE == 0);

pub struct FlashConfigStore {
    flash: &'static mut Flash<'static, Blocking>,
}

impl FlashConfigStore {
    pub fn new(flash: &'static mut Flash<'static, Blocking>) -> Self {
        Self { flash }
    }
}

const LEGACY_CONFIG_OFFSET: u32 = 0xA000;

impl FlashConfigStore {
    /// Read a versioned configuration record from a flash address.
    fn read_at(&mut self, offset: u32) -> Result<Option<DeviceConfig>, ()> {
        let mut words = [0u32; CONFIG_RECORD_SIZE / 4];
        self.flash.read(offset, &mut words).map_err(|_| ())?;
        let mut record = [0u8; CONFIG_RECORD_SIZE];
        for (index, word) in words.iter().enumerate() {
            record[index * 4..index * 4 + 4].copy_from_slice(&word.to_le_bytes());
        }
        Ok(decode_config(&record))
    }
}

impl ConfigStore for FlashConfigStore {
    fn load(&mut self) -> Result<Option<DeviceConfig>, ()> {
        if let Some(config) = self.read_at(CONFIG_OFFSET)? {
            return Ok(Some(config));
        }

        // Previous experimental builds stored the record at 0xA000, inside
        // the default NVS range. Read it only as a migration source; all future
        // writes go to the dedicated lunar_cfg partition.
        if let Some(config) = self.read_at(LEGACY_CONFIG_OFFSET)? {
            self.save(&config)?;
            return Ok(Some(config));
        }

        Ok(None)
    }

    fn save(&mut self, config: &DeviceConfig) -> Result<(), ()> {
        let mut record = [0u8; CONFIG_RECORD_SIZE];
        encode_config(config, &mut record)?;
        let mut words = [0xffff_ffffu32; CONFIG_RECORD_SIZE / 4];
        for (index, chunk) in record.chunks_exact(4).enumerate() {
            words[index] = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        }

        // SAFETY: CONFIG_OFFSET is the start of the dedicated lunar_cfg data
        // partition. The board partition table reserves this sector separately
        // from NVS, boot metadata and all application slots.
        unsafe { self.flash.erase(CONFIG_OFFSET, CONFIG_END).map_err(|_| ())?; }
        // SAFETY: erase completed; this write targets the same reserved sector.
        unsafe { self.flash.write(CONFIG_OFFSET, &words).map_err(|_| ())?; }
        Ok(())
    }
}
