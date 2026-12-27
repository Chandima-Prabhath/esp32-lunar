//! Hardware-independent OTA installation transaction.
//!
//! The transaction consumes the repository's signed OTA v2 descriptor. It
//! authenticates and checks every device constraint before erasing flash,
//! streams arbitrary short network reads through aligned fixed buffers,
//! verifies the signed image digest and flash readback, validates the standard
//! ESP-IDF image, and only then changes the boot selection.

pub mod crypto;
pub mod esp_image;
pub mod protocol;

use core::future::Future;
use protocol::{Channel, ReleaseDescriptor, SignedMetadata, SIGNING_PAYLOAD_SIZE};

pub const OTA_CHUNK_SIZE: usize = 1024;
pub const FLASH_WRITE_ALIGNMENT: usize = 16;
pub const FLASH_ERASE_SIZE: u32 = 4096;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OtaSlot { A, B }

impl OtaSlot {
    pub const fn other(self) -> Self {
        match self { Self::A => Self::B, Self::B => Self::A }
    }
    pub const fn image_index(self) -> usize {
        match self { Self::A => 0, Self::B => 1 }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DeviceIdentity {
    pub product_id: [u8; 24],
    pub board_id: [u8; 32],
    pub flash_layout_id: [u8; 24],
    pub hardware_revision: u16,
    pub mcu_family: u8,
    pub mcu_variant: u16,
    /// MCU major silicon revision as used by the signed OTA v2 descriptor.
    pub mcu_revision: u16,
    pub flash_bytes: u32,
    pub bootloader_abi: u16,
    pub channel: Channel,
    pub current_version: u32,
    pub active_slot: Option<OtaSlot>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InstallError {
    InvalidSignature,
    WrongProduct,
    WrongBoard,
    WrongFlashLayout,
    WrongMcuFamily,
    WrongMcuVariant,
    UnsupportedHardwareRevision,
    UnsupportedMcuRevision,
    InsufficientFlash,
    WrongBootloaderAbi,
    WrongReleaseChannel,
    NotNewer,
    InvalidImageIndex,
    EmptyImage,
    ImageTooLarge,
    ActiveSlotTarget,
    SourceEndedEarly,
    SourceHasTrailingData,
    ImageDigestMismatch,
    FlashReadbackDigestMismatch,
    InvalidEspImage,
}

pub trait ReleaseAuthenticator {
    fn verify(&self, signing_payload: &[u8; SIGNING_PAYLOAD_SIZE], signature: &[u8; 64]) -> bool;
}

pub trait ImageSource {
    type Error;
    /// Return zero only at EOF. Implementations must not return more bytes
    /// than the supplied output buffer can hold.
    fn read<'a>(&'a mut self, output: &'a mut [u8]) -> impl Future<Output = Result<usize, Self::Error>> + 'a;
}

pub trait Sha256Engine {
    type State;
    fn start(&self) -> Self::State;
    fn update(&self, state: &mut Self::State, bytes: &[u8]);
    fn finish(&self, state: Self::State) -> [u8; 32];
}

pub trait OtaFlash {
    type Error;
    /// Erase every 4 KiB sector intersecting image_length bytes in this slot.
    fn erase(&mut self, slot: OtaSlot, image_length: u32) -> Result<(), Self::Error>;
    /// offset and bytes.len() must both be multiples of 16, which also satisfies unencrypted flash.
    fn write(&mut self, slot: OtaSlot, offset: u32, bytes: &[u8]) -> Result<(), Self::Error>;
    fn read(&mut self, slot: OtaSlot, offset: u32, output: &mut [u8]) -> Result<(), Self::Error>;
    /// Change the boot selection only after all validation has succeeded.
    fn activate(&mut self, slot: OtaSlot) -> Result<(), Self::Error>;
}

pub trait InstalledImageValidator<F: OtaFlash> {
    fn validate(
        &mut self,
        flash: &mut F,
        slot: OtaSlot,
        descriptor: &ReleaseDescriptor,
    ) -> Result<(), ()>;
}

#[derive(Debug, Eq, PartialEq)]
pub enum TransactionError<SourceError, FlashError> {
    Preflight(InstallError),
    Source(SourceError),
    Flash(FlashError),
}

/// Authenticate, preflight, stream, hash, read back, validate and only then
/// activate the requested inactive A/B slot. Memory usage is fixed at two 1 KiB
/// buffers regardless of firmware image size.
/// Authenticate signed metadata and reject every incompatible target before any image download or flash operation.
pub fn preflight<'a, A: ReleaseAuthenticator>(
    authenticator: &A,
    identity: DeviceIdentity,
    metadata: &'a SignedMetadata,
    target: OtaSlot,
    slot_capacity: u32,
) -> Result<&'a ReleaseDescriptor, InstallError> {
    let descriptor = &metadata.descriptor;
    let image_index = target.image_index();
    let image_size = descriptor.image_size[image_index];

    if identity.active_slot == Some(target) {
        return Err(InstallError::ActiveSlotTarget);
    }
    let signing_payload = descriptor.signing_payload()
        .map_err(|_| InstallError::InvalidSignature)?;
    if !authenticator.verify(&signing_payload, &metadata.signature) {
        return Err(InstallError::InvalidSignature);
    }
    if descriptor.product_id != identity.product_id {
        return Err(InstallError::WrongProduct);
    }
    if descriptor.board_id != identity.board_id {
        return Err(InstallError::WrongBoard);
    }
    if descriptor.flash_layout_id != identity.flash_layout_id {
        return Err(InstallError::WrongFlashLayout);
    }
    if descriptor.mcu_family != identity.mcu_family {
        return Err(InstallError::WrongMcuFamily);
    }
    if descriptor.mcu_variant != identity.mcu_variant {
        return Err(InstallError::WrongMcuVariant);
    }
    if identity.hardware_revision < descriptor.hardware_revision_min
        || identity.hardware_revision > descriptor.hardware_revision_max
    {
        return Err(InstallError::UnsupportedHardwareRevision);
    }
    if identity.mcu_revision < descriptor.mcu_revision_min
        || identity.mcu_revision > descriptor.mcu_revision_max
    {
        return Err(InstallError::UnsupportedMcuRevision);
    }
    if identity.flash_bytes < descriptor.minimum_flash_bytes {
        return Err(InstallError::InsufficientFlash);
    }
    if descriptor.required_bootloader_abi != identity.bootloader_abi {
        return Err(InstallError::WrongBootloaderAbi);
    }
    if descriptor.channel != identity.channel {
        return Err(InstallError::WrongReleaseChannel);
    }
    if descriptor.channel == Channel::Stable && identity.hardware_revision == 0 {
        return Err(InstallError::UnsupportedHardwareRevision);
    }
    if descriptor.firmware_version <= identity.current_version {
        return Err(InstallError::NotNewer);
    }
    if image_index > 1 {
        return Err(InstallError::InvalidImageIndex);
    }
    if image_size == 0 {
        return Err(InstallError::EmptyImage);
    }
    if image_size > slot_capacity {
        return Err(InstallError::ImageTooLarge);
    }

    Ok(descriptor)
}

pub async fn install<S, F, A, H, V>(
    source: &mut S,
    flash: &mut F,
    authenticator: &A,
    hashes: &H,
    validator: &mut V,
    identity: DeviceIdentity,
    metadata: &SignedMetadata,
    target: OtaSlot,
    slot_capacity: u32,
) -> Result<(), TransactionError<S::Error, F::Error>>
where
    S: ImageSource,
    F: OtaFlash,
    A: ReleaseAuthenticator,
    H: Sha256Engine,
    V: InstalledImageValidator<F>,
{
    let descriptor = preflight(authenticator, identity, metadata, target, slot_capacity)
        .map_err(TransactionError::Preflight)?;
    let reject = |error| TransactionError::Preflight(error);
    let image_index = target.image_index();
    let image_size = descriptor.image_size[image_index];
    let image_digest = descriptor.image_sha256[image_index];

    // No flash operation is allowed before signed metadata and compatibility
    // checks have completed.
    flash.erase(target, image_size).map_err(TransactionError::Flash)?;

    let mut source_hash = hashes.start();
    let mut flash_hash = hashes.start();
    let mut write_buffer = [0u8; OTA_CHUNK_SIZE];
    let mut read_buffer = [0u8; OTA_CHUNK_SIZE];
    let mut offset = 0u32;

    while offset < image_size {
        let remaining = (image_size - offset) as usize;
        let wanted = core::cmp::min(remaining, write_buffer.len());
        let mut count = 0usize;

        // Network readers are permitted to return any positive short read.
        // Fill the bounded staging window before programming flash.
        while count < wanted {
            let read = source.read(&mut write_buffer[count..wanted]).await
                .map_err(TransactionError::Source)?;
            if read == 0 {
                return Err(reject(InstallError::SourceEndedEarly));
            }
            if read > wanted - count {
                return Err(reject(InstallError::SourceHasTrailingData));
            }
            count += read;
        }

        hashes.update(&mut source_hash, &write_buffer[..count]);
        let programmed = (count + FLASH_WRITE_ALIGNMENT - 1) & !(FLASH_WRITE_ALIGNMENT - 1);
        if programmed > count {
            write_buffer[count..programmed].fill(0xff);
        }
        flash.write(target, offset, &write_buffer[..programmed])
            .map_err(TransactionError::Flash)?;
        offset += count as u32;
    }

    let mut extra = [0u8; 1];
    if source.read(&mut extra).await.map_err(TransactionError::Source)? != 0 {
        return Err(reject(InstallError::SourceHasTrailingData));
    }
    if hashes.finish(source_hash) != image_digest {
        return Err(reject(InstallError::ImageDigestMismatch));
    }

    // Hash the bytes actually stored in flash, not merely the network buffer.
    let mut offset = 0u32;
    while offset < image_size {
        let remaining = (image_size - offset) as usize;
        let count = core::cmp::min(remaining, read_buffer.len());
        flash.read(target, offset, &mut read_buffer[..count])
            .map_err(TransactionError::Flash)?;
        hashes.update(&mut flash_hash, &read_buffer[..count]);
        offset += count as u32;
    }
    if hashes.finish(flash_hash) != image_digest {
        return Err(reject(InstallError::FlashReadbackDigestMismatch));
    }

    validator.validate(flash, target, descriptor)
        .map_err(|_| reject(InstallError::InvalidEspImage))?;
    flash.activate(target).map_err(TransactionError::Flash)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    extern crate std;
    use std::vec::Vec;
    use core::future::Future;
    use std::sync::Arc;
    use std::task::{Context, Poll, Wake, Waker};

    fn block_on<F: Future>(future: F) -> F::Output {
        struct NoopWake;
        impl Wake for NoopWake { fn wake(self: Arc<Self>) {} }
        let waker = Waker::from(Arc::new(NoopWake));
        let mut context = Context::from_waker(&waker);
        let mut future = std::pin::pin!(future);
        loop {
            match future.as_mut().poll(&mut context) {
                Poll::Ready(value) => return value,
                Poll::Pending => std::thread::yield_now(),
            }
        }
    }

    struct Source { bytes: Vec<u8>, offset: usize }
    impl ImageSource for Source {
        type Error = ();
        fn read<'a>(&'a mut self, output: &'a mut [u8]) -> impl Future<Output = Result<usize, Self::Error>> + 'a {
            async move {
                // Simulate an HTTP reader that frequently returns short chunks.
                let count = core::cmp::min(17, core::cmp::min(
                    output.len(), self.bytes.len().saturating_sub(self.offset)
                ));
                output[..count].copy_from_slice(&self.bytes[self.offset..self.offset + count]);
                self.offset += count;
                Ok(count)
            }
        }
    }

    struct Flash {
        slots: [Vec<u8>; 2],
        active: OtaSlot,
        erased: bool,
        activated: bool,
        writes_aligned: bool,
    }
    impl Flash {
        fn new(capacity: usize) -> Self {
            Self {
                slots: [std::vec![0xff; capacity], std::vec![0xff; capacity]],
                active: OtaSlot::A,
                erased: false,
                activated: false,
                writes_aligned: true,
            }
        }
        fn index(slot: OtaSlot) -> usize { match slot { OtaSlot::A => 0, OtaSlot::B => 1 } }
    }
    impl OtaFlash for Flash {
        type Error = ();
        fn erase(&mut self, slot: OtaSlot, length: u32) -> Result<(), Self::Error> {
            self.erased = true;
            self.slots[Self::index(slot)][..length as usize].fill(0xff);
            Ok(())
        }
        fn write(&mut self, slot: OtaSlot, offset: u32, bytes: &[u8]) -> Result<(), Self::Error> {
            self.writes_aligned &= offset % FLASH_WRITE_ALIGNMENT as u32 == 0 && bytes.len() % FLASH_WRITE_ALIGNMENT == 0;
            let start = offset as usize;
            self.slots[Self::index(slot)][start..start + bytes.len()].copy_from_slice(bytes);
            Ok(())
        }
        fn read(&mut self, slot: OtaSlot, offset: u32, output: &mut [u8]) -> Result<(), Self::Error> {
            let start = offset as usize;
            output.copy_from_slice(&self.slots[Self::index(slot)][start..start + output.len()]);
            Ok(())
        }
        fn activate(&mut self, slot: OtaSlot) -> Result<(), Self::Error> {
            self.active = slot;
            self.activated = true;
            Ok(())
        }
    }

    struct Auth(bool);
    impl ReleaseAuthenticator for Auth {
        fn verify(&self, _: &[u8; SIGNING_PAYLOAD_SIZE], _: &[u8; 64]) -> bool { self.0 }
    }

    struct Hashes;
    impl Sha256Engine for Hashes {
        type State = u32;
        fn start(&self) -> Self::State { 0x811c9dc5 }
        fn update(&self, state: &mut Self::State, bytes: &[u8]) {
            for byte in bytes { *state = (*state ^ *byte as u32).wrapping_mul(0x01000193); }
        }
        fn finish(&self, state: Self::State) -> [u8; 32] {
            let mut out = [0u8; 32];
            for (i, chunk) in out.chunks_exact_mut(4).enumerate() {
                chunk.copy_from_slice(&state.wrapping_add(i as u32).to_le_bytes());
            }
            out
        }
    }

    struct Validator(bool);
    impl InstalledImageValidator<Flash> for Validator {
        fn validate(&mut self, _: &mut Flash, _: OtaSlot, _: &ReleaseDescriptor) -> Result<(), ()> {
            if self.0 { Ok(()) } else { Err(()) }
        }
    }

    fn test_image() -> Vec<u8> { (0..2501).map(|n| (n % 251) as u8).collect() }
    fn test_digest(bytes: &[u8]) -> [u8; 32] {
        let hashes = Hashes;
        let mut state = hashes.start();
        hashes.update(&mut state, bytes);
        hashes.finish(state)
    }
    fn id<const N: usize>(value: &[u8]) -> [u8; N] {
        let mut out = [0; N];
        out[..value.len()].copy_from_slice(value);
        out
    }
    fn metadata(bytes: &[u8]) -> SignedMetadata {
        let digest = test_digest(bytes);
        SignedMetadata {
            descriptor: ReleaseDescriptor {
                firmware_version: 9,
                hardware_revision_min: 0,
                hardware_revision_max: 0,
                required_bootloader_abi: 2,
                channel: Channel::Development,
                mcu_family: 1,
                mcu_variant: 1,
                mcu_revision_min: 301,
                mcu_revision_max: 301,
                product_id: id(b"moonlamp"),
                board_id: id(b"esp32-prototype"),
                flash_layout_id: id(b"lunar-esp32-idf-ab-v1"),
                minimum_flash_bytes: 4 * 1024 * 1024,
                image_size: [bytes.len() as u32; 2],
                image_sha256: [digest; 2],
            },
            signature: [0; 64],
        }
    }
    fn identity() -> DeviceIdentity {
        DeviceIdentity {
            product_id: id(b"moonlamp"),
            board_id: id(b"esp32-prototype"),
            flash_layout_id: id(b"lunar-esp32-idf-ab-v1"),
            hardware_revision: 0,
            mcu_family: 1,
            mcu_variant: 1,
            mcu_revision: 301,
            flash_bytes: 4 * 1024 * 1024,
            bootloader_abi: 2,
            channel: Channel::Development,
            current_version: 8,
            active_slot: Some(OtaSlot::A),
        }
    }

    #[test]
    fn installs_inactive_slot_with_short_reads_and_aligned_flash_writes() {
        let bytes = test_image();
        let metadata = metadata(&bytes);
        let mut source = Source { bytes: bytes.clone(), offset: 0 };
        let mut flash = Flash::new(4096);
        let mut validator = Validator(true);
        let result = block_on(install(&mut source, &mut flash, &Auth(true), &Hashes, &mut validator,
            identity(), &metadata, OtaSlot::B, 4096));
        assert_eq!(result, Ok(()));
        assert!(flash.erased && flash.activated && flash.writes_aligned);
        assert_eq!(flash.active, OtaSlot::B);
        assert_eq!(&flash.slots[1][..bytes.len()], bytes.as_slice());
        assert_eq!(flash.slots[1][bytes.len()], 0xff);
    }

    #[test]
    fn invalid_signature_is_rejected_before_any_erase() {
        let bytes = test_image();
        let metadata = metadata(&bytes);
        let mut source = Source { bytes, offset: 0 };
        let mut flash = Flash::new(4096);
        let mut validator = Validator(true);
        let result = block_on(install(&mut source, &mut flash, &Auth(false), &Hashes, &mut validator,
            identity(), &metadata, OtaSlot::B, 4096));
        assert_eq!(result, Err(TransactionError::Preflight(InstallError::InvalidSignature)));
        assert!(!flash.erased && !flash.activated);
    }

    #[test]
    fn incompatible_mcu_is_rejected_before_any_erase() {
        let bytes = test_image();
        let mut metadata = metadata(&bytes);
        metadata.descriptor.mcu_family = 2;
        let mut source = Source { bytes, offset: 0 };
        let mut flash = Flash::new(4096);
        let mut validator = Validator(true);
        let result = block_on(install(&mut source, &mut flash, &Auth(true), &Hashes, &mut validator,
            identity(), &metadata, OtaSlot::B, 4096));
        assert_eq!(result, Err(TransactionError::Preflight(InstallError::WrongMcuFamily)));
        assert!(!flash.erased && !flash.activated);
    }

    #[test]
    fn digest_mismatch_never_changes_boot_selection() {
        let bytes = test_image();
        let mut metadata = metadata(&bytes);
        metadata.descriptor.image_sha256[1][0] ^= 1;
        let mut source = Source { bytes, offset: 0 };
        let mut flash = Flash::new(4096);
        let mut validator = Validator(true);
        let result = block_on(install(&mut source, &mut flash, &Auth(true), &Hashes, &mut validator,
            identity(), &metadata, OtaSlot::B, 4096));
        assert_eq!(result, Err(TransactionError::Preflight(InstallError::ImageDigestMismatch)));
        assert!(!flash.activated);
    }

    #[test]
    fn active_slot_and_oversized_image_are_rejected() {
        let bytes = test_image();
        let metadata = metadata(&bytes);
        let mut source = Source { bytes: bytes.clone(), offset: 0 };
        let mut flash = Flash::new(4096);
        let mut validator = Validator(true);
        let active = block_on(install(&mut source, &mut flash, &Auth(true), &Hashes, &mut validator,
            identity(), &metadata, OtaSlot::A, 4096));
        assert_eq!(active, Err(TransactionError::Preflight(InstallError::ActiveSlotTarget)));
        assert!(!flash.erased);

        let mut too_large = metadata;
        too_large.descriptor.image_size[1] = 4097;
        let mut source = Source { bytes, offset: 0 };
        let oversized = block_on(install(&mut source, &mut flash, &Auth(true), &Hashes, &mut validator,
            identity(), &too_large, OtaSlot::B, 4096));
        assert_eq!(oversized, Err(TransactionError::Preflight(InstallError::ImageTooLarge)));
        assert!(!flash.erased);
    }
}


/// Strict, allocation-free HTTP/1.x response framing for OTA downloads.
///
/// The OTA transport intentionally accepts only identity-encoded bodies with
/// an explicit Content-Length. Chunked and compressed responses are rejected
/// rather than introducing another streaming decoder into the flash path.
pub mod http {
    pub const MAX_HEADER_BYTES: usize = 2048;
    pub const MAX_LOCATION_BYTES: usize = 768;

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub enum ParseError {
        Incomplete,
        HeaderTooLarge,
        InvalidStatusLine,
        InvalidHeader,
        ConflictingContentLength,
        InvalidContentLength,
        UnsupportedTransferEncoding,
        UnsupportedContentEncoding,
        DuplicateLocation,
        DuplicateDate,
        InvalidDate,
        LocationTooLong,
        InvalidLocation,
        UnsupportedRedirect,
    }

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub struct ResponseHead {
        pub status: u16,
        pub content_length: Option<u32>,
        location: [u8; MAX_LOCATION_BYTES],
        location_len: usize,
        date_unix_seconds: Option<u64>,
    }

