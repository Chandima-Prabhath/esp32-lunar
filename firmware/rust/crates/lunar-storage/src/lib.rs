#![no_std]
//! Wear-levelled, power-fail-recoverable configuration storage.
//!
//! The map uses twelve 4 KiB pages. Lamp preferences and Wi-Fi credentials
//! are independent two-slot transactions: changing lamp settings does not
//! rewrite credential records. A migration marker is written only after both
//! domains have been written and read back successfully.

use embedded_storage_async::nor_flash::MultiwriteNorFlash;
use lunar_core::DeviceConfig;
use sequential_storage::{
    Error as MapError,
    cache::{Cache, Uncached},
    cache::key_pointers::ArrayKeyPointers,
    cache::page_states::ArrayPageStates,
    map::{MapConfig, MapStorage},
};

pub const SETTINGS_MAP_BYTES: u32 = 12 * 4096;
pub const SETTINGS_MAP_PAGES: usize = 12;
const SCHEMA_VERSION: u8 = 1;

const KEY_LAMP_A: u8 = 1;
const KEY_LAMP_B: u8 = 2;
const KEY_LAMP_COMMIT: u8 = 3;
const KEY_WIFI_A: u8 = 4;
const KEY_WIFI_B: u8 = 5;
const KEY_WIFI_COMMIT: u8 = 6;
const KEY_MIGRATION: u8 = 7;

const COMMIT_RECORD_LEN: usize = 9;
const LAMP_RECORD_LEN: usize = 12;
const WIFI_RECORD_LEN: usize = 106;

type MapCache = Cache<ArrayPageStates<SETTINGS_MAP_PAGES>, Uncached, ArrayKeyPointers<u8, 8>, u8>;
type Map<F> = MapStorage<u8, F, MapCache>;

#[repr(align(4))]
struct AlignedBuffer([u8; 128]);

#[derive(Debug)]
pub enum StorageError<E> {
    Map(MapError<E>),
    InvalidConfig,
    InvalidRecord,
}

pub struct SettingsMap<F: MultiwriteNorFlash> {
    map: Map<F>,
    buffer: AlignedBuffer,
}

impl<F: MultiwriteNorFlash> SettingsMap<F> {
    pub fn new(flash: F) -> Result<Self, StorageError<F::Error>> {
        let config = MapConfig::<F>::try_new(0..SETTINGS_MAP_BYTES)
            .map_err(|_| StorageError::InvalidConfig)?;
        let cache = Cache::new(
            ArrayPageStates::<SETTINGS_MAP_PAGES>::new(),
            Uncached,
            ArrayKeyPointers::<u8, 8>::new(),
        );
        Ok(Self {
            map: MapStorage::new(flash, config, cache),
            buffer: AlignedBuffer([0; 128]),
        })
    }

    /// Return None only when no completed migration marker exists.
    /// An invalid committed record is an error, never silently treated as empty.
    pub async fn load(&mut self) -> Result<Option<DeviceConfig>, StorageError<F::Error>> {
        let marker = fetch_value::<F, 1>(&mut self.map, &mut self.buffer, KEY_MIGRATION).await?;
        let Some(marker) = marker else { return Ok(None) };
        if marker[0] != SCHEMA_VERSION {
            return Err(StorageError::InvalidRecord);
        }

        let lamp_commit = fetch_value::<F, COMMIT_RECORD_LEN>(
            &mut self.map, &mut self.buffer, KEY_LAMP_COMMIT,
        ).await?.ok_or(StorageError::InvalidRecord)?;
        let wifi_commit = fetch_value::<F, COMMIT_RECORD_LEN>(
            &mut self.map, &mut self.buffer, KEY_WIFI_COMMIT,
        ).await?.ok_or(StorageError::InvalidRecord)?;
        let lamp_generation = decode_commit(&lamp_commit).ok_or(StorageError::InvalidRecord)?;
        let wifi_generation = decode_commit(&wifi_commit).ok_or(StorageError::InvalidRecord)?;

        let lamp_key = if lamp_generation & 1 == 0 { KEY_LAMP_A } else { KEY_LAMP_B };
        let wifi_key = if wifi_generation & 1 == 0 { KEY_WIFI_A } else { KEY_WIFI_B };
        let lamp_record = fetch_value::<F, LAMP_RECORD_LEN>(
            &mut self.map, &mut self.buffer, lamp_key,
        ).await?.ok_or(StorageError::InvalidRecord)?;
        let wifi_record = fetch_value::<F, WIFI_RECORD_LEN>(
            &mut self.map, &mut self.buffer, wifi_key,
        ).await?.ok_or(StorageError::InvalidRecord)?;

        let (lamp_record_generation, power, brightness, scene) =
            decode_lamp(&lamp_record).ok_or(StorageError::InvalidRecord)?;
        let mut wifi_check = DeviceConfig::defaults();
        let wifi_record_generation =
            decode_wifi(&wifi_record, &mut wifi_check).map_err(|_| StorageError::InvalidRecord)?;
        if lamp_record_generation != lamp_generation || wifi_record_generation != wifi_generation {
            return Err(StorageError::InvalidRecord);
        }

        let mut config = DeviceConfig::defaults();
        config.power = power;
        config.brightness = brightness;
        config.scene = scene;
        decode_wifi(&wifi_record, &mut config).map_err(|_| StorageError::InvalidRecord)?;
        Ok(Some(config))
    }

