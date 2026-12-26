#![no_std]

//! Hardware-independent Moon Lamp domain model and firmware compatibility rules.
//! This crate deliberately has no ESP-HAL, radio, flash, or board-pin dependencies.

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

    #[test]
    fn lamp_state_normalizes_untrusted_values() {
        assert_eq!(LampState::new(false, 255, 99), LampState { power: false, brightness: 100, scene: LampScene::Steady });
        assert_eq!(LampState::defaults(), LampState { power: true, brightness: 65, scene: LampScene::Steady });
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
