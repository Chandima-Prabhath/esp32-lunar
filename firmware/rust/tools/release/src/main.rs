use std::{env, fs, io::Read, path::Path, process};

use ed25519_dalek::{Signer, SigningKey};
use lunar_board_config::BoardProfile;
use lunar_core::{
    crypto::{RELEASE_PUBLIC_KEY, Sha256State, sha256},
    ota::{Sha256Engine, esp_image::{ImageReader, validate as validate_esp_image}},
    update::{SignedUpdateManifest, UpdateChannel, UpdateManifest},
};

struct SliceReader<'a> {
    image: &'a [u8],
}

impl ImageReader for SliceReader<'_> {
    type Error = ();

    fn read_exact_at(&mut self, offset: u32, output: &mut [u8]) -> Result<(), Self::Error> {
        let start = usize::try_from(offset).map_err(|_| ())?;
        let end = start.checked_add(output.len()).ok_or(())?;
        let source = self.image.get(start..end).ok_or(())?;
        output.copy_from_slice(source);
        Ok(())
    }
}

struct HostSha256;

impl Sha256Engine for HostSha256 {
    type State = Sha256State;

    fn start(&self) -> Self::State { Sha256State::new() }
    fn update(&self, state: &mut Self::State, bytes: &[u8]) { state.update(bytes); }
    fn finish(&self, state: Self::State) -> [u8; 32] { state.finalize() }
}

fn main() {
    if let Err(error) = run() {
        eprintln!("lunar-release: {error}");
        process::exit(2);
    }
}

