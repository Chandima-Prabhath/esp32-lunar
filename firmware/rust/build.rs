use std::{env, fs, path::PathBuf};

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
}
