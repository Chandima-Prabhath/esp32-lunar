//! Canonical parser and validator for board profiles and partition maps.
//! Shared by build scripts and release tooling to prevent configuration drift.

use std::collections::BTreeSet;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Partition {
    pub name: String,
    pub raw_type: u8,
    pub raw_subtype: u8,
    pub offset: u32,
    pub size: u32,
}

#[derive(Clone, Debug)]
pub struct BoardProfile {
    values: toml::Table,
    partitions: Vec<Partition>,
}

impl BoardProfile {
    pub fn parse(profile_source: &str, partition_source: &str) -> Result<Self, String> {
        let parsed: toml::Value = toml::from_str(profile_source)
            .map_err(|error| format!("invalid board profile TOML: {error}"))?;
        let values = parsed.as_table().cloned()
            .ok_or_else(|| "board profile root must be a TOML table".to_string())?;

        let flash_bytes = value_u32(&values, "flash_bytes")?;
        let mut reader = csv::ReaderBuilder::new()
            .has_headers(false)
            .comment(Some(b'#'))
            .trim(csv::Trim::All)
            .flexible(false)
            .from_reader(partition_source.as_bytes());
        let mut partitions = Vec::new();
        let mut names = BTreeSet::new();

        for (index, record) in reader.records().enumerate() {
            let record = record.map_err(|error| format!("invalid partition CSV record {}: {error}", index + 1))?;
            // ESP-IDF partition CSVs commonly comment out their header row;
            // accept an ordinary uncommented header too.
            if record.get(0).is_some_and(|field| field.eq_ignore_ascii_case("name")) {
                continue;
            }
            if record.len() != 6 {
                return Err(format!("partition CSV record {} must have six columns", index + 2));
            }
            let name = record[0].to_string();
            if name.is_empty() || !names.insert(name.clone()) {
                return Err(format!("partition name is empty or duplicated: {name}"));
            }
            let (raw_type, raw_subtype) = parse_partition_type(&record[1], &record[2])
                .ok_or_else(|| format!("unsupported partition type/subtype for {name}: {}/{}", &record[1], &record[2]))?;
            let offset = parse_number(&record[3], &format!("{name} offset"))?;
            let size = parse_number(&record[4], &format!("{name} size"))?;
            let end = offset.checked_add(size).ok_or_else(|| format!("partition {name} range overflows"))?;
            if size == 0 || offset % 0x1000 != 0 || size % 0x1000 != 0 || end > flash_bytes {
                return Err(format!("partition {name} has invalid alignment, size, or flash bounds"));
            }
            if raw_type == 0 && (offset % 0x10000 != 0 || size % 0x10000 != 0) {
                return Err(format!("application partition {name} must be 64 KiB aligned"));
            }
            partitions.push(Partition { name, raw_type, raw_subtype, offset, size });
        }

        if partitions.is_empty() {
            return Err("partition table contains no partitions".into());
        }
        let mut ordered: Vec<&Partition> = partitions.iter().collect();
        ordered.sort_by_key(|partition| partition.offset);
        for pair in ordered.windows(2) {
            let end = pair[0].offset.checked_add(pair[0].size)
                .ok_or_else(|| format!("partition {} range overflows", pair[0].name))?;
            if end > pair[1].offset {
                return Err(format!("partition overlap: {} and {}", pair[0].name, pair[1].name));
            }
        }

        let result = Self { values, partitions };
        result.validate_profile_geometry()?;
        Ok(result)
    }

    pub fn string(&self, key: &str) -> Result<&str, String> {
        self.values.get(key).and_then(toml::Value::as_str)
            .ok_or_else(|| format!("board profile is missing string field '{key}'"))
    }

    pub fn number(&self, key: &str) -> Result<u32, String> {
        value_u32(&self.values, key)
    }

    pub fn boolean_or_false(&self, key: &str) -> Result<bool, String> {
        match self.values.get(key) {
            None => Ok(false),
            Some(value) => value.as_bool()
                .ok_or_else(|| format!("board profile field '{key}' must be boolean")),
        }
    }