fn run() -> Result<(), String> {
    let args: Vec<String> = env::args().collect();
    if args.get(1).is_some_and(|arg| arg == "keygen") {
        if args.len() != 2 {
            return Err("usage: lunar-release keygen".into());
        }
        return generate_development_keypair();
    }
    if args.len() != 8 || args[1] != "package" {
        return Err(
            "usage: lunar-release package <firmware.bin> <profile.toml> <firmware-version> <security-version> <stable|development> <output-dir>\n       lunar-release keygen".into()
        );
    }

    let image_path = &args[2];
    let profile_path = &args[3];
    let firmware_version = parse_u32(&args[4], "firmware version")?;
    let security_version = parse_u32(&args[5], "security version")?;
    let channel = match args[6].as_str() {
        "development" => UpdateChannel::Development,
        "stable" => return Err("stable OTA packaging is disabled until production key separation and qualification are complete".into()),
        _ => return Err("channel must be development".into()),
    };
    let output_dir = Path::new(&args[7]);

    let profile_source = fs::read_to_string(profile_path)
        .map_err(|error| format!("cannot read board profile: {error}"))?;
    let profile_toml: toml::Value = toml::from_str(&profile_source)
        .map_err(|error| format!("invalid board profile TOML: {error}"))?;
    let partition_path = profile_toml.get("partition_table").and_then(toml::Value::as_str)
        .ok_or("board profile is missing partition_table")?;
    let partition_source = fs::read_to_string(partition_path)
        .map_err(|error| format!("cannot read board partition table: {error}"))?;
    let profile = BoardProfile::parse(&profile_source, &partition_source)?;
    let profile_channel = profile.string("release_channel")?;
    let expected_channel = match channel {
        UpdateChannel::Stable => "stable",
        UpdateChannel::Development => "development",
    };
    if profile_channel != expected_channel {
        return Err(format!(
            "release channel {expected_channel} does not match board profile channel {profile_channel}"
        ));
    }

    let image = fs::read(image_path)
        .map_err(|error| format!("cannot read firmware image: {error}"))?;
    let image_size = u32::try_from(image.len()).map_err(|_| "firmware image is too large")?;
    let slot_capacity = profile.number("app_partition_bytes")?;
    if image_size < 152 || image_size > slot_capacity {
        return Err(format!(
            "firmware image size {image_size} is outside the profile slot capacity {slot_capacity}"
        ));
    }

    let seed_hex = env::var("LUNAR_OTA_DEVELOPMENT_SIGNING_KEY_HEX")
        .map_err(|_| "LUNAR_OTA_DEVELOPMENT_SIGNING_KEY_HEX must contain the 32-byte signing seed as 64 hex characters")?;
    let seed = parse_hex_32(&seed_hex)?;
    let signing_key = SigningKey::from_bytes(&seed);
    let public_key = signing_key.verifying_key().to_bytes();
    if public_key != RELEASE_PUBLIC_KEY {
        return Err(
            "signing key does not match the public trust anchor embedded in firmware; update the trust anchor deliberately before rotating keys".into()
        );
    }

    let chip_id = profile.number("chip_id")? as u16;
    let silicon_revision = profile.number("mcu_revision_min")? as u16;
    let mut image_reader = SliceReader { image: &image };
    validate_esp_image(
        &mut image_reader,
        &HostSha256,
        image_size,
        chip_id,
        silicon_revision,
    ).map_err(|error| format!("firmware is not a valid image for this board profile: {error:?}"))?;

    let manifest = UpdateManifest {
        firmware_version,
        security_version,
        channel,
        mcu_family: profile.number("mcu_family_id")? as u8,
        mcu_variant: profile.number("mcu_variant_id")? as u16,
        hardware_revision_min: profile.number("hardware_revision_min")? as u16,
        hardware_revision_max: profile.number("hardware_revision_max")? as u16,
        silicon_revision_min: profile.number("mcu_revision_min")? as u16,
        silicon_revision_max: profile.number("mcu_revision_max")? as u16,
        bootloader_abi: profile.number("bootloader_abi")? as u16,
        minimum_flash_bytes: profile.number("flash_bytes")?,
        image_size,
        product_id: fixed_id(profile.string("product_id")?)?,
        board_id: fixed_id(profile.string("board_id")?)?,
        layout_id: fixed_id(profile.string("flash_layout_id")?)?,
        image_sha256: sha256(&image),
        key_id: UpdateManifest::key_id_for(&public_key),
    };
    manifest.validate().map_err(|error| format!("invalid release manifest: {error:?}"))?;
    let payload = manifest.signing_payload()
        .map_err(|error| format!("cannot encode release manifest: {error:?}"))?;
    let signature = signing_key.sign(&payload).to_bytes();
    let signed = SignedUpdateManifest { manifest, signature };
    let manifest_bytes = signed.encode()
        .map_err(|error| format!("cannot encode signed manifest: {error:?}"))?;

    fs::create_dir_all(output_dir)
        .map_err(|error| format!("cannot create output directory: {error}"))?;
    fs::write(output_dir.join("firmware.bin"), &image)
        .map_err(|error| format!("cannot write firmware image: {error}"))?;
    fs::write(output_dir.join("manifest.bin"), manifest_bytes)
        .map_err(|error| format!("cannot write signed manifest: {error}"))?;

    let image_hash = sha256(&image);
    let manifest_hash = sha256(&manifest_bytes);
    let sums = format!(
        "{}  manifest.bin\n{}  firmware.bin\n",
        to_hex(&manifest_hash),
        to_hex(&image_hash),
    );
    fs::write(output_dir.join("SHA256SUMS"), sums)
        .map_err(|error| format!("cannot write checksums: {error}"))?;

    let commit = env::var("GITHUB_SHA").unwrap_or_else(|_| "local-build".into());
    let info = format!(
        "product={}\nboard={}\nfirmware_version={}\nsecurity_version={}\nchannel={}\nimage_size={}\nsource_commit={}\n",
        profile.string("product_id")?,
        profile.string("board_id")?,
        firmware_version,
        security_version,
        expected_channel,
        image_size,
        commit,
    );
    fs::write(output_dir.join("release-info.txt"), info)
        .map_err(|error| format!("cannot write release information: {error}"))?;

    println!(
        "Created signed single-image update package: {} ({} bytes, version {})",
        output_dir.display(),
        image_size,
        firmware_version
    );
    Ok(())
}