    impl ResponseHead {
        pub fn location(&self) -> Option<&[u8]> {
            (self.location_len != 0).then_some(&self.location[..self.location_len])
        }

        /// Authenticated HTTP Date value, parsed as Unix seconds.
        pub const fn date_unix_seconds(&self) -> Option<u64> {
            self.date_unix_seconds
        }
    }

    /// Parse one complete response header block and return its consumed length.
    ///
    /// Incomplete means the caller should append more bytes to its bounded
    /// header buffer. Bytes after CRLF-CRLF belong to the response body.
    pub fn parse_response_head(input: &[u8]) -> Result<(ResponseHead, usize), ParseError> {
        let bounded = input.len().min(MAX_HEADER_BYTES);
        let terminator = input[..bounded]
            .windows(4)
            .position(|window| window == b"\r\n\r\n")
            .ok_or(if input.len() >= MAX_HEADER_BYTES {
                ParseError::HeaderTooLarge
            } else {
                ParseError::Incomplete
            })?;
        let consumed = terminator + 4;
        let header = &input[..terminator + 2];

        let status_end = header
            .windows(2)
            .position(|window| window == b"\r\n")
            .unwrap_or(header.len());
        let status_line = &header[..status_end];
        if !(status_line.starts_with(b"HTTP/1.1 ") || status_line.starts_with(b"HTTP/1.0 "))
            || status_line.len() < 12
            || !status_line[9..12].iter().all(u8::is_ascii_digit)
            || (status_line.len() > 12 && status_line[12] != b' ')
        {
            return Err(ParseError::InvalidStatusLine);
        }
        let status = ((status_line[9] - b'0') as u16) * 100
            + ((status_line[10] - b'0') as u16) * 10
            + (status_line[11] - b'0') as u16;

        let mut result = ResponseHead {
            status,
            content_length: None,
            location: [0; MAX_LOCATION_BYTES],
            location_len: 0,
            date_unix_seconds: None,
        };

        let mut cursor = if status_end == header.len() {
            header.len()
        } else {
            status_end + 2
        };
        while cursor < header.len() {
            let relative_end = header[cursor..]
                .windows(2)
                .position(|window| window == b"\r\n")
                .ok_or(ParseError::InvalidHeader)?;
            let line = &header[cursor..cursor + relative_end];
            cursor += relative_end + 2;
            if line.is_empty() {
                break;
            }

            let colon = line.iter().position(|byte| *byte == b':')
                .ok_or(ParseError::InvalidHeader)?;
            let name = &line[..colon];
            if name.is_empty()
                || !name.iter().all(|byte| {
                    byte.is_ascii_alphanumeric() || *byte == b'-'
                })
            {
                return Err(ParseError::InvalidHeader);
            }
            let mut value = &line[colon + 1..];
            while value.first().is_some_and(|byte| *byte == b' ' || *byte == b'\t') {
                value = &value[1..];
            }
            while value.last().is_some_and(|byte| *byte == b' ' || *byte == b'\t') {
                value = &value[..value.len() - 1];
            }
            if value.iter().any(|byte| *byte < 0x20 && *byte != b'\t' || *byte == 0x7f) {
                return Err(ParseError::InvalidHeader);
            }

            if name.eq_ignore_ascii_case(b"content-length") {
                let length = parse_decimal(value)?;
                if let Some(previous) = result.content_length {
                    if previous != length {
                        return Err(ParseError::ConflictingContentLength);
                    }
                } else {
                    result.content_length = Some(length);
                }
            } else if name.eq_ignore_ascii_case(b"transfer-encoding") {
                return Err(ParseError::UnsupportedTransferEncoding);
            } else if name.eq_ignore_ascii_case(b"content-encoding") {
                if !value.eq_ignore_ascii_case(b"identity") {
                    return Err(ParseError::UnsupportedContentEncoding);
                }
            } else if name.eq_ignore_ascii_case(b"date") {
                if result.date_unix_seconds.is_some() {
                    return Err(ParseError::DuplicateDate);
                }
                result.date_unix_seconds = Some(parse_http_date(value)?);
            } else if name.eq_ignore_ascii_case(b"location") {
                if result.location_len != 0 {
                    return Err(ParseError::DuplicateLocation);
                }
                if value.len() > MAX_LOCATION_BYTES {
                    return Err(ParseError::LocationTooLong);
                }
                if value.is_empty() || !value.iter().all(|byte| (0x21..=0x7e).contains(byte)) {
                    return Err(ParseError::InvalidLocation);
                }
                result.location[..value.len()].copy_from_slice(value);
                result.location_len = value.len();
            }
        }

        Ok((result, consumed))
    }

