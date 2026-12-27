//! Structural validator for standard Espressif ESP application images.
//!
//! This validates the ESP-IDF image format, not the TinyGo Lunar custom image
//! prefix. The signed OTA descriptor hash is checked separately by the installer.

use super::Sha256Engine;

pub const HEADER_SIZE: usize = 24;
pub const SEGMENT_HEADER_SIZE: usize = 8;
pub const MAX_SEGMENTS: u8 = 16;
const IMAGE_MAGIC: u8 = 0xE9;
const HASH_SIZE: u32 = 32;
const CHECKSUM_ALIGNMENT: u32 = 16;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ImageError<E> {
    Read(E),
    TooShort,
    BadMagic,
    InvalidSegmentCount,
    WrongChip,
    UnsupportedHeader,
    InvalidSegment,
    ChecksumMismatch,
    MissingAppendedHash,
    AppendedHashMismatch,
    UnexpectedTrailingData,
    RevisionMismatch,
}

pub trait ImageReader {
    type Error;
    fn read_exact_at(&mut self, offset: u32, output: &mut [u8]) -> Result<(), Self::Error>;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ImageInfo {
    pub chip_id: u16,
    pub segment_count: u8,
    pub entry_address: u32,
    pub minimum_revision: u16,
    pub maximum_revision: u16,
    pub image_length: u32,
}

/// expected_revision uses ESP's major*100+minor representation (3.1 = 301).
pub fn validate<R, H>(
    reader: &mut R,
    hashes: &H,
    image_length: u32,
    expected_chip_id: u16,
    expected_revision: u16,
) -> Result<ImageInfo, ImageError<R::Error>>
where
    R: ImageReader,
    H: Sha256Engine,
{
    if image_length < (HEADER_SIZE as u32) + 8 + 1 + HASH_SIZE {
        return Err(ImageError::TooShort);
    }

    let mut header = [0u8; HEADER_SIZE];
    reader.read_exact_at(0, &mut header).map_err(ImageError::Read)?;
    if header[0] != IMAGE_MAGIC {
        return Err(ImageError::BadMagic);
    }
    let segment_count = header[1];
    if segment_count == 0 || segment_count > MAX_SEGMENTS {
        return Err(ImageError::InvalidSegmentCount);
    }

    let chip_id = u16::from_le_bytes([header[12], header[13]]);
    if chip_id != expected_chip_id {
        return Err(ImageError::WrongChip);
    }
    if header[19..23].iter().any(|b| *b != 0) {
        return Err(ImageError::UnsupportedHeader);
    }
    if header[23] != 1 {
        return Err(ImageError::MissingAppendedHash);
    }

    let legacy_min = (header[14] as u16).saturating_mul(100);
    let full_min = u16::from_le_bytes([header[15], header[16]]);
    let full_max = u16::from_le_bytes([header[17], header[18]]);
    let minimum_revision = if full_min == 0 { legacy_min } else { full_min };
    let maximum_revision = if full_max == 0 { u16::MAX } else { full_max };
    if minimum_revision > maximum_revision
        || expected_revision < minimum_revision
        || expected_revision > maximum_revision
    {
        return Err(ImageError::RevisionMismatch);
    }

    let entry_address = u32::from_le_bytes([header[4], header[5], header[6], header[7]]);
    if entry_address == 0 {
        return Err(ImageError::UnsupportedHeader);
    }

    let mut offset = HEADER_SIZE as u32;
    let mut checksum = 0xEFu8;
    let mut segment_buffer = [0u8; 256];

    for _ in 0..segment_count {
        let header_end = offset.checked_add(SEGMENT_HEADER_SIZE as u32)
            .ok_or(ImageError::InvalidSegment)?;
        if header_end > image_length {
            return Err(ImageError::InvalidSegment);
        }
        let mut segment = [0u8; SEGMENT_HEADER_SIZE];
        reader.read_exact_at(offset, &mut segment).map_err(ImageError::Read)?;
        let load_address = u32::from_le_bytes([segment[0], segment[1], segment[2], segment[3]]);
        let data_length = u32::from_le_bytes([segment[4], segment[5], segment[6], segment[7]]);
        if load_address == 0 {
            return Err(ImageError::InvalidSegment);
        }
        offset = header_end;
        let data_end = offset.checked_add(data_length).ok_or(ImageError::InvalidSegment)?;
        if data_end > image_length {
            return Err(ImageError::InvalidSegment);
        }

        let mut remaining = data_length;
        while remaining > 0 {
            let count = core::cmp::min(remaining as usize, segment_buffer.len());
            reader.read_exact_at(offset, &mut segment_buffer[..count]).map_err(ImageError::Read)?;
            for byte in &segment_buffer[..count] {
                checksum ^= *byte;
            }
            offset += count as u32;
            remaining -= count as u32;
        }
    }

    // Checksum occupies the final byte of the next 16-byte boundary.
    let checksum_offset = (offset.checked_add(CHECKSUM_ALIGNMENT)
        .ok_or(ImageError::InvalidSegment)? & !(CHECKSUM_ALIGNMENT - 1)) - 1;
    let hash_offset = checksum_offset.checked_add(1).ok_or(ImageError::InvalidSegment)?;
    let expected_end = hash_offset.checked_add(HASH_SIZE).ok_or(ImageError::InvalidSegment)?;
    if expected_end != image_length {
        return Err(ImageError::UnexpectedTrailingData);
    }

    let mut actual_checksum = [0u8; 1];
    reader.read_exact_at(checksum_offset, &mut actual_checksum).map_err(ImageError::Read)?;
    if actual_checksum[0] != checksum {
        return Err(ImageError::ChecksumMismatch);
    }

    // The appended ESP hash covers header, segments, padding and checksum.
    let mut state = hashes.start();
    let mut hash_buffer = [0u8; 256];
    let mut hash_at = 0u32;
    while hash_at < hash_offset {
        let count = core::cmp::min((hash_offset - hash_at) as usize, hash_buffer.len());
        reader.read_exact_at(hash_at, &mut hash_buffer[..count]).map_err(ImageError::Read)?;
        hashes.update(&mut state, &hash_buffer[..count]);
        hash_at += count as u32;
    }
    let calculated = hashes.finish(state);
    let mut appended = [0u8; 32];
    reader.read_exact_at(hash_offset, &mut appended).map_err(ImageError::Read)?;
    if calculated != appended {
        return Err(ImageError::AppendedHashMismatch);
    }

    Ok(ImageInfo {
        chip_id,
        segment_count,
        entry_address,
        minimum_revision,
        maximum_revision,
        image_length,
    })
}


/// Read adapter for validating an installed image through the OTA flash API.
struct FlashImageReader<'a, F: super::OtaFlash> {
    flash: &'a mut F,
    slot: super::OtaSlot,
}

