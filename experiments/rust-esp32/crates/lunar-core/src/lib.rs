#![no_std]

//! Hardware-independent Moon Lamp domain model, persistence format and
//! firmware compatibility rules. No ESP-HAL, radio, flash or GPIO dependency.

pub const CONFIG_RECORD_SIZE: usize = 128;
const CONFIG_CRC_OFFSET: usize = 105;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum LampScene { Steady = 0, Breathing = 1, Pulse = 2 }

impl LampScene {
    pub const fn from_u8(value: u8) -> Self {
        match value { 1 => Self::Breathing, 2 => Self::Pulse, _ => Self::Steady }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LampState { pub power: bool, pub brightness: u8, pub scene: LampScene }

impl LampState {
    pub const fn new(power: bool, brightness: u8, scene: u8) -> Self {
        Self {
            power,
            brightness: if brightness > 100 { 100 } else { brightness },
            scene: LampScene::from_u8(scene),
        }
    }
    pub const fn defaults() -> Self { Self::new(true, 65, 0) }
}

/// Portable settings value. The platform storage adapter owns the physical
/// flash address and erase/write mechanics; this type owns validation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DeviceConfig {
    pub ssid: [u8; 32],
    pub ssid_len: u8,
    pub password: [u8; 63],
    pub password_len: u8,
    pub power: bool,
    pub brightness: u8,
    pub scene: u8,
}

impl DeviceConfig {
    pub const fn defaults() -> Self {
        Self {
            ssid: [0; 32], ssid_len: 0,
            password: [0; 63], password_len: 0,
            power: true, brightness: 65, scene: 0,
        }
    }

    pub fn has_wifi(&self) -> bool {
        self.ssid_len > 0 && self.ssid_len <= 32
            && (8..=63).contains(&(self.password_len as usize))
    }

    pub fn set_wifi(&mut self, ssid: &[u8], password: &[u8]) -> Result<(), ()> {
        if ssid.is_empty() || ssid.len() > 32
            || !(8..=63).contains(&password.len())
            || core::str::from_utf8(ssid).is_err()
            || core::str::from_utf8(password).is_err()
        {
            return Err(());
        }
        self.ssid = [0; 32];
        self.password = [0; 63];
        self.ssid[..ssid.len()].copy_from_slice(ssid);
        self.password[..password.len()].copy_from_slice(password);
        self.ssid_len = ssid.len() as u8;
        self.password_len = password.len() as u8;
        Ok(())
    }

    pub fn sync_lamp(&mut self, power: bool, brightness: u8, scene: u8) {
        let state = LampState::new(power, brightness, scene);
        self.power = state.power;
        self.brightness = state.brightness;
        self.scene = state.scene as u8;
    }

    pub fn lamp_state(&self) -> LampState {
        LampState::new(self.power, self.brightness, self.scene)
    }

    pub fn ssid_str(&self) -> &str {
        core::str::from_utf8(&self.ssid[..self.ssid_len as usize]).unwrap_or("")
    }