    /// One-time migration. The marker is the final write, after readback checks.
    /// Re-running after a reset is safe and idempotent.
    pub async fn migrate_legacy(&mut self, config: &DeviceConfig) -> Result<(), StorageError<F::Error>> {
        if self.load().await?.is_some() {
            return Ok(());
        }
        validate_config(config).map_err(|_| StorageError::InvalidRecord)?;

        let lamp = encode_lamp(0, config);
        store_value(&mut self.map, &mut self.buffer, KEY_LAMP_A, &lamp).await?;
        let lamp_readback = fetch_value::<F, LAMP_RECORD_LEN>(
            &mut self.map, &mut self.buffer, KEY_LAMP_A,
        ).await?.ok_or(StorageError::InvalidRecord)?;
        if !lamp_record_matches(&lamp_readback, config) {
            return Err(StorageError::InvalidRecord);
        }
        let lamp_commit = encode_commit(0);
        store_value(&mut self.map, &mut self.buffer, KEY_LAMP_COMMIT, &lamp_commit).await?;
        let lamp_commit_check = fetch_value::<F, COMMIT_RECORD_LEN>(
            &mut self.map, &mut self.buffer, KEY_LAMP_COMMIT,
        ).await?.ok_or(StorageError::InvalidRecord)?;
        if decode_commit(&lamp_commit_check) != Some(0) {
            return Err(StorageError::InvalidRecord);
        }

        let wifi = encode_wifi(0, config);
        store_value(&mut self.map, &mut self.buffer, KEY_WIFI_A, &wifi).await?;
        let wifi_readback = fetch_value::<F, WIFI_RECORD_LEN>(
            &mut self.map, &mut self.buffer, KEY_WIFI_A,
        ).await?.ok_or(StorageError::InvalidRecord)?;
        let mut check = DeviceConfig::defaults();
        if decode_wifi(&wifi_readback, &mut check).ok() != Some(0)
            || !wifi_equal(&check, config)
        {
            return Err(StorageError::InvalidRecord);
        }
        let wifi_commit = encode_commit(0);
        store_value(&mut self.map, &mut self.buffer, KEY_WIFI_COMMIT, &wifi_commit).await?;
        let wifi_commit_check = fetch_value::<F, COMMIT_RECORD_LEN>(
            &mut self.map, &mut self.buffer, KEY_WIFI_COMMIT,
        ).await?.ok_or(StorageError::InvalidRecord)?;
        if decode_commit(&wifi_commit_check) != Some(0) {
            return Err(StorageError::InvalidRecord);
        }

        // This is deliberately last. Until it is durable, boot repeats migration
        // from the untouched legacy journal.
        store_value(&mut self.map, &mut self.buffer, KEY_MIGRATION, &[SCHEMA_VERSION]).await?;
        let marker = fetch_value::<F, 1>(
            &mut self.map, &mut self.buffer, KEY_MIGRATION,
        ).await?.ok_or(StorageError::InvalidRecord)?;
        if marker[0] != SCHEMA_VERSION {
            return Err(StorageError::InvalidRecord);
        }
        Ok(())
    }

