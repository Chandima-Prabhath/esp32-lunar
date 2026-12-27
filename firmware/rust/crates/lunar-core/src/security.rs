//! Software model of the ESP32 eFuse secure-version bit-count policy.
//!
//! This module never accesses hardware. It is intentionally suitable for host
//! tests and emulator builds, and must not be confused with programming eFuses.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EfuseModelError {
    VersionWouldDecrease,
    VersionExceedsFieldCapacity,
}

/// In-memory model of a one-way eFuse bit field. A programmed bit can never
/// be cleared; the secure version is the number of programmed bits.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EfuseSecureVersionModel {
    programmed_bits: u32,
}

impl EfuseSecureVersionModel {
    pub const FIELD_CAPACITY: u8 = u32::BITS as u8;

    /// Create a blank, entirely unprogrammed simulated eFuse field.
    pub const fn new() -> Self {
        Self { programmed_bits: 0 }
    }

    /// Restore a simulated field from its raw bit pattern.
    pub const fn from_programmed_bits(programmed_bits: u32) -> Self {
        Self { programmed_bits }
    }

    pub const fn programmed_bits(&self) -> u32 {
        self.programmed_bits
    }

    pub const fn secure_version(&self) -> u8 {
        self.programmed_bits.count_ones() as u8
    }

    /// Model the bootloader rule: an image is acceptable only when its
    /// security version is at least the monotonic hardware security floor.
    pub const fn allows_image(&self, image_secure_version: u8) -> bool {
        image_secure_version >= self.secure_version()
    }

    /// Simulate irreversibly setting additional bits. This only mutates this
    /// in-memory model; it has no connection to an ESP-HAL eFuse peripheral.
    pub fn advance_to(&mut self, target: u8) -> Result<(), EfuseModelError> {
        let current = self.secure_version();
        if target < current {
            return Err(EfuseModelError::VersionWouldDecrease);
        }
        if target > Self::FIELD_CAPACITY {
            return Err(EfuseModelError::VersionExceedsFieldCapacity);
        }

        let mut remaining = target - current;
        for bit in 0..u32::BITS {
            if remaining == 0 {
                break;
            }
            let mask = 1u32 << bit;
            if self.programmed_bits & mask == 0 {
                self.programmed_bits |= mask;
                remaining -= 1;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blank_field_accepts_nonnegative_image_versions() {
        let model = EfuseSecureVersionModel::new();
        assert_eq!(model.secure_version(), 0);
        assert!(model.allows_image(0));
        assert!(model.allows_image(1));
    }

    #[test]
    fn advancing_the_floor_only_sets_bits_and_rejects_downgrades() {
        let mut model = EfuseSecureVersionModel::new();
        model.advance_to(3).unwrap();
        let programmed = model.programmed_bits();
        assert_eq!(model.secure_version(), 3);
        assert!(model.allows_image(3));
        assert!(!model.allows_image(2));
        assert_eq!(model.advance_to(2), Err(EfuseModelError::VersionWouldDecrease));
        assert_eq!(model.programmed_bits(), programmed);
        model.advance_to(5).unwrap();
        assert_eq!(model.secure_version(), 5);
        assert_eq!(model.programmed_bits() & programmed, programmed);
    }

    #[test]
    fn restored_noncontiguous_bits_keep_popcount_semantics() {
        let mut model = EfuseSecureVersionModel::from_programmed_bits(0b1010);
        assert_eq!(model.secure_version(), 2);
        model.advance_to(4).unwrap();
        assert_eq!(model.secure_version(), 4);
        assert_eq!(model.programmed_bits() & 0b1010, 0b1010);
    }

    #[test]
    fn field_capacity_is_enforced() {
        let mut model = EfuseSecureVersionModel::new();
        model.advance_to(EfuseSecureVersionModel::FIELD_CAPACITY).unwrap();
        assert_eq!(model.secure_version(), 32);
        assert_eq!(model.advance_to(33), Err(EfuseModelError::VersionExceedsFieldCapacity));
    }
}