/// Generate a fresh development Ed25519 keypair, persist the private seed locally,
/// and replace the firmware's public trust anchor. The private seed is never
/// written to stdout or to a tracked file.
fn generate_development_keypair() -> Result<(), String> {
    let seed_path = Path::new(".ota-development-signing-seed.hex");
    if seed_path.exists() {
        return Err(format!(
            "{} already exists; refusing to overwrite an existing private key",
            seed_path.display()
        ));
    }

    // Read directly from the operating system CSPRNG. /dev/urandom is available
    // on Linux and macOS, the supported development hosts for this tool.
    let mut random = fs::File::open("/dev/urandom")
        .map_err(|error| format!("cannot open operating-system CSPRNG (/dev/urandom): {error}"))?;
    let mut seed = [0u8; 32];
    random.read_exact(&mut seed)
        .map_err(|error| format!("cannot read signing seed from operating-system CSPRNG: {error}"))?;

    let signing_key = SigningKey::from_bytes(&seed);
    let public_key = signing_key.verifying_key().to_bytes();
    let crypto_path = Path::new("crates/lunar-core/src/crypto.rs");
    let source = fs::read_to_string(crypto_path)
        .map_err(|error| format!("cannot read {}: {error}", crypto_path.display()))?;
    let start_marker = "pub const RELEASE_PUBLIC_KEY: [u8; 32] = [";
    let start = source.find(start_marker)
        .ok_or("cannot locate RELEASE_PUBLIC_KEY declaration; no files changed")?;
    let body_start = start + start_marker.len();
    let end_rel = source[body_start..].find("];")
        .ok_or("cannot locate end of RELEASE_PUBLIC_KEY declaration; no files changed")?;
    let end = body_start + end_rel + 2;
    let replacement = format!(
        "{start_marker}\n{}\n];",
        public_key.chunks(4).map(|chunk| {
            format!("    {}", chunk.iter().map(|byte| format!("0x{byte:02x}")).collect::<Vec<_>>().join(", "))
        }).collect::<Vec<_>>().join(",\n")
    );
    let updated_source = format!("{}{}{}", &source[..start], replacement, &source[end..]);

    // Create the secret with owner-only permissions and O_EXCL semantics.
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        let mut secret = fs::OpenOptions::new()
            .write(true).create_new(true).mode(0o600).open(seed_path)
            .map_err(|error| format!("cannot securely create {}: {error}", seed_path.display()))?;
        use std::io::Write;
        let encoded = to_hex(&seed);
        if let Err(error) = secret.write_all(encoded.as_bytes()).and_then(|_| secret.write_all(b"\n")) {
            let _ = fs::remove_file(seed_path);
            return Err(format!("cannot write private seed file: {error}"));
        }
    }
    #[cfg(not(unix))]
    {
        return Err("key generation currently supports Unix development hosts only".into());
    }

    if let Err(error) = fs::write(crypto_path, updated_source) {
        let _ = fs::remove_file(seed_path);
        return Err(format!("cannot update firmware trust anchor: {error}"));
    }

    println!("Generated a new development Ed25519 keypair.");
    println!("Updated firmware trust anchor: {}", crypto_path.display());
    println!("Private seed saved with owner-only permissions: {}", seed_path.display());
    println!("Next: commit the public-key change, rebuild and USB-flash that firmware, then set the Actions secret with:");
    println!("  gh secret set LUNAR_OTA_DEVELOPMENT_SIGNING_KEY_HEX < {}", seed_path.display());
    println!("Do not publish OTA assets until the device is running firmware built with this public key.");
    Ok(())
}