    /// Require an exact, unredirected 200 response for a signed OTA object.
    ///
    /// The expected length comes from already-authenticated metadata. This
    /// check must run before handing the body to the flash transaction.
    pub fn validate_object_response(
        head: &ResponseHead,
        expected_length: u32,
    ) -> Result<(), ParseError> {
        if head.status != 200 || head.location().is_some() {
            return Err(ParseError::InvalidStatusLine);
        }
        match head.content_length {
            Some(length) if length == expected_length => Ok(()),
            _ => Err(ParseError::InvalidContentLength),
        }
    }

    /// Require a redirect response with one allowlisted HTTPS Location.
    pub fn redirect_target(head: &ResponseHead) -> Result<RedirectHost, ParseError> {
        if !(300..400).contains(&head.status) {
            return Err(ParseError::InvalidStatusLine);
        }
        let location = head.location().ok_or(ParseError::InvalidLocation)?;
        validate_https_redirect(location)
    }

    fn parse_decimal(value: &[u8]) -> Result<u32, ParseError> {
        if value.is_empty() {
            return Err(ParseError::InvalidContentLength);
        }
        let mut result = 0u32;
        for byte in value {
            if !byte.is_ascii_digit() {
                return Err(ParseError::InvalidContentLength);
            }
            result = result
                .checked_mul(10)
                .and_then(|number| number.checked_add((*byte - b'0') as u32))
                .ok_or(ParseError::InvalidContentLength)?;
        }
        Ok(result)
    }

