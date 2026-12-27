use std::{env, fs, path::{Path, PathBuf}};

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

fn required<'a>(content: &'a str, key: &str) -> &'a str {
    setting(content, "", key).unwrap_or_else(|| panic!("Board profile is missing '{key}'"))
}

fn number(content: &str, key: &str) -> u32 {
    let value = required(content, key);
    if let Some(hex) = value.strip_prefix("0x") {
        u32::from_str_radix(hex, 16).unwrap_or_else(|_| panic!("Invalid hexadecimal profile field '{key}'"))
    } else {
        value.parse().unwrap_or_else(|_| panic!("Invalid numeric profile field '{key}'"))
    }
}

fn validate_partition_table(profile: &str) {
    let flash_bytes = number(profile, "flash_bytes");
    let expected_config_offset = number(profile, "config_offset");
    let expected_config_size = number(profile, "config_partition_bytes");
    let expected_app_size = number(profile, "app_partition_bytes");
    let expected_slots = number(profile, "ota_app_slots") as usize;
    let config_name = required(profile, "config_partition");
    let legacy_name = required(profile, "legacy_partition");
    let legacy_offset = number(profile, "legacy_partition_offset");
    let legacy_size = number(profile, "legacy_partition_bytes");
    let legacy_record_offset = number(profile, "legacy_config_offset");
    let nvs_name = required(profile, "nvs_partition");
    let nvs_offset = number(profile, "nvs_offset");
    let nvs_size = number(profile, "nvs_bytes");
    let table_path = PathBuf::from(required(profile, "partition_table"));
    println!("cargo:rerun-if-changed={}", table_path.display());
    let csv = fs::read_to_string(&table_path)
        .unwrap_or_else(|error| panic!("Cannot read board partition table {}: {error}", table_path.display()));

    let mut regions: Vec<(u32, u32, String)> = Vec::new();
    let mut config = None;
    let mut legacy = None;
    let mut nvs = None;
    let mut ota_slots = Vec::new();
    for (line_number, raw) in csv.lines().enumerate() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() { continue; }
        let fields: Vec<_> = line.split(',').map(str::trim).collect();
        if fields.len() < 5 || fields[0].eq_ignore_ascii_case("name") { continue; }
        let offset = number_field(fields[3], line_number + 1);
        let size = number_field(fields[4], line_number + 1);
        assert!(offset % 0x1000 == 0 && size > 0 && size % 0x1000 == 0,
            "Partition {} is not nonzero and 4 KiB aligned", fields[0]);
        let end = offset.checked_add(size).expect("Partition end overflow");
        assert!(end <= flash_bytes, "Partition {} exceeds profile flash capacity", fields[0]);
        regions.push((offset, end, fields[0].to_string()));
        if fields[0] == config_name {
            config = Some((offset, size));
        }
        if fields[0] == legacy_name {
            legacy = Some((offset, size));
        }
        if fields[0] == nvs_name {
            nvs = Some((offset, size));
        }
        if fields[1] == "app" && (fields[2] == "ota_0" || fields[2] == "ota_1") {
            ota_slots.push(size);
        }
    }
    regions.sort_by_key(|region| region.0);
    for pair in regions.windows(2) {
        assert!(pair[0].1 <= pair[1].0,
            "Partition overlap: {} ends at {:#x}, {} starts at {:#x}",
            pair[0].2, pair[0].1, pair[1].2, pair[1].0);
    }
    assert_eq!(config, Some((expected_config_offset, expected_config_size)),
        "Profile config partition geometry does not match partition CSV");
    assert_eq!(legacy, Some((legacy_offset, legacy_size)),
        "Profile legacy partition geometry does not match partition CSV");
    assert!(legacy_record_offset >= legacy_offset
        && legacy_record_offset.checked_add(128).is_some_and(|end| end <= legacy_offset + legacy_size),
        "Legacy config record must fit inside its dedicated legacy partition");
    assert_eq!(nvs, Some((nvs_offset, nvs_size)),
        "Profile NVS partition geometry does not match partition CSV");
    assert_eq!(ota_slots.len(), expected_slots, "Profile OTA slot count does not match partition CSV");
    assert!(ota_slots.iter().all(|size| *size == expected_app_size),
        "Profile OTA slot size does not match partition CSV");
}

fn number_field(value: &str, line: usize) -> u32 {
    if let Some(hex) = value.strip_prefix("0x") {
        u32::from_str_radix(hex, 16).unwrap_or_else(|_| panic!("Invalid partition offset/size at CSV line {line}"))
    } else {
        value.parse().unwrap_or_else(|_| panic!("Invalid partition offset/size at CSV line {line}"))
    }
}

