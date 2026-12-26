//! ESP flash adapter for the portable configuration store.
use esp_hal::{Blocking, flash::Flash};
use lunar_core::{ConfigStore, DeviceConfig, CONFIG_RECORD_SIZE, decode_config, encode_config};

pub use lunar_core::DeviceConfig as Settings;

pub const CONFIG_OFFSET: u32 = 0xA000;
const CONFIG_END: u32 = 0xB000;

pub struct FlashConfigStore {
    flash: &'static mut Flash<'static, Blocking>,
}

impl FlashConfigStore {
    pub fn new(flash: &'static mut Flash<'static, Blocking>) -> Self {
        Self { flash }
    }
}

impl ConfigStore for FlashConfigStore {
    fn load(&mut self) -> Result<Option<DeviceConfig>, ()> {
        let mut words = [0u32; CONFIG_RECORD_SIZE / 4];
        self.flash.read(CONFIG_OFFSET, &mut words).map_err(|_| ())?;
        let mut record = [0u8; CONFIG_RECORD_SIZE];
        for (index, word) in words.iter().enumerate() {
            record[index * 4..index * 4 + 4].copy_from_slice(&word.to_le_bytes());
        }
        Ok(decode_config(&record))
    }

    fn save(&mut self, config: &DeviceConfig) -> Result<(), ()> {
        let mut record = [0u8; CONFIG_RECORD_SIZE];
        encode_config(config, &mut record)?;
        let mut words = [0xffff_ffffu32; CONFIG_RECORD_SIZE / 4];
        for (index, chunk) in record.chunks_exact(4).enumerate() {
            words[index] = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        }

        // SAFETY: this is the existing reserved CONFIG sector, not mapped
        // code/data. Its overlap with the default NVS partition is documented
        // as temporary and must be resolved before the OTA partition layout.
        unsafe { self.flash.erase(CONFIG_OFFSET, CONFIG_END).map_err(|_| ())?; }
        // SAFETY: erase completed; this write targets the same reserved sector.
        unsafe { self.flash.write(CONFIG_OFFSET, &words).map_err(|_| ())?; }
        Ok(())
    }
}