    /// Persist only changed domains. Each domain has its own two-slot commit,
    /// so a power cut can never expose a partially-written credential or lamp
    /// record. The two domains are intentionally independent.
    pub async fn save(&mut self, next: &DeviceConfig) -> Result<(), StorageError<F::Error>> {
        validate_config(next).map_err(|_| StorageError::InvalidRecord)?;
        let current = match self.load().await? {
            Some(current) => current,
            None => {
                // A blank device initializes its map from the first complete
                // configuration snapshot instead of persisting defaults at boot.
                return self.migrate_legacy(next).await;
            }
        };

        if !lamp_equal(&current, next) {
            let commit = fetch_value::<F, COMMIT_RECORD_LEN>(
                &mut self.map, &mut self.buffer, KEY_LAMP_COMMIT,
            ).await?.ok_or(StorageError::InvalidRecord)?;
            let generation = decode_commit(&commit)
                .ok_or(StorageError::InvalidRecord)?.wrapping_add(1);
            let key = if generation & 1 == 0 { KEY_LAMP_A } else { KEY_LAMP_B };
            let record = encode_lamp(generation, next);
            store_value(&mut self.map, &mut self.buffer, key, &record).await?;
            let readback = fetch_value::<F, LAMP_RECORD_LEN>(
                &mut self.map, &mut self.buffer, key,
            ).await?.ok_or(StorageError::InvalidRecord)?;
            if !lamp_record_matches(&readback, next) {
                return Err(StorageError::InvalidRecord);
            }
            let new_commit = encode_commit(generation);
            store_value(&mut self.map, &mut self.buffer, KEY_LAMP_COMMIT, &new_commit).await?;
            let commit_check = fetch_value::<F, COMMIT_RECORD_LEN>(
                &mut self.map, &mut self.buffer, KEY_LAMP_COMMIT,
            ).await?.ok_or(StorageError::InvalidRecord)?;
            if decode_commit(&commit_check) != Some(generation) {
                return Err(StorageError::InvalidRecord);
            }
        }

        if !wifi_equal(&current, next) {
            let commit = fetch_value::<F, COMMIT_RECORD_LEN>(
                &mut self.map, &mut self.buffer, KEY_WIFI_COMMIT,
            ).await?.ok_or(StorageError::InvalidRecord)?;
            let generation = decode_commit(&commit)
                .ok_or(StorageError::InvalidRecord)?.wrapping_add(1);
            let key = if generation & 1 == 0 { KEY_WIFI_A } else { KEY_WIFI_B };
            let record = encode_wifi(generation, next);
            store_value(&mut self.map, &mut self.buffer, key, &record).await?;
            let readback = fetch_value::<F, WIFI_RECORD_LEN>(
                &mut self.map, &mut self.buffer, key,
            ).await?.ok_or(StorageError::InvalidRecord)?;
            let mut check = DeviceConfig::defaults();
            if decode_wifi(&readback, &mut check).ok() != Some(generation)
                || !wifi_equal(&check, next)
            {
                return Err(StorageError::InvalidRecord);
            }
            let new_commit = encode_commit(generation);
            store_value(&mut self.map, &mut self.buffer, KEY_WIFI_COMMIT, &new_commit).await?;
            let commit_check = fetch_value::<F, COMMIT_RECORD_LEN>(
                &mut self.map, &mut self.buffer, KEY_WIFI_COMMIT,
            ).await?.ok_or(StorageError::InvalidRecord)?;
            if decode_commit(&commit_check) != Some(generation) {
                return Err(StorageError::InvalidRecord);
            }
        }
        Ok(())
    }
}

async fn fetch_value<F: MultiwriteNorFlash, const N: usize>(
    map: &mut Map<F>,
    buffer: &mut AlignedBuffer,
    key: u8,
) -> Result<Option<[u8; N]>, StorageError<F::Error>> {
    let value = map.fetch_item::<&[u8]>(&mut buffer.0, &key)
        .await.map_err(StorageError::Map)?;
    match value {
        None => Ok(None),
        Some(value) if value.len() == N => {
            let mut result = [0u8; N];
            result.copy_from_slice(value);
            Ok(Some(result))
        }
        Some(_) => Err(StorageError::InvalidRecord),
    }
}

