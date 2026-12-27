use std::{env, fs, path::{Path, PathBuf}};
use lunar_board_config::BoardProfile;

const REQUIRED_ACK: &str = "I_UNDERSTAND_IRREVERSIBLE_ESP32_EFUSE_BURNS";

fn setting<'a>(content: &'a str, wanted_section: &str, wanted_key: &str) -> Option<&'a str> {
    let mut section = "";
    for raw in content.lines() {
        let line = raw.split('#').next()?.trim();
        if line.is_empty() { continue; }
        if line.starts_with('[') && line.ends_with(']') {
            section = &line[1..line.len() - 1];
            continue;
        }
        let (key, value) = line.split_once('=')?;
        if section == wanted_section && key.trim() == wanted_key {
            return Some(value.trim().trim_matches('"'));
        }
    }
    None
}

fn generate_board_profile(profile_source: &str, profile_path: &Path, chip: &str) {
    println!("cargo:rerun-if-changed={}", profile_path.display());
    let parsed: toml::Value = toml::from_str(profile_source).expect("invalid board profile TOML");
    assert_eq!(
        parsed.get("chip").and_then(toml::Value::as_str),
        Some(chip),
        "Selected chip feature does not match board profile"
    );

    // Every chip profile is validated against its declared partition CSV. Keeping
    // this path shared prevents emulator targets from silently generating an
    // empty expected-partition list and bypassing profile/flash-layout checks.
    let table_path = PathBuf::from(parsed.get("partition_table")
        .and_then(toml::Value::as_str).expect("profile missing partition_table"));
    println!("cargo:rerun-if-changed={}", table_path.display());
    let csv = fs::read_to_string(&table_path)
        .unwrap_or_else(|error| panic!("Cannot read board partition table {}: {error}", table_path.display()));
    let model = BoardProfile::parse(profile_source, &csv)
        .unwrap_or_else(|error| panic!("Invalid board profile/partition table: {error}"));
    let (id, config_offset, config_size, legacy_offset, legacy_record_offset,
        product, board, layout, product_id_bytes, board_id_bytes, layout_id_bytes, hardware_min, hardware_max, hardware_verified,
        family, variant, revision_min, revision_max, flash, bootloader, channel,
        chip_id, app_size, partitions) = (
        model.string("id").unwrap().to_owned(),
        model.number("config_offset").unwrap(),
        model.number("config_partition_bytes").unwrap(),
        model.number("legacy_partition_offset").unwrap(),
        model.number("legacy_config_offset").unwrap(),
        model.string("product_id").unwrap().to_owned(),
        model.string("board_id").unwrap().to_owned(),
        model.string("flash_layout_id").unwrap().to_owned(),
        model.identity_id("product_id").unwrap(),
        model.identity_id("board_id").unwrap(),
        model.identity_id("flash_layout_id").unwrap(),
        model.number("hardware_revision_min").unwrap() as u16,
        model.number("hardware_revision_max").unwrap() as u16,
        model.boolean_or_false("hardware_revision_verified").unwrap(),
        model.number("mcu_family_id").unwrap() as u8,
        model.number("mcu_variant_id").unwrap() as u16,
        model.number("mcu_revision_min").unwrap() as u16,
        model.number("mcu_revision_max").unwrap() as u16,
        model.number("flash_bytes").unwrap(),
        model.number("bootloader_abi").unwrap() as u16,
        model.string("release_channel").unwrap().to_owned(),
        model.number("chip_id").unwrap() as u16,
        model.number("app_partition_bytes").unwrap(),
        model.partitions().to_vec(),
    );

    let partition_constants = partitions.iter().map(|partition| format!(
        "    ExpectedPartition {{ label: {:?}, raw_type: {}, raw_subtype: {}, offset: {}, size: {} }},\n",
        partition.name, partition.raw_type, partition.raw_subtype, partition.offset, partition.size
    )).collect::<String>();

    let generated = format!(
        "pub const PROFILE_ID: &str = {id:?};\n\
         pub const CONFIG_PARTITION_OFFSET: u32 = {config_offset};\n\
         pub const CONFIG_PARTITION_SIZE: u32 = {config_size};\n\
         pub const LEGACY_CONFIG_OFFSET: u32 = {legacy_record_offset};\n\
         pub const LEGACY_PARTITION_OFFSET: u32 = {legacy_offset};\n\
         pub const PRODUCT_ID: &str = {product:?};\n\
         pub const BOARD_ID: &str = {board:?};\n\
         pub const FLASH_LAYOUT_ID: &str = {layout:?};\n\
         pub const PRODUCT_ID_BYTES: [u8; 16] = {product_id_bytes:?};\n\
         pub const BOARD_ID_BYTES: [u8; 16] = {board_id_bytes:?};\n\
         pub const FLASH_LAYOUT_ID_BYTES: [u8; 16] = {layout_id_bytes:?};\n\
         pub const HARDWARE_REVISION_MIN: u16 = {hardware_min};\n\
         pub const HARDWARE_REVISION_MAX: u16 = {hardware_max};\n\
         pub const HARDWARE_REVISION_VERIFIED: bool = {hardware_verified};\n\
         pub const MCU_FAMILY_ID: u8 = {family};\n\
         pub const MCU_VARIANT_ID: u16 = {variant};\n\
         pub const MCU_REVISION_MIN: u16 = {revision_min};\n\
         pub const MCU_REVISION_MAX: u16 = {revision_max};\n\
         pub const FLASH_BYTES: u32 = {flash};\n\
         pub const APP_PARTITION_BYTES: u32 = {app_size};\n\
         pub const BOOTLOADER_ABI: u16 = {bootloader};\n\
         pub const RELEASE_CHANNEL: &str = {channel:?};\n\
         pub const ESP_IMAGE_CHIP_ID: u16 = {chip_id};\n\
         #[derive(Clone, Copy)] pub struct ExpectedPartition {{ pub label: &'static str, pub raw_type: u8, pub raw_subtype: u8, pub offset: u32, pub size: u32 }}\n\
         pub const EXPECTED_PARTITIONS: &[ExpectedPartition] = &[\n{partition_constants}];\n"
    );
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR missing"));
    fs::write(out.join("board_profile.rs"), generated).expect("Cannot write generated board profile");
}