    pub fn password_str(&self) -> &str {
        core::str::from_utf8(&self.password[..self.password_len as usize]).unwrap_or("")
    }
}

/// Storage boundary implemented by a chip/board-specific persistence adapter.
pub trait ConfigStore: Send {
    fn load(&mut self) -> Result<Option<DeviceConfig>, ()>;
    fn save(&mut self, config: &DeviceConfig) -> Result<(), ()>;
}

/// Encode the versioned record without knowing anything about flash hardware.
pub fn encode_config(config: &DeviceConfig, output: &mut [u8; CONFIG_RECORD_SIZE]) -> Result<(), ()> {
    if !config.has_wifi()
        || config.brightness > 100
        || config.scene > 2
        || core::str::from_utf8(&config.ssid[..config.ssid_len as usize]).is_err()
        || core::str::from_utf8(&config.password[..config.password_len as usize]).is_err()
    {
        return Err(());
    }

    output.fill(0xff);
    output[..4].copy_from_slice(b"MLR1");
    output[4] = 1;
    output[5] = config.ssid_len;
    output[6] = config.password_len;
    output[7] = config.power as u8;
    output[8] = config.brightness;
    output[9] = config.scene;
    output[10..42].fill(0);
    output[42..105].fill(0);
    output[10..10 + config.ssid_len as usize]
        .copy_from_slice(&config.ssid[..config.ssid_len as usize]);
    output[42..42 + config.password_len as usize]
        .copy_from_slice(&config.password[..config.password_len as usize]);
    let checksum = crc32(&output[..CONFIG_CRC_OFFSET]);
    output[CONFIG_CRC_OFFSET..CONFIG_CRC_OFFSET + 4]
        .copy_from_slice(&checksum.to_le_bytes());
    Ok(())
}

/// Decode and validate a record read from any storage implementation.
pub fn decode_config(record: &[u8; CONFIG_RECORD_SIZE]) -> Option<DeviceConfig> {
    let ssid_len = record[5] as usize;
    let password_len = record[6] as usize;
    let stored_crc = u32::from_le_bytes([
        record[CONFIG_CRC_OFFSET],
        record[CONFIG_CRC_OFFSET + 1],
        record[CONFIG_CRC_OFFSET + 2],
        record[CONFIG_CRC_OFFSET + 3],
    ]);

    if &record[..4] != b"MLR1"
        || record[4] != 1
        || ssid_len == 0 || ssid_len > 32
        || !(8..=63).contains(&password_len)
        || record[7] > 1 || record[8] > 100 || record[9] > 2
        || stored_crc != crc32(&record[..CONFIG_CRC_OFFSET])
        || core::str::from_utf8(&record[10..10 + ssid_len]).is_err()
        || core::str::from_utf8(&record[42..42 + password_len]).is_err()
    {
        return None;
    }

    let mut config = DeviceConfig::defaults();
    config.ssid[..ssid_len].copy_from_slice(&record[10..10 + ssid_len]);
    config.password[..password_len].copy_from_slice(&record[42..42 + password_len]);
    config.ssid_len = ssid_len as u8;
    config.password_len = password_len as u8;
    config.power = record[7] != 0;
    config.brightness = record[8];
    config.scene = record[9];
    Some(config)
}

/// Pure lamp rendering calculation; a platform output driver can consume this
/// value without owning the scene semantics.
pub fn rendered_brightness(state: LampState, now_ms: u64) -> u8 {
    if !state.power { return 0; }
    let phase = ((now_ms / 100) % 20) as u32;
    let scale = match state.scene {
        LampScene::Breathing if phase < 10 => phase * 255 / 9,
        LampScene::Breathing => (19 - phase) * 255 / 9,
        LampScene::Pulse if phase >= 2 => 0,
        _ => 255,
    };
    (state.brightness as u32 * scale / 255) as u8
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for byte in bytes {
        crc ^= *byte as u32;
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xedb8_8320 & (0u32.wrapping_sub(crc & 1)));
        }
    }
    !crc
}

/// Compare wrapping journal generations. The half-range rule keeps
/// generation ordering correct across u32 rollover.
pub const fn sequence_is_newer(candidate: u32, current: u32) -> bool {
    (candidate.wrapping_sub(current) as i32) > 0
}

/// Pure reconnect policy shared by all network adapters.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ReconnectBackoff {
    delay_seconds: u8,
}

