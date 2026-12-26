//! ESP flash adapter for the portable configuration store.
use esp_hal::{Blocking, flash::Flash};
use lunar_core::{
    ConfigStore, DeviceConfig, CONFIG_RECORD_SIZE, decode_config, encode_config,
    sequence_is_newer,
};

pub use lunar_core::DeviceConfig as Settings;

/// Start of the dedicated lunar_cfg data partition in the selected board map.
pub const CONFIG_OFFSET: u32 = crate::platform::board::CONFIG_PARTITION_OFFSET;
const CONFIG_PARTITION_SIZE: u32 = 0x1_0000;
const CONFIG_SLOT_SIZE: u32 = 0x1000;
const CONFIG_SLOT_A: u32 = CONFIG_OFFSET;
const CONFIG_SLOT_B: u32 = CONFIG_OFFSET + CONFIG_SLOT_SIZE;
const LEGACY_CONFIG_OFFSET: u32 = 0xA000;

// Each slot contains: generation, inverse generation, 128-byte record,
// followed by a commit marker written only after the record is verified.
const SLOT_DATA_WORDS: usize = 2 + CONFIG_RECORD_SIZE / 4;
const SLOT_COMMIT_WORD: usize = SLOT_DATA_WORDS;
const SLOT_COMMIT: u32 = 0x4C55_4E52; // "LUNR"
const SLOT_BYTES: u32 = ((SLOT_COMMIT_WORD + 1) * 4) as u32;

const _: () = assert!(CONFIG_OFFSET % CONFIG_SLOT_SIZE == 0);
const _: () = assert!(CONFIG_SLOT_SIZE * 2 <= CONFIG_PARTITION_SIZE);
const _: () = assert!(SLOT_BYTES <= CONFIG_SLOT_SIZE);

pub struct FlashConfigStore {
    flash: &'static mut Flash<'static, Blocking>,
}

impl FlashConfigStore {
    pub fn new(flash: &'static mut Flash<'static, Blocking>) -> Self {
        Self { flash }
    }

    /// Read and validate a committed journal slot.
    fn read_slot(&mut self, offset: u32) -> Result<Option<(u32, DeviceConfig)>, ()> {
        let mut words = [0u32; SLOT_COMMIT_WORD + 1];
        self.flash.read(offset, &mut words).map_err(|_| ())?;

        let generation = words[0];
        if words[1] != !generation || words[SLOT_COMMIT_WORD] != SLOT_COMMIT {
            return Ok(None);
        }

        let mut record = [0u8; CONFIG_RECORD_SIZE];
        for (index, word) in words[2..SLOT_DATA_WORDS].iter().enumerate() {
            record[index * 4..index * 4 + 4].copy_from_slice(&word.to_le_bytes());
        }

        Ok(decode_config(&record).map(|config| (generation, config)))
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

    fn newest_slot(
        &mut self,
    ) -> Result<Option<(u32, DeviceConfig, u32)>, ()> {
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
            (Some((generation, config)), None) => {
                Some((generation, config, CONFIG_SLOT_A))
            }
            (None, Some((generation, config))) => {
                Some((generation, config, CONFIG_SLOT_B))
            }
            (None, None) => None,
        })
    }
}

impl ConfigStore for FlashConfigStore {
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
        let mut record = [0u8; CONFIG_RECORD_SIZE];
        encode_config(config, &mut record)?;

        let current = self.newest_slot()?;
        let (generation, target) = match current {
            Some((generation, _, active)) => (
                generation.wrapping_add(1),
                if active == CONFIG_SLOT_A { CONFIG_SLOT_B } else { CONFIG_SLOT_A },
            ),
            None => (1, CONFIG_SLOT_A),
        };

        let mut words = [0xffff_ffffu32; SLOT_DATA_WORDS];
        words[0] = generation;
        words[1] = !generation;
        for (index, chunk) in record.chunks_exact(4).enumerate() {
            words[index + 2] = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        }

        // Erase only the inactive slot. The previously committed slot remains
        // untouched until the new record is fully written and verified.
        // SAFETY: each slot is a dedicated, sector-aligned region of lunar_cfg.
        unsafe {
            self.flash.erase(target, target + CONFIG_SLOT_SIZE).map_err(|_| ())?;
        }
        // SAFETY: target was erased and the data region is within its sector.
        unsafe {
            self.flash.write(target, &words).map_err(|_| ())?;
        }

        // Read back the complete payload before making it visible as committed.
        let mut verify = [0u32; SLOT_DATA_WORDS];
        self.flash.read(target, &mut verify).map_err(|_| ())?;
        if verify != words {
            return Err(());
        }

        // A single aligned marker is the final write. A reset before this
        // succeeds leaves the previous slot as the newest valid record.
        let marker = [SLOT_COMMIT];
        // SAFETY: marker is word-aligned, in the erased tail of this slot.
        unsafe {
            self.flash
                .write(target + (SLOT_COMMIT_WORD as u32 * 4), &marker)
                .map_err(|_| ())?;
        }

        match self.read_slot(target)? {
            Some((saved_generation, saved_config))
                if saved_generation == generation && saved_config == *config => Ok(()),
            _ => Err(()),
        }
    }
}