fn parse_build_version(value: &str, name: &str) -> u32 {
    let parsed = if let Some(hex) = value.strip_prefix("0x") {
        u32::from_str_radix(hex, 16)
    } else {
        value.parse::<u32>()
    };
    parsed.unwrap_or_else(|_| panic!("{name} must be an unsigned integer"))
}

fn generate_ota_build_identity() {
    println!("cargo:rerun-if-env-changed=LUNAR_FIRMWARE_VERSION");
    println!("cargo:rerun-if-env-changed=LUNAR_SECURITY_VERSION");
    let firmware_input = env::var("LUNAR_FIRMWARE_VERSION").unwrap_or_else(|_| "1".into());
    let security_input = env::var("LUNAR_SECURITY_VERSION").unwrap_or_else(|_| "0".into());
    let firmware_number = parse_build_version(&firmware_input, "LUNAR_FIRMWARE_VERSION");
    let security_number = parse_build_version(&security_input, "LUNAR_SECURITY_VERSION");
    assert!(firmware_number > 0, "LUNAR_FIRMWARE_VERSION must be nonzero");
    println!("cargo:rustc-env=LUNAR_FIRMWARE_VERSION_STR={firmware_number}");
    let generated = format!(
        "pub const LUNAR_FIRMWARE_VERSION: u32 = {firmware_number};\npub const LUNAR_SECURITY_VERSION: u32 = {security_number};\n"
    );
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR missing"));
    fs::write(out.join("ota_build_identity.rs"), generated)
        .expect("Cannot write OTA build identity");
}

fn main() {
    generate_ota_build_identity();
    let policy_path = PathBuf::from("security/efuse-policy.toml");
    println!("cargo:rerun-if-changed={}", policy_path.display());
    println!("cargo:rerun-if-env-changed=LUNAR_CONFIRM_PHYSICAL_EFUSE_BURNS");

    let policy = fs::read_to_string(&policy_path)
        .unwrap_or_else(|error| panic!("Cannot read eFuse safety policy: {error}"));
    let physical_enabled = setting(&policy, "physical", "burns_enabled")
        .expect("eFuse policy must define [physical].burns_enabled")
        .parse::<bool>().expect("[physical].burns_enabled must be true or false");
    let emulator_enabled = setting(&policy, "emulator", "model_enabled")
        .expect("eFuse policy must define [emulator].model_enabled")
        .parse::<bool>().expect("[emulator].model_enabled must be true or false");
    assert!(emulator_enabled, "The software eFuse model must remain enabled for validation");

    let physical_feature = env::var_os("CARGO_FEATURE_PHYSICAL_EFUSE_PROVISIONING").is_some();
    let emulator_feature = env::var_os("CARGO_FEATURE_EFUSE_EMULATOR_MODEL").is_some();
    let acknowledgement = env::var("LUNAR_CONFIRM_PHYSICAL_EFUSE_BURNS").ok();
    assert!(!(physical_feature && emulator_feature),
        "Physical eFuse provisioning and the software emulator model are mutually exclusive");
    if physical_feature {
        assert!(physical_enabled, "BLOCKED: physical eFuse burns are disabled by security/efuse-policy.toml");
        assert_eq!(acknowledgement.as_deref(), Some(REQUIRED_ACK),
            "BLOCKED: physical eFuse builds require LUNAR_CONFIRM_PHYSICAL_EFUSE_BURNS={REQUIRED_ACK}");
        panic!("BLOCKED: this revision intentionally contains no physical eFuse burn implementation");
    } else {
        assert!(acknowledgement.is_none(),
            "Refusing an eFuse acknowledgement when the physical provisioning feature is not enabled");
    }

    let chip_esp32 = env::var_os("CARGO_FEATURE_CHIP_ESP32").is_some();
    let chip_esp32s3 = env::var_os("CARGO_FEATURE_CHIP_ESP32S3").is_some();
    assert!(chip_esp32 ^ chip_esp32s3, "Select exactly one chip feature");
    let (chip, profile_name) = if chip_esp32 {
        ("esp32", "esp32-prototype.toml")
    } else {
        ("esp32s3", "esp32s3-emulator.toml")
    };
    let profile_path = PathBuf::from("boards/profiles").join(profile_name);
    let profile = fs::read_to_string(&profile_path)
        .unwrap_or_else(|error| panic!("Cannot read board profile {}: {error}", profile_path.display()));
    generate_board_profile(&profile, &profile_path, chip);
}