async fn store_value<F: MultiwriteNorFlash>(
    map: &mut Map<F>,
    buffer: &mut AlignedBuffer,
    key: u8,
    value: &[u8],
) -> Result<(), StorageError<F::Error>> {
    map.store_item(&mut buffer.0, &key, &value)
        .await.map_err(StorageError::Map)
}

fn encode_commit(generation: u32) -> [u8; COMMIT_RECORD_LEN] {
    let mut record = [0u8; COMMIT_RECORD_LEN];
    record[0] = SCHEMA_VERSION;
    record[1..5].copy_from_slice(&generation.to_le_bytes());
    record[5..9].copy_from_slice(&(!generation).to_le_bytes());
    record
}

fn decode_commit(record: &[u8; COMMIT_RECORD_LEN]) -> Option<u32> {
    if record[0] != SCHEMA_VERSION { return None; }
    let generation = u32::from_le_bytes(record[1..5].try_into().ok()?);
    let inverse = u32::from_le_bytes(record[5..9].try_into().ok()?);
    (inverse == !generation).then_some(generation)
}

fn encode_lamp(generation: u32, config: &DeviceConfig) -> [u8; LAMP_RECORD_LEN] {
    let mut record = [0u8; LAMP_RECORD_LEN];
    record[0] = SCHEMA_VERSION;
    record[1..5].copy_from_slice(&generation.to_le_bytes());
    record[5..9].copy_from_slice(&(!generation).to_le_bytes());
    record[9] = u8::from(config.power);
    record[10] = config.brightness;
    record[11] = config.scene;
    record
}

fn decode_lamp(record: &[u8; LAMP_RECORD_LEN]) -> Option<(u32, bool, u8, u8)> {
    if record[0] != SCHEMA_VERSION || record[9] > 1 || record[10] > 100 || record[11] > 2 {
        return None;
    }
    let generation = u32::from_le_bytes(record[1..5].try_into().ok()?);
    let inverse = u32::from_le_bytes(record[5..9].try_into().ok()?);
    if inverse != !generation { return None; }
    Some((generation, record[9] != 0, record[10], record[11]))
}

fn lamp_record_matches(record: &[u8; LAMP_RECORD_LEN], config: &DeviceConfig) -> bool {
    decode_lamp(record).is_some_and(|(_, power, brightness, scene)| {
        power == config.power && brightness == config.brightness && scene == config.scene
    })
}

fn encode_wifi(generation: u32, config: &DeviceConfig) -> [u8; WIFI_RECORD_LEN] {
    let mut record = [0u8; WIFI_RECORD_LEN];
    record[0] = SCHEMA_VERSION;
    record[1..5].copy_from_slice(&generation.to_le_bytes());
    record[5..9].copy_from_slice(&(!generation).to_le_bytes());
    record[9] = config.ssid_len;
    record[10..42].copy_from_slice(&config.ssid);
    record[42] = config.password_len;
    record[43..106].copy_from_slice(&config.password);
    record
}

fn decode_wifi(record: &[u8; WIFI_RECORD_LEN], config: &mut DeviceConfig) -> Result<u32, ()> {
    if record[0] != SCHEMA_VERSION { return Err(()); }
    let generation = u32::from_le_bytes(record[1..5].try_into().map_err(|_| ())?);
    let inverse = u32::from_le_bytes(record[5..9].try_into().map_err(|_| ())?);
    if inverse != !generation { return Err(()); }

    let ssid_len = record[9] as usize;
    let password_len = record[42] as usize;
    if ssid_len == 0 && password_len == 0 {
        if record[10..42].iter().any(|byte| *byte != 0)
            || record[43..106].iter().any(|byte| *byte != 0)
        {
            return Err(());
        }
        config.clear_wifi();
    } else {
        if ssid_len == 0 || ssid_len > 32 || !(8..=63).contains(&password_len)
            || record[10 + ssid_len..42].iter().any(|byte| *byte != 0)
            || record[43 + password_len..106].iter().any(|byte| *byte != 0)
            || core::str::from_utf8(&record[10..10 + ssid_len]).is_err()
            || core::str::from_utf8(&record[43..43 + password_len]).is_err()
        {
            return Err(());
        }
        config.set_wifi(&record[10..10 + ssid_len], &record[43..43 + password_len])?;
    }
    Ok(generation)
}