fn parse_u32(value: &str, label: &str) -> Result<u32, String> {
    if let Some(hex) = value.strip_prefix("0x") {
        u32::from_str_radix(hex, 16).map_err(|_| format!("invalid {label}: {value}"))
    } else {
        value.parse().map_err(|_| format!("invalid {label}: {value}"))
    }
}

fn fixed_id<const N: usize>(value: &str) -> Result<[u8; N], String> {
    if value.is_empty() || value.len() > N
        || !value.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
    {
        return Err(format!("invalid fixed-width identifier: {value}"));
    }
    let mut output = [0u8; N];
    output[..value.len()].copy_from_slice(value.as_bytes());
    Ok(output)
}

fn parse_hex_32(value: &str) -> Result<[u8; 32], String> {
    if value.len() != 64 {
        return Err("LUNAR_OTA_DEVELOPMENT_SIGNING_KEY_HEX must be exactly 64 hexadecimal characters".into());
    }
    let mut output = [0u8; 32];
    for (index, pair) in value.as_bytes().chunks_exact(2).enumerate() {
        let high = hex_nibble(pair[0]).ok_or("signing key contains a non-hexadecimal character")?;
        let low = hex_nibble(pair[1]).ok_or("signing key contains a non-hexadecimal character")?;
        output[index] = (high << 4) | low;
    }
    Ok(output)
}

fn hex_nibble(value: u8) -> Option<u8> {
    match value {
        b'0'..=b'9' => Some(value - b'0'),
        b'a'..=b'f' => Some(value - b'a' + 10),
        b'A'..=b'F' => Some(value - b'A' + 10),
        _ => None,
    }
}

fn to_hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut output = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        output.push(DIGITS[(byte >> 4) as usize] as char);
        output.push(DIGITS[(byte & 0x0f) as usize] as char);
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_manifest_signing_round_trips_and_rejects_wrong_key() {
        let signing_key = SigningKey::from_bytes(&[0x42; 32]);
        let public_key = signing_key.verifying_key().to_bytes();
        let mut manifest = UpdateManifest {
            firmware_version: 7,
            security_version: 1,
            channel: UpdateChannel::Development,
            mcu_family: 1,
            mcu_variant: 1,
            hardware_revision_min: 0,
            hardware_revision_max: 0,
            silicon_revision_min: 301,
            silicon_revision_max: 301,
            bootloader_abi: 2,
            minimum_flash_bytes: 4 * 1024 * 1024,
            image_size: 4096,
            product_id: fixed_id("moonlamp").unwrap(),
            board_id: fixed_id("esp32-prototype").unwrap(),
            layout_id: fixed_id("lunar-esp32-ab").unwrap(),
            image_sha256: [0x5a; 32],
            key_id: [0; 8],
        };
        manifest.key_id = UpdateManifest::key_id_for(&public_key);
        let payload = manifest.signing_payload().unwrap();
        let signature = signing_key.sign(&payload).to_bytes();
        let signed = SignedUpdateManifest { manifest, signature };
        let encoded = signed.encode().unwrap();
        let parsed = SignedUpdateManifest::parse(&encoded).unwrap();
        assert!(parsed.verify(&public_key));
        assert!(!parsed.verify(&[0x43; 32]));
    }

    #[test]
    fn fixed_ids_are_bounded_and_zero_padded() {
        let id: [u8; 16] = fixed_id("moonlamp").unwrap();
        assert_eq!(&id[..8], b"moonlamp");
        assert!(id[8..].iter().all(|byte| *byte == 0));
        assert!(fixed_id::<4>("toolong").is_err());
        assert!(fixed_id::<8>("Bad_ID").is_err());
    }

    #[test]
    fn signing_seed_parser_requires_exact_hex() {
        assert!(parse_hex_32(&"00".repeat(32)).is_ok());
        assert!(parse_hex_32("00").is_err());
        assert!(parse_hex_32(&"zz".repeat(32)).is_err());
    }
}