    /// Parse the strict IMF-fixdate form used by HTTP Date headers.
    /// The accepted range is deliberately limited to the product clock policy.
    fn parse_http_date(value: &[u8]) -> Result<u64, ParseError> {
        if value.len() != 29
            || value.get(3..5) != Some(&b", "[..])
            || value[7] != b' '
            || value[11] != b' '
            || value[16] != b' '
            || value[19] != b':'
            || value[22] != b':'
            || value.get(25..) != Some(&b" GMT"[..])
        {
            return Err(ParseError::InvalidDate);
        }

        const WEEKDAYS: [&[u8; 3]; 7] = [b"Sun", b"Mon", b"Tue", b"Wed", b"Thu", b"Fri", b"Sat"];
        const MONTHS: [&[u8; 3]; 12] = [
            b"Jan", b"Feb", b"Mar", b"Apr", b"May", b"Jun",
            b"Jul", b"Aug", b"Sep", b"Oct", b"Nov", b"Dec",
        ];
        let weekday = WEEKDAYS.iter().position(|name| value[..3] == name[..]).ok_or(ParseError::InvalidDate)?;
        let month = MONTHS.iter().position(|name| value[8..11] == name[..]).ok_or(ParseError::InvalidDate)? as u32 + 1;
        let day = parse_fixed_decimal(&value[5..7]).ok_or(ParseError::InvalidDate)?;
        let year = parse_fixed_decimal(&value[12..16]).ok_or(ParseError::InvalidDate)?;
        let hour = parse_fixed_decimal(&value[17..19]).ok_or(ParseError::InvalidDate)?;
        let minute = parse_fixed_decimal(&value[20..22]).ok_or(ParseError::InvalidDate)?;
        let second = parse_fixed_decimal(&value[23..25]).ok_or(ParseError::InvalidDate)?;

        if !(2024..=2100).contains(&year) || hour > 23 || minute > 59 || second > 59 {
            return Err(ParseError::InvalidDate);
        }
        let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
        let month_days = [31, if leap { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
        if day == 0 || day > month_days[(month - 1) as usize] {
            return Err(ParseError::InvalidDate);
        }

        let mut days = 0u64;
        for y in 1970..year {
            days += if y % 4 == 0 && (y % 100 != 0 || y % 400 == 0) { 366 } else { 365 };
        }
        for m in 1..month {
            days += days_in_month(year, m) as u64;
        }
        days += (day - 1) as u64;
        if (days + 4) % 7 != weekday as u64 {
            return Err(ParseError::InvalidDate);
        }
        Ok(days * 86_400 + (hour * 3_600 + minute * 60 + second) as u64)
    }

    fn days_in_month(year: u32, month: u32) -> u32 {
        match month {
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            4 | 6 | 9 | 11 => 30,
            2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
            2 => 28,
            _ => 0,
        }
    }

    fn parse_fixed_decimal(value: &[u8]) -> Option<u32> {
        if value.is_empty() || !value.iter().all(u8::is_ascii_digit) {
            return None;
        }
        value.iter().try_fold(0u32, |n, byte| n.checked_mul(10)?.checked_add((*byte - b'0') as u32))
    }

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub enum RedirectHost {
        Github,
        GithubReleaseAssets,
        GithubObjects,
    }

    /// Accept only HTTPS redirects to the GitHub release delivery hosts.
    ///
    /// The caller must use the returned host to select a matching TLS
    /// hostname/trust policy and must preserve the original URL verbatim.
    pub fn validate_https_redirect(location: &[u8]) -> Result<RedirectHost, ParseError> {
        if !location.starts_with(b"https://")
            || location.iter().any(|byte| !(0x21..=0x7e).contains(byte))
            || location.contains(&b'#')
            || location.contains(&b'@')
        {
            return Err(ParseError::InvalidLocation);
        }

        let authority_and_path = &location[8..];
        let authority_end = authority_and_path
            .iter()
            .position(|byte| *byte == b'/' || *byte == b'?')
            .unwrap_or(authority_and_path.len());
        let authority = &authority_and_path[..authority_end];
        if authority.is_empty() || authority.contains(&b':') {
            return Err(ParseError::InvalidLocation);
        }

        if authority.eq_ignore_ascii_case(b"github.com") {
            Ok(RedirectHost::Github)
        } else if authority.eq_ignore_ascii_case(b"release-assets.githubusercontent.com") {
            Ok(RedirectHost::GithubReleaseAssets)
        } else if authority.eq_ignore_ascii_case(b"objects.githubusercontent.com") {
            Ok(RedirectHost::GithubObjects)
        } else {
            Err(ParseError::UnsupportedRedirect)
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn parses_content_length_and_preserves_body_boundary() {
            let response = b"HTTP/1.1 200 OK\r\nContent-Length: 268\r\nCache-Control: no-store\r\n\r\nBODY";
            let (head, consumed) = parse_response_head(response).unwrap();
            assert_eq!(head.status, 200);
            assert_eq!(head.content_length, Some(268));
            assert_eq!(&response[consumed..], b"BODY");
            assert_eq!(head.location(), None);
        }

        #[test]
        fn parses_case_insensitive_headers_and_matching_duplicate_lengths() {
            let response = b"HTTP/1.1 200 OK\r\ncontent-length: 12\r\nContent-Length: 12\r\n\r\n";
            let (head, _) = parse_response_head(response).unwrap();
            assert_eq!(head.content_length, Some(12));
        }

        #[test]
        fn rejects_conflicting_or_invalid_lengths() {
            assert_eq!(
                parse_response_head(b"HTTP/1.1 200 OK\r\nContent-Length: 1\r\nContent-Length: 2\r\n\r\n"),
                Err(ParseError::ConflictingContentLength)
            );
            assert_eq!(
                parse_response_head(b"HTTP/1.1 200 OK\r\nContent-Length: 1x\r\n\r\n"),
                Err(ParseError::InvalidContentLength)
            );
        }

        #[test]
        fn rejects_chunked_and_compressed_responses() {
            assert_eq!(
                parse_response_head(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n"),
                Err(ParseError::UnsupportedTransferEncoding)
            );
            assert_eq!(
                parse_response_head(b"HTTP/1.1 200 OK\r\nContent-Encoding: gzip\r\n\r\n"),
                Err(ParseError::UnsupportedContentEncoding)
            );
        }

        #[test]
        fn reports_incomplete_and_oversized_headers() {
            assert_eq!(parse_response_head(b"HTTP/1.1 200 OK\r\n"), Err(ParseError::Incomplete));
            let oversized = [b'A'; MAX_HEADER_BYTES];
            assert_eq!(parse_response_head(&oversized), Err(ParseError::HeaderTooLarge));
        }

        #[test]
        fn parses_redirect_location() {
            let (head, _) = parse_response_head(
                b"HTTP/1.1 302 Found\r\nLocation: https://release-assets.githubusercontent.com/file?token=abc\r\nContent-Length: 0\r\n\r\n"
            ).unwrap();
            assert_eq!(
                validate_https_redirect(head.location().unwrap()),
                Ok(RedirectHost::GithubReleaseAssets)
            );
        }

        #[test]
        fn rejects_downgrade_credentials_ports_and_untrusted_redirect_hosts() {
            for location in [
                &b"http://github.com/file"[..],
                &b"https://user@github.com/file"[..],
                &b"https://github.com:443/file"[..],
                &b"https://attacker.example/file"[..],
                &b"https://github.com/file#fragment"[..],
            ] {
                assert!(validate_https_redirect(location).is_err(), "{location:?}");
            }
        }

        #[test]
        fn object_response_must_match_authenticated_length_exactly() {
            let (head, _) = parse_response_head(
                b"HTTP/1.1 200 OK\r\nContent-Length: 268\r\n\r\n"
            ).unwrap();
            assert_eq!(validate_object_response(&head, 268), Ok(()));
            assert_eq!(validate_object_response(&head, 267), Err(ParseError::InvalidContentLength));
            assert_eq!(validate_object_response(&head, 269), Err(ParseError::InvalidContentLength));
        }

        #[test]
        fn object_response_rejects_redirects_and_missing_lengths() {
            let (redirect, _) = parse_response_head(
                b"HTTP/1.1 302 Found\r\nLocation: https://github.com/file\r\nContent-Length: 0\r\n\r\n"
            ).unwrap();
            assert_eq!(validate_object_response(&redirect, 10), Err(ParseError::InvalidStatusLine));

            let (missing, _) = parse_response_head(b"HTTP/1.1 200 OK\r\n\r\n").unwrap();
            assert_eq!(validate_object_response(&missing, 10), Err(ParseError::InvalidContentLength));
        }

        #[test]
        fn redirect_requires_redirect_status_and_allowlisted_location() {
            let (redirect, _) = parse_response_head(
                b"HTTP/1.1 302 Found\r\nLocation: https://github.com/file\r\n\r\n"
            ).unwrap();
            assert_eq!(redirect_target(&redirect), Ok(RedirectHost::Github));

            let (success, _) = parse_response_head(
                b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n"
            ).unwrap();
            assert_eq!(redirect_target(&success), Err(ParseError::InvalidStatusLine));
        }

        #[test]
        fn parses_authenticated_http_date_and_checks_weekday() {
            let (head, _) = parse_response_head(
                b"HTTP/1.1 200 OK\r\nDate: Sun, 27 Dec 2026 09:00:00 GMT\r\n\r\n"
            ).unwrap();
            assert_eq!(head.date_unix_seconds(), Some(1_798_362_000));
        }

        #[test]
        fn rejects_invalid_or_duplicate_http_dates() {
            for date in [
                b"Sun, 27 Dec 2026 25:00:00 GMT".as_slice(),
                b"Mon, 27 Dec 2026 09:00:00 GMT".as_slice(),
                b"Sun, 29 Feb 2027 09:00:00 GMT".as_slice(),
                b"Sun, 27 Dec 2026 09:00:00 PST".as_slice(),
                b"Sun, 27 Dec 2026 09:00:60 GMT".as_slice(),
            ] {
                assert_eq!(parse_http_date(date), Err(ParseError::InvalidDate));
            }
            assert_eq!(
                parse_response_head(b"HTTP/1.1 200 OK\r\nDate: Sun, 27 Dec 2026 09:00:00 GMT\r\nDate: Sun, 27 Dec 2026 09:00:00 GMT\r\n\r\n"),
                Err(ParseError::DuplicateDate)
            );
        }

        #[test]
        fn rejects_duplicate_location_headers() {
            assert_eq!(
                parse_response_head(
                    b"HTTP/1.1 302 Found\r\nLocation: https://github.com/a\r\nLocation: https://github.com/b\r\n\r\n"
                ),
                Err(ParseError::DuplicateLocation)
            );
        }
    }
}