fn validate_config(config: &DeviceConfig) -> Result<(), ()> {
    let ssid_len = config.ssid_len as usize;
    let password_len = config.password_len as usize;
    if config.brightness > 100 || config.scene > 2
        || ssid_len > config.ssid.len()
        || password_len > config.password.len()
    {
        return Err(());
    }

    if ssid_len == 0 && password_len == 0 {
        if config.ssid.iter().any(|byte| *byte != 0)
            || config.password.iter().any(|byte| *byte != 0)
        {
            return Err(());
        }
        return Ok(());
    }

    if ssid_len == 0 || !(8..=63).contains(&password_len)
        || config.ssid[ssid_len..].iter().any(|byte| *byte != 0)
        || config.password[password_len..].iter().any(|byte| *byte != 0)
        || core::str::from_utf8(&config.ssid[..ssid_len]).is_err()
        || core::str::from_utf8(&config.password[..password_len]).is_err()
    {
        return Err(());
    }
    Ok(())
}

fn lamp_equal(a: &DeviceConfig, b: &DeviceConfig) -> bool {
    a.power == b.power && a.brightness == b.brightness && a.scene == b.scene
}

fn wifi_equal(a: &DeviceConfig, b: &DeviceConfig) -> bool {
    a.ssid_len == b.ssid_len
        && a.password_len == b.password_len
        && a.ssid[..a.ssid_len as usize] == b.ssid[..b.ssid_len as usize]
        && a.password[..a.password_len as usize] == b.password[..b.password_len as usize]
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use core::future::Future;
    use core::task::{Context, Poll, Waker};
    use std::sync::{Arc, Mutex};
    use std::vec;
    use std::vec::Vec;

    use embedded_storage_async::nor_flash::{ErrorType, NorFlash, NorFlashErrorKind, ReadNorFlash};

    #[derive(Clone)]
    struct FakeFlash(Arc<Mutex<FakeState>>);

    #[derive(Clone)]
    struct FakeState {
        bytes: Vec<u8>,
        erase_counts: Vec<u32>,
        mutations: u64,
        fail_at: Option<u64>,
    }

    impl FakeFlash {
        fn erased() -> Self {
            Self(Arc::new(Mutex::new(FakeState {
                bytes: vec![0xFF; SETTINGS_MAP_BYTES as usize],
                erase_counts: vec![0; SETTINGS_MAP_PAGES],
                mutations: 0,
                fail_at: None,
            })))
        }
        fn from_state(state: FakeState) -> Self { Self(Arc::new(Mutex::new(state))) }
        fn snapshot(&self) -> FakeState { self.0.lock().unwrap().clone() }
        fn set_fail_at(&self, fail_at: Option<u64>) {
            let mut state = self.0.lock().unwrap();
            state.fail_at = fail_at;
            state.mutations = 0;
        }
        fn mutation_count(&self) -> u64 { self.0.lock().unwrap().mutations }
        fn erase_counts(&self) -> Vec<u32> { self.0.lock().unwrap().erase_counts.clone() }
        fn mutation_should_fail(state: &mut FakeState) -> bool {
            let current = state.mutations;
            state.mutations += 1;
            state.fail_at == Some(current)
        }
    }

    impl ErrorType for FakeFlash { type Error = NorFlashErrorKind; }

    impl ReadNorFlash for FakeFlash {
        const READ_SIZE: usize = 4;
        async fn read(&mut self, offset: u32, bytes: &mut [u8]) -> Result<(), Self::Error> {
            if offset as usize % 4 != 0 || bytes.len() % 4 != 0 {
                return Err(NorFlashErrorKind::NotAligned);
            }
            let state = self.0.lock().unwrap();
            let end = (offset as usize).checked_add(bytes.len()).ok_or(NorFlashErrorKind::OutOfBounds)?;
            if end > state.bytes.len() { return Err(NorFlashErrorKind::OutOfBounds); }
            bytes.copy_from_slice(&state.bytes[offset as usize..end]);
            Ok(())
        }
        fn capacity(&self) -> usize { SETTINGS_MAP_BYTES as usize }
    }

    impl NorFlash for FakeFlash {
        const WRITE_SIZE: usize = 4;
        const ERASE_SIZE: usize = 4096;
        async fn erase(&mut self, from: u32, to: u32) -> Result<(), Self::Error> {
            if from as usize % 4096 != 0 || to as usize % 4096 != 0 || from > to {
                return Err(NorFlashErrorKind::NotAligned);
            }
            let mut state = self.0.lock().unwrap();
            if to as usize > state.bytes.len() { return Err(NorFlashErrorKind::OutOfBounds); }
            let fail = Self::mutation_should_fail(&mut state);
            let actual_to = if fail { from as usize + (to - from) as usize / 2 } else { to as usize };
            if actual_to > from as usize {
                state.bytes[from as usize..actual_to].fill(0xFF);
            }
            for page in (from as usize / 4096)..(to as usize / 4096) {
                state.erase_counts[page] += 1;
            }
            if fail { return Err(NorFlashErrorKind::Other); }
            Ok(())
        }
        async fn write(&mut self, offset: u32, bytes: &[u8]) -> Result<(), Self::Error> {
            if offset as usize % 4 != 0 || bytes.len() % 4 != 0 {
                return Err(NorFlashErrorKind::NotAligned);
            }
            let mut state = self.0.lock().unwrap();
            let start = offset as usize;
            let end = start.checked_add(bytes.len()).ok_or(NorFlashErrorKind::OutOfBounds)?;
            if end > state.bytes.len() { return Err(NorFlashErrorKind::OutOfBounds); }
            let fail = Self::mutation_should_fail(&mut state);
            let len = if fail { bytes.len() / 2 } else { bytes.len() };
            for i in 0..len {
                if state.bytes[start + i] & bytes[i] != bytes[i] {
                    return Err(NorFlashErrorKind::Other);
                }
                state.bytes[start + i] &= bytes[i];
            }
            if fail { return Err(NorFlashErrorKind::Other); }
            Ok(())
        }
    }
    impl MultiwriteNorFlash for FakeFlash {}

    fn block_on<F: Future>(future: F) -> F::Output {
        let waker = Waker::noop();
        let mut context = Context::from_waker(waker);
        let mut future = core::pin::pin!(future);
        loop {
            match future.as_mut().poll(&mut context) {
                Poll::Ready(value) => return value,
                Poll::Pending => core::hint::spin_loop(),
            }
        }
    }

    fn sample_config() -> DeviceConfig {
        let mut config = DeviceConfig::defaults();
        config.power = false;
        config.brightness = 42;
        config.scene = 2;
        config.set_wifi(b"MoonLamp-Setup", b"secure-password").unwrap();
        config
    }

    #[test]
    fn migration_and_domain_updates_round_trip() {
        let flash = FakeFlash::erased();
        let mut map = SettingsMap::new(flash.clone()).unwrap();
        let initial = sample_config();
        block_on(map.migrate_legacy(&initial)).unwrap();
        assert_eq!(block_on(map.load()).unwrap().unwrap(), initial);

        let mut changed = initial;
        changed.brightness = 80;
        block_on(map.save(&changed)).unwrap();
        let loaded = block_on(map.load()).unwrap().unwrap();
        assert_eq!(loaded.brightness, 80);
        assert_eq!(loaded.scene, initial.scene);
        assert_eq!(loaded.ssid_len, initial.ssid_len);
        assert_eq!(loaded.ssid, initial.ssid);
        assert_eq!(loaded.password, initial.password);
    }

    #[test]
    fn blank_map_stays_uninitialized_until_first_complete_save() {
        let flash = FakeFlash::erased();
        let mut map = SettingsMap::new(flash.clone()).unwrap();
        assert!(block_on(map.load()).unwrap().is_none());
        let config = sample_config();
        block_on(map.save(&config)).unwrap();
        assert_eq!(block_on(map.load()).unwrap().unwrap(), config);
    }

    #[test]
    fn migration_marker_is_last_and_power_cut_never_exposes_partial_config() {
        let baseline = FakeFlash::erased();
        let successful = {
            let mut map = SettingsMap::new(baseline.clone()).unwrap();
            block_on(map.migrate_legacy(&sample_config())).unwrap();
            baseline.mutation_count()
        };
        for cut in 0..successful {
            let flash = FakeFlash::from_state(FakeFlash::erased().snapshot());
            flash.set_fail_at(Some(cut));
            let mut map = SettingsMap::new(flash.clone()).unwrap();
            let _ = block_on(map.migrate_legacy(&sample_config()));
            drop(map);
            flash.set_fail_at(None);
            let mut rebooted = SettingsMap::new(flash).unwrap();
            match block_on(rebooted.load()).unwrap() {
                None => {}
                Some(config) => assert_eq!(config, sample_config()),
            }
        }
    }

    #[test]
    fn lamp_update_power_cuts_keep_credentials_and_complete_old_or_new_lamp_state() {
        let baseline = FakeFlash::erased();
        {
            let mut map = SettingsMap::new(baseline.clone()).unwrap();
            block_on(map.migrate_legacy(&sample_config())).unwrap();
        }
        let mut next = sample_config();
        next.brightness = 91;
        let operation_count = {
            let flash = FakeFlash::from_state(baseline.snapshot());
            let mut map = SettingsMap::new(flash.clone()).unwrap();
            flash.set_fail_at(None);
            block_on(map.save(&next)).unwrap();
            flash.mutation_count()
        };
        for cut in 0..operation_count {
            let flash = FakeFlash::from_state(baseline.snapshot());
            flash.set_fail_at(Some(cut));
            let mut map = SettingsMap::new(flash.clone()).unwrap();
            let _ = block_on(map.save(&next));
            drop(map);
            flash.set_fail_at(None);
            let mut rebooted = SettingsMap::new(flash).unwrap();
            let loaded = block_on(rebooted.load()).unwrap().unwrap();
            assert!(loaded.brightness == sample_config().brightness || loaded.brightness == next.brightness);
            assert_eq!(loaded.ssid, sample_config().ssid);
            assert_eq!(loaded.password, sample_config().password);
        }
    }

    #[test]
    fn rejects_unsupported_scene_values() {
        let mut config = sample_config();
        config.scene = 3;
        let flash = FakeFlash::erased();
        let mut map = SettingsMap::new(flash).unwrap();
        assert!(matches!(
            block_on(map.save(&config)),
            Err(StorageError::InvalidRecord)
        ));
    }

    #[test]
    fn rejects_noncanonical_or_invalid_credentials() {
        let flash = FakeFlash::erased();
        let mut map = SettingsMap::new(flash).unwrap();

        let mut invalid_utf8 = sample_config();
        invalid_utf8.ssid[0] = 0xff;
        assert!(matches!(
            block_on(map.save(&invalid_utf8)),
            Err(StorageError::InvalidRecord)
        ));

        let mut nonzero_tail = sample_config();
        nonzero_tail.password[62] = 0x5a;
        assert!(matches!(
            block_on(map.save(&nonzero_tail)),
            Err(StorageError::InvalidRecord)
        ));

        let mut oversized_length = sample_config();
        oversized_length.ssid_len = 33;
        assert!(matches!(
            block_on(map.save(&oversized_length)),
            Err(StorageError::InvalidRecord)
        ));
    }

    #[test]
    fn rejects_noncanonical_persisted_credential_records() {
        let config = sample_config();
        let mut record = encode_wifi(7, &config);

        record[10] = 0xff;
        let mut decoded = DeviceConfig::defaults();
        assert!(decode_wifi(&record, &mut decoded).is_err());

        record = encode_wifi(7, &config);
        record[105] = 0x7f;
        let mut decoded = DeviceConfig::defaults();
        assert!(decode_wifi(&record, &mut decoded).is_err());

        record = encode_wifi(7, &config);
        record[42] = 7;
        let mut decoded = DeviceConfig::defaults();
        assert!(decode_wifi(&record, &mut decoded).is_err());
    }

    #[test]
    fn credential_update_power_cuts_keep_a_complete_old_or_new_credential_pair() {
        let baseline = FakeFlash::erased();
        {
            let mut map = SettingsMap::new(baseline.clone()).unwrap();
            block_on(map.migrate_legacy(&sample_config())).unwrap();
        }
        let mut next = sample_config();
        next.set_wifi(b"Replacement-Network", b"replacement-password").unwrap();
        let operation_count = {
            let flash = FakeFlash::from_state(baseline.snapshot());
            let mut map = SettingsMap::new(flash.clone()).unwrap();
            block_on(map.save(&next)).unwrap();
            flash.mutation_count()
        };
        for cut in 0..operation_count {
            let flash = FakeFlash::from_state(baseline.snapshot());
            flash.set_fail_at(Some(cut));
            let mut map = SettingsMap::new(flash.clone()).unwrap();
            let _ = block_on(map.save(&next));
            drop(map);
            flash.set_fail_at(None);
            let mut rebooted = SettingsMap::new(flash).unwrap();
            let loaded = block_on(rebooted.load()).unwrap().unwrap();
            let old = sample_config();
            let mut new = old;
            new.set_wifi(b"Replacement-Network", b"replacement-password").unwrap();
            assert!(
                (loaded.ssid == old.ssid && loaded.password == old.password)
                    || (loaded.ssid == new.ssid && loaded.password == new.password),
                "partial credential pair became visible after cut {cut}"
            );
        }
    }

    #[test]
    fn garbage_collection_power_cuts_preserve_the_last_committed_snapshot() {
        let flash = FakeFlash::erased();
        let mut map = SettingsMap::new(flash.clone()).unwrap();
        let mut current = sample_config();
        block_on(map.migrate_legacy(&current)).unwrap();

        let mut gc_case = None;
        for i in 0..3000u16 {
            let before = flash.snapshot();
            let before_erases = flash.erase_counts();
            let mut next = current;
            next.brightness = ((i % 100) + 1) as u8;
            next.scene = (i % 3) as u8;
            block_on(map.save(&next)).unwrap();
            let after_erases = flash.erase_counts();
            if after_erases.iter().zip(before_erases.iter()).any(|(a, b)| a > b) {
                gc_case = Some((before, current, next));
                break;
            }
            current = next;
        }

        let (baseline, old, next) =
            gc_case.expect("settings map did not exercise page reclamation");
        let operation_count = {
            let trial_flash = FakeFlash::from_state(baseline.clone());
            let mut trial_map = SettingsMap::new(trial_flash.clone()).unwrap();
            trial_flash.set_fail_at(None);
            block_on(trial_map.save(&next)).unwrap();
            trial_flash.mutation_count()
        };
        assert!(operation_count > 0);

        for cut in 0..operation_count {
            let interrupted_flash = FakeFlash::from_state(baseline.clone());
            interrupted_flash.set_fail_at(Some(cut));
            let mut interrupted_map = SettingsMap::new(interrupted_flash.clone()).unwrap();
            let _ = block_on(interrupted_map.save(&next));
            drop(interrupted_map);

            interrupted_flash.set_fail_at(None);
            let mut rebooted = SettingsMap::new(interrupted_flash).unwrap();
            let recovered = block_on(rebooted.load()).unwrap()
                .expect("GC interruption lost the last committed settings snapshot");
            assert!(
                lamp_equal(&recovered, &old) || lamp_equal(&recovered, &next),
                "GC interruption exposed a mixed lamp snapshot at mutation {cut}"
            );
            assert_eq!(recovered.ssid, old.ssid);
            assert_eq!(recovered.password, old.password);
        }
    }

    #[test]
    fn repeated_lamp_updates_distribute_erases_across_all_map_pages() {
        let flash = FakeFlash::erased();
        let mut map = SettingsMap::new(flash.clone()).unwrap();
        let initial = sample_config();
        block_on(map.migrate_legacy(&initial)).unwrap();
        for i in 0..3000u16 {
            let mut next = initial;
            next.brightness = (i % 101) as u8;
            next.scene = (i % 3) as u8;
            block_on(map.save(&next)).unwrap();
        }
        let counts = flash.erase_counts();
        assert!(counts.iter().all(|count| *count > 0), "not all pages were used: {counts:?}");
        let min = *counts.iter().min().unwrap();
        let max = *counts.iter().max().unwrap();
        assert!(max <= min + 2, "erase wear is uneven: {counts:?}");
    }
}
