use std::{fs, path::PathBuf};

#[test]
fn physical_efuse_burns_are_disabled_in_checked_in_policy() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("security/efuse-policy.toml");
    let policy = fs::read_to_string(path).expect("eFuse policy must be checked in");
    assert!(policy.lines().any(|line| line.trim() == "burns_enabled = false"));
    assert!(policy.lines().any(|line| line.trim() == "model_enabled = true"));
}