    pub fn partitions(&self) -> &[Partition] {
        &self.partitions
    }

    /// Derive a versioned fixed-size binary ID from a full human-readable
    /// profile name. The key is part of the hash domain to prevent substitution.
    pub fn identity_id(&self, key: &str) -> Result<[u8; 16], String> {
        let value = self.string(key)?;
        let mut canonical = Vec::with_capacity(32 + key.len() + value.len());
        canonical.extend_from_slice(b"MOONLAMP-DEVICE-ID-V1\0");
        canonical.extend_from_slice(key.as_bytes());
        canonical.push(0);
        canonical.extend_from_slice(value.as_bytes());
        let digest = lunar_core::crypto::sha256(&canonical);
        let mut identifier = [0u8; 16];
        identifier[0] = 1;
        identifier[1..].copy_from_slice(&digest[..15]);
        Ok(identifier)
    }

    fn validate_profile_geometry(&self) -> Result<(), String> {
        for key in ["id", "chip", "product_id", "board_id", "flash_layout_id",
            "config_partition", "legacy_partition", "nvs_partition", "partition_table", "release_channel"] {
            self.string(key)?;
        }

        // Full names remain readable in the profile; only versioned 128-bit
        // hashes are serialized into signed manifests.
        for key in ["product_id", "board_id", "flash_layout_id"] {
            let value = self.string(key)?;
            if value.is_empty() || value.len() > 64
                || !value.bytes().all(|byte| byte.is_ascii_lowercase()
                    || byte.is_ascii_digit() || byte == b'-')
            {
                return Err(format!(
                    "board profile field '{key}' must be 1..=64 lowercase ASCII letters, digits, or hyphens (got {} bytes)",
                    value.len()
                ));
            }
        }
        let product_id = self.identity_id("product_id")?;
        let board_id = self.identity_id("board_id")?;
        let layout_id = self.identity_id("flash_layout_id")?;
        if product_id == board_id || product_id == layout_id || board_id == layout_id {
            return Err("binary profile identity hash collision detected".into());
        }
        for key in ["hardware_revision_min", "hardware_revision_max", "mcu_family_id",
            "mcu_variant_id", "mcu_revision_min", "mcu_revision_max", "flash_bytes",
            "config_offset", "config_partition_bytes", "legacy_partition_offset",
            "legacy_partition_bytes", "legacy_config_offset", "nvs_offset", "nvs_bytes",
            "app_partition_bytes", "ota_app_slots", "bootloader_abi", "chip_id"] {
            self.number(key)?;
        }

        // The firmware build script and release packager serialize these
        // profile values into narrower integer fields. Reject overflow before
        // either consumer can silently truncate a board identity.
        for (key, maximum) in [
            ("mcu_family_id", u8::MAX as u32),
            ("mcu_variant_id", u16::MAX as u32),
            ("hardware_revision_min", u16::MAX as u32),
            ("hardware_revision_max", u16::MAX as u32),
            ("mcu_revision_min", u16::MAX as u32),
            ("mcu_revision_max", u16::MAX as u32),
            ("bootloader_abi", u16::MAX as u32),
            ("chip_id", u16::MAX as u32),
        ] {
            let value = self.number(key)?;
            if value > maximum {
                return Err(format!("board profile field '{key}' exceeds its encoded integer width"));
            }
        }
        if self.number("mcu_family_id")? == 0 || self.number("bootloader_abi")? == 0 {
            return Err("board profile MCU family and bootloader ABI must be nonzero".into());
        }
        if self.number("hardware_revision_max")? < self.number("hardware_revision_min")?
            || self.number("mcu_revision_max")? < self.number("mcu_revision_min")? {
            return Err("board profile hardware/silicon revision range is inverted".into());
        }

        let config = self.find_named(self.string("config_partition")?)?;
        let legacy = self.find_named(self.string("legacy_partition")?)?;
        let nvs = self.find_named(self.string("nvs_partition")?)?;
        if (config.offset, config.size) != (self.number("config_offset")?, self.number("config_partition_bytes")?) {
            return Err("profile configuration partition geometry does not match CSV".into());
        }
        if (legacy.offset, legacy.size) != (self.number("legacy_partition_offset")?, self.number("legacy_partition_bytes")?) {
            return Err("profile legacy partition geometry does not match CSV".into());
        }
        if (nvs.offset, nvs.size) != (self.number("nvs_offset")?, self.number("nvs_bytes")?) {
            return Err("profile NVS partition geometry does not match CSV".into());
        }
        let legacy_record = self.number("legacy_config_offset")?;
        let legacy_end = legacy.offset.checked_add(legacy.size).ok_or("legacy partition range overflow")?;
        if legacy_record < legacy.offset || legacy_record.checked_add(128).is_none_or(|end| end > legacy_end) {
            return Err("legacy configuration record does not fit its partition".into());
        }
        let app_size = self.number("app_partition_bytes")?;
        let ota_slots = self.partitions.iter()
            .filter(|partition| partition.raw_type == 0 && matches!(partition.raw_subtype, 0x10 | 0x11))
            .collect::<Vec<_>>();
        if ota_slots.len() != self.number("ota_app_slots")? as usize
            || ota_slots.iter().any(|partition| partition.size != app_size) {
            return Err("profile OTA slot count/size does not match partition CSV".into());
        }
        Ok(())
    }