fn generate_board_profile(profile: &str, profile_path: &Path, chip: &str) {
    println!("cargo:rerun-if-changed={}", profile_path.display());
    assert_eq!(required(profile, "chip"), chip, "Selected chip feature does not match board profile");
    let id = required(profile, "id");
    let config_offset = number(profile, "config_offset");

    let (product, board, layout, hardware_min, hardware_max, family, variant,
        revision_min, revision_max, flash, bootloader, channel, chip_id, legacy_record_offset) = if chip == "esp32" {
        validate_partition_table(profile);
        (
            required(profile, "product_id"),
            required(profile, "board_id"),
            required(profile, "flash_layout_id"),
            number(profile, "hardware_revision_min") as u16,
            number(profile, "hardware_revision_max") as u16,
            number(profile, "mcu_family_id") as u8,
            number(profile, "mcu_variant_id") as u16,
            number(profile, "mcu_revision_min") as u16,
            number(profile, "mcu_revision_max") as u16,
            number(profile, "flash_bytes"),
            number(profile, "bootloader_abi") as u16,
            required(profile, "release_channel"),
            number(profile, "chip_id") as u16,
            number(profile, "legacy_config_offset"),
        )
    } else {
        ("", id, "", 0, 0, 0, 0, 0, 0, 0, 0, "development", 0, 0)
    };

    let generated = format!(
        "pub const PROFILE_ID: &str = {id:?};\n\
         pub const CONFIG_PARTITION_OFFSET: u32 = {config_offset};\n\
         pub const LEGACY_CONFIG_OFFSET: u32 = {legacy_record_offset};\n\
         pub const PRODUCT_ID: &str = {product:?};\n\
         pub const BOARD_ID: &str = {board:?};\n\
         pub const FLASH_LAYOUT_ID: &str = {layout:?};\n\
         pub const HARDWARE_REVISION_MIN: u16 = {hardware_min};\n\
         pub const HARDWARE_REVISION_MAX: u16 = {hardware_max};\n\
         pub const MCU_FAMILY_ID: u8 = {family};\n\
         pub const MCU_VARIANT_ID: u16 = {variant};\n\
         pub const MCU_REVISION_MIN: u16 = {revision_min};\n\
         pub const MCU_REVISION_MAX: u16 = {revision_max};\n\
         pub const FLASH_BYTES: u32 = {flash};\n\
         pub const BOOTLOADER_ABI: u16 = {bootloader};\n\
         pub const RELEASE_CHANNEL: &str = {channel:?};\n\
         pub const ESP_IMAGE_CHIP_ID: u16 = {chip_id};\n"
    );
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR missing"));
    fs::write(out.join("board_profile.rs"), generated).expect("Cannot write generated board profile");
}

fn main() {
    let policy_path = PathBuf::from("security/efuse-policy.toml");
    println!("cargo:rerun-if-changed={}", policy_path.display());
    println!("cargo:rerun-if-env-changed=LUNAR_CONFIRM_PHYSICAL_EFUSE_BURNS");

    let policy = fs::read_to_string(&policy_path)
        .unwrap_or_else(|error| panic!("Cannot read eFuse safety policy: {error}"));
    let physical_enabled = setting(&policy, "physical", "burns_enabled")
        .expect("eFuse policy must define [physical].burns_enabled")
        .parse::<bool>()
        .expect("[physical].burns_enabled must be true or false");
    let emulator_enabled = setting(&policy, "emulator", "model_enabled")
        .expect("eFuse policy must define [emulator].model_enabled")
        .parse::<bool>()
        .expect("[emulator].model_enabled must be true or false");
    assert!(emulator_enabled, "The software eFuse model must remain enabled for validation");

    let physical_feature = env::var_os("CARGO_FEATURE_PHYSICAL_EFUSE_PROVISIONING").is_some();
    let emulator_feature = env::var_os("CARGO_FEATURE_EFUSE_EMULATOR_MODEL").is_some();
    let acknowledgement = env::var("LUNAR_CONFIRM_PHYSICAL_EFUSE_BURNS").ok();

    assert!(
        !(physical_feature && emulator_feature),
        "Physical eFuse provisioning and the software emulator model are mutually exclusive"
    );
    if physical_feature {
        assert!(
            physical_enabled,
            "BLOCKED: physical eFuse burns are disabled by security/efuse-policy.toml"
        );
        assert_eq!(
            acknowledgement.as_deref(),
            Some(REQUIRED_ACK),
            "BLOCKED: physical eFuse builds require LUNAR_CONFIRM_PHYSICAL_EFUSE_BURNS={REQUIRED_ACK}"
        );
        panic!("BLOCKED: this revision intentionally contains no physical eFuse burn implementation");
    } else {
        assert!(
            acknowledgement.is_none(),
            "Refusing an eFuse acknowledgement when the physical provisioning feature is not enabled"
        );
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