impl<F: super::OtaFlash> ImageReader for FlashImageReader<'_, F> {
    type Error = ();
    fn read_exact_at(&mut self, offset: u32, output: &mut [u8]) -> Result<(), Self::Error> {
        self.flash.read(self.slot, offset, output).map_err(|_| ())
    }
}

/// Validator configured with the chip ID and silicon revision read from the
/// running device. For the current ESP32 prototype use chip ID 0 and revision
/// 300 (3.0); ESP32-S3 uses chip ID 9.
pub struct EspImageValidator<'a, H: Sha256Engine> {
    hashes: &'a H,
    expected_chip_id: u16,
    expected_revision: u16,
}

impl<'a, H: Sha256Engine> EspImageValidator<'a, H> {
    pub const fn new(hashes: &'a H, expected_chip_id: u16, expected_revision: u16) -> Self {
        Self { hashes, expected_chip_id, expected_revision }
    }
}

impl<F, H> super::InstalledImageValidator<F> for EspImageValidator<'_, H>
where
    F: super::OtaFlash,
    H: Sha256Engine,
{
    fn validate(
        &mut self,
        flash: &mut F,
        slot: super::OtaSlot,
        descriptor: &super::protocol::ReleaseDescriptor,
    ) -> Result<(), ()> {
        let mut reader = FlashImageReader { flash, slot };
        validate(
            &mut reader,
            self.hashes,
            descriptor.image_size[slot.image_index()],
            self.expected_chip_id,
            self.expected_revision,
        ).map(|_| ()).map_err(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ota::crypto::Sha256State;
    extern crate std;
    use std::vec::Vec;

    struct RealSha;
    impl Sha256Engine for RealSha {
        type State = Sha256State;
        fn start(&self) -> Self::State { Sha256State::new() }
        fn update(&self, state: &mut Self::State, bytes: &[u8]) { state.update(bytes); }
        fn finish(&self, state: Self::State) -> [u8; 32] { state.finalize() }
    }

    struct Reader(Vec<u8>);
    impl ImageReader for Reader {
        type Error = ();
        fn read_exact_at(&mut self, offset: u32, output: &mut [u8]) -> Result<(), Self::Error> {
            let start = offset as usize;
            let end = start.checked_add(output.len()).ok_or(())?;
            if end > self.0.len() { return Err(()); }
            output.copy_from_slice(&self.0[start..end]);
            Ok(())
        }
    }

    fn valid_image() -> Vec<u8> {
        let mut image = std::vec![0u8; 24 + 8 + 5];
        image[0] = IMAGE_MAGIC;
        image[1] = 1;
        image[4..8].copy_from_slice(&0x4000_0000u32.to_le_bytes());
        image[12..14].copy_from_slice(&0u16.to_le_bytes());
        image[15..17].copy_from_slice(&300u16.to_le_bytes());
        image[17..19].copy_from_slice(&u16::MAX.to_le_bytes());
        image[23] = 1;
        image[24..28].copy_from_slice(&0x3FFB_0000u32.to_le_bytes());
        image[28..32].copy_from_slice(&5u32.to_le_bytes());
        image[32..37].copy_from_slice(&[1, 2, 3, 4, 5]);

        let mut checksum = 0xEFu8;
        for byte in &image[32..37] { checksum ^= *byte; }
        let checksum_offset = ((image.len() as u32 + 16) & !15) - 1;
        image.resize(checksum_offset as usize + 1, 0);
        image[checksum_offset as usize] = checksum;
        let digest = crate::ota::crypto::sha256(&image);
        image.extend_from_slice(&digest);
        image
    }

    #[test]
    fn validates_standard_esp32_image_with_appended_hash() {
        let bytes = valid_image();
        let mut reader = Reader(bytes.clone());
        let info = validate(&mut reader, &RealSha, bytes.len() as u32, 0, 301).unwrap();
        assert_eq!(info.chip_id, 0);
        assert_eq!(info.segment_count, 1);
        assert_eq!(info.entry_address, 0x4000_0000);
        assert_eq!(info.image_length, bytes.len() as u32);
    }

    #[test]
    fn rejects_wrong_chip_and_corrupt_segment_checksum() {
        let bytes = valid_image();
        let mut reader = Reader(bytes.clone());
        assert_eq!(validate(&mut reader, &RealSha, bytes.len() as u32, 9, 301), Err(ImageError::WrongChip));

        let mut corrupted = bytes;
        corrupted[33] ^= 0x80;
        let mut reader = Reader(corrupted);
        let length = reader.0.len() as u32;
        assert_eq!(validate(&mut reader, &RealSha, length, 0, 301), Err(ImageError::ChecksumMismatch));
    }

    #[test]
    fn rejects_missing_hash_and_revision_mismatch() {
        let mut bytes = valid_image();
        bytes[23] = 0;
        let mut reader = Reader(bytes.clone());
        assert_eq!(validate(&mut reader, &RealSha, bytes.len() as u32, 0, 301), Err(ImageError::MissingAppendedHash));

        let bytes = valid_image();
        let mut reader = Reader(bytes.clone());
        assert_eq!(validate(&mut reader, &RealSha, bytes.len() as u32, 0, 201), Err(ImageError::RevisionMismatch));
    }
}