    fn find_named(&self, name: &str) -> Result<&Partition, String> {
        self.partitions.iter().find(|partition| partition.name == name)
            .ok_or_else(|| format!("partition table is missing '{name}'"))
    }
}

fn value_u32(values: &toml::Table, key: &str) -> Result<u32, String> {
    let value = values.get(key).and_then(toml::Value::as_integer)
        .ok_or_else(|| format!("board profile is missing integer field '{key}'"))?;
    u32::try_from(value).map_err(|_| format!("board profile field '{key}' is outside u32"))
}

fn parse_number(value: &str, label: &str) -> Result<u32, String> {
    let parsed = if let Some(hex) = value.strip_prefix("0x").or_else(|| value.strip_prefix("0X")) {
        u32::from_str_radix(hex, 16)
    } else { value.parse() };
    parsed.map_err(|_| format!("invalid {label}: {value}"))
}

fn parse_partition_type(kind: &str, subtype: &str) -> Option<(u8, u8)> {
    match kind {
        "app" => Some((0, match subtype { "factory" => 0x00, "ota_0" => 0x10, "ota_1" => 0x11, _ => return None })),
        "data" => Some((1, match subtype { "ota" => 0x00, "phy" => 0x01, "nvs" => 0x02, "undefined" => 0x06, _ => return None })),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const PROFILE: &str = r#"
id = "test"
chip = "esp32"
product_id = "moonlamp"
board_id = "board-a"
flash_layout_id = "layout-a"
config_partition = "config"
config_offset = 0x320000
config_partition_bytes = 0x10000
legacy_partition = "legacy"
legacy_partition_offset = 0x9000
legacy_partition_bytes = 0x6000
legacy_config_offset = 0xA000
nvs_partition = "nvs"
nvs_offset = 0x330000
nvs_bytes = 0x10000
partition_table = "partitions.csv"
release_channel = "development"
hardware_revision_min = 0
hardware_revision_max = 0
mcu_family_id = 1
mcu_variant_id = 1
mcu_revision_min = 300
mcu_revision_max = 301
flash_bytes = 0x400000
app_partition_bytes = 0x100000
ota_app_slots = 2
bootloader_abi = 2
chip_id = 0
"#;
    const CSV: &str = "name,type,subtype,offset,size,flags\nlegacy,data,undefined,0x9000,0x6000,\nfactory,app,factory,0x20000,0x100000,\nota_0,app,ota_0,0x120000,0x100000,\nota_1,app,ota_1,0x220000,0x100000,\nconfig,data,undefined,0x320000,0x10000,\nnvs,data,nvs,0x330000,0x10000,\n";

    #[test]
    fn parses_complete_profile() {
        let profile = BoardProfile::parse(PROFILE, CSV).unwrap();
        assert_eq!(profile.string("board_id"), Ok("board-a"));
        assert_eq!(profile.number("flash_bytes"), Ok(4 * 1024 * 1024));
        assert_eq!(profile.partitions().len(), 6);
    }
    #[test]
    fn derives_stable_versioned_ids_without_truncating_profile_names() {
        let long_layout = PROFILE.replace("layout-a", "layout-identifier-longer-than-sixteen");
        let profile = BoardProfile::parse(&long_layout, CSV).unwrap();
        let first = profile.identity_id("flash_layout_id").unwrap();
        assert_eq!(first, profile.identity_id("flash_layout_id").unwrap());
        assert_eq!(first[0], 1);
        assert_ne!(first, profile.identity_id("board_id").unwrap());
        let changed = BoardProfile::parse(
            &long_layout.replace("layout-identifier-longer-than-sixteen", "another-layout-id"), CSV
        ).unwrap();
        assert_ne!(first, changed.identity_id("flash_layout_id").unwrap());
        let invalid_board = PROFILE.replace("board-a", "Board_A");
        assert!(BoardProfile::parse(&invalid_board, CSV).unwrap_err().contains("board_id"));
    }

    #[test]
    fn canonical_esp32_profiles_fit_signed_manifest_fields_and_partition_geometry() {
        const PARTITIONS: &str = include_str!("../../../boards/partitions/esp32-4mb.csv");
        const PROFILES: &[(&str, &str)] = &[
            ("classic ESP32", include_str!("../../../boards/profiles/esp32-prototype.toml")),
            ("ESP32-S3 emulator", include_str!("../../../boards/profiles/esp32s3-emulator.toml")),
        ];
        for (name, profile) in PROFILES {
            let parsed = BoardProfile::parse(profile, PARTITIONS)
                .unwrap_or_else(|error| panic!("{name} profile is not release-manifest compatible: {error}"));
            if *name == "classic ESP32" {
                assert_eq!(parsed.string("flash_layout_id"), Ok("lunar-esp32-idf-v1"));
                assert_eq!(parsed.identity_id("flash_layout_id").unwrap()[0], 1);
            }
        }
    }

    #[test]
    fn rejects_profile_integer_overflow_and_inverted_revision_ranges() {
        let overflow = PROFILE.replace("mcu_variant_id = 1", "mcu_variant_id = 65536");
        assert!(BoardProfile::parse(&overflow, CSV).unwrap_err().contains("mcu_variant_id"));
        let inverted = PROFILE.replace("mcu_revision_min = 300", "mcu_revision_min = 302");
        assert!(BoardProfile::parse(&inverted, CSV).unwrap_err().contains("range is inverted"));
    }

    #[test]
    fn rejects_overlap_and_duplicate_names() {
        let overlap = CSV.replace("0x220000,0x100000", "0x210000,0x100000");
        assert!(BoardProfile::parse(PROFILE, &overlap).is_err());
        let duplicate = CSV.replace("ota_1,app,ota_1", "ota_0,app,ota_1");
        assert!(BoardProfile::parse(PROFILE, &duplicate).is_err());
    }
    #[test]
    fn rejects_profile_csv_drift_and_flash_overflow() {
        let drift = CSV.replace("0x320000,0x10000", "0x310000,0x10000");
        assert!(BoardProfile::parse(PROFILE, &drift).is_err());
        let overflow = CSV.replace("0x330000,0x10000", "0x3F0000,0x20000");
        assert!(BoardProfile::parse(PROFILE, &overflow).is_err());
    }
}