impl ReconnectBackoff {
    pub const fn new() -> Self { Self { delay_seconds: 2 } }
    pub const fn delay_seconds(&self) -> u8 { self.delay_seconds }
    pub fn record_failure(&mut self) {
        self.delay_seconds = self.delay_seconds.saturating_mul(2).min(60);
    }
    pub fn reset_after_stable_connection(&mut self) {
        self.delay_seconds = 2;
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum ChipFamily { Esp32 = 1, Esp32S3 = 2 }

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DeviceProfile { pub chip: ChipFamily, pub silicon_revision: u8, pub flash_bytes: u32 }

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FirmwareRequirements { pub chip: ChipFamily, pub minimum_revision: u8, pub minimum_flash_bytes: u32 }

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CompatibilityError { WrongChip, SiliconRevisionTooOld, InsufficientFlash }

pub const fn check_compatibility(device: DeviceProfile, firmware: FirmwareRequirements) -> Result<(), CompatibilityError> {
    if device.chip as u8 != firmware.chip as u8 { return Err(CompatibilityError::WrongChip); }
    if device.silicon_revision < firmware.minimum_revision { return Err(CompatibilityError::SiliconRevisionTooOld); }
    if device.flash_bytes < firmware.minimum_flash_bytes { return Err(CompatibilityError::InsufficientFlash); }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_config() -> DeviceConfig {
        let mut config = DeviceConfig::defaults();
        config.set_wifi(b"test-network", b"test-password").unwrap();
        config.sync_lamp(false, 73, 2);
        config
    }

    #[test]
    fn lamp_state_normalizes_untrusted_values() {
        assert_eq!(LampState::new(false, 255, 99), LampState { power: false, brightness: 100, scene: LampScene::Steady });
        assert_eq!(LampState::defaults(), LampState { power: true, brightness: 65, scene: LampScene::Steady });
    }

    #[test]
    fn config_record_round_trips_without_hardware() {
        let config = sample_config();
        let mut record = [0u8; CONFIG_RECORD_SIZE];
        encode_config(&config, &mut record).unwrap();
        assert_eq!(decode_config(&record), Some(config));
    }

    #[test]
    fn corrupt_or_unknown_records_are_rejected() {
        let config = sample_config();
        let mut record = [0u8; CONFIG_RECORD_SIZE];
        encode_config(&config, &mut record).unwrap();
        record[12] ^= 0x40;
        assert_eq!(decode_config(&record), None);
        record[12] ^= 0x40;
        record[4] = 9;
        assert_eq!(decode_config(&record), None);
    }

    #[test]
    fn invalid_credentials_cannot_be_encoded() {
        let config = DeviceConfig::defaults();
        let mut record = [0u8; CONFIG_RECORD_SIZE];
        assert_eq!(encode_config(&config, &mut record), Err(()));
    }

    #[test]
    fn lamp_rendering_is_deterministic() {
        let steady = LampState::new(true, 80, 0);
        assert_eq!(rendered_brightness(steady, 500), 80);
        assert_eq!(rendered_brightness(LampState::new(false, 80, 0), 500), 0);
        let breathing = LampState::new(true, 90, 1);
        assert_eq!(rendered_brightness(breathing, 0), 0);
        assert_eq!(rendered_brightness(breathing, 900), 90);
        let pulse = LampState::new(true, 90, 2);
        assert_eq!(rendered_brightness(pulse, 0), 90);
        assert_eq!(rendered_brightness(pulse, 200), 0);
    }

    #[test]
    fn reconnect_backoff_grows_and_caps() {
        let mut policy = ReconnectBackoff::new();
        let mut observed = [0u8; 7];
        for delay in &mut observed {
            *delay = policy.delay_seconds();
            policy.record_failure();
        }
        assert_eq!(observed, [2, 4, 8, 16, 32, 60, 60]);
    }

    #[test]
    fn journal_generation_comparison_handles_wraparound() {
        assert!(sequence_is_newer(1, u32::MAX));
        assert!(!sequence_is_newer(u32::MAX, 1));
        assert!(sequence_is_newer(8, 7));
        assert!(!sequence_is_newer(7, 8));
        assert!(!sequence_is_newer(7, 7));
    }

    #[test]
    fn stable_connection_resets_reconnect_backoff() {
        let mut policy = ReconnectBackoff::new();
        policy.record_failure();
        policy.record_failure();
        assert_eq!(policy.delay_seconds(), 8);
        policy.reset_after_stable_connection();
        assert_eq!(policy.delay_seconds(), 2);
    }

    #[test]
    fn compatible_device_is_accepted() {
        let device = DeviceProfile { chip: ChipFamily::Esp32, silicon_revision: 3, flash_bytes: 4 * 1024 * 1024 };
        let requirements = FirmwareRequirements { chip: ChipFamily::Esp32, minimum_revision: 3, minimum_flash_bytes: 2 * 1024 * 1024 };
        assert_eq!(check_compatibility(device, requirements), Ok(()));
    }

    #[test]
    fn wrong_chip_is_rejected() {
        let device = DeviceProfile { chip: ChipFamily::Esp32S3, silicon_revision: 0, flash_bytes: 0 };
        let requirements = FirmwareRequirements { chip: ChipFamily::Esp32, minimum_revision: 3, minimum_flash_bytes: 4 * 1024 * 1024 };
        assert_eq!(check_compatibility(device, requirements), Err(CompatibilityError::WrongChip));
    }

    #[test]
    fn revision_and_flash_requirements_are_enforced() {
        let requirements = FirmwareRequirements { chip: ChipFamily::Esp32S3, minimum_revision: 1, minimum_flash_bytes: 8 * 1024 * 1024 };
        let old = DeviceProfile { chip: ChipFamily::Esp32S3, silicon_revision: 0, flash_bytes: 16 * 1024 * 1024 };
        let small = DeviceProfile { chip: ChipFamily::Esp32S3, silicon_revision: 1, flash_bytes: 4 * 1024 * 1024 };
        assert_eq!(check_compatibility(old, requirements), Err(CompatibilityError::SiliconRevisionTooOld));
        assert_eq!(check_compatibility(small, requirements), Err(CompatibilityError::InsufficientFlash));
    }
}
