# 4 MiB flash layout and NVS partition proposal

**Status:** provisional partition candidate applied to CI build; not flashed to hardware or production-qualified  
**Target:** classic ESP32, 4 MiB flash, ESP-IDF v6.1.1  
**Branch:** `esp-idf/rebuild`

## 1. Decision summary

Keep both 1700 KiB OTA application slots. Add a distinct product NVS partition and reserve the NVS encryption-key partition required by the ESP32 v6.1.1 NVS encryption scheme. Retain the existing default NVS partition for framework/system-owned data.

The proposed geometry is:

| Name | Type/subtype | Offset | Size | Purpose |
|---|---|---:|---:|---|
| `nvs` | data/nvs | `0x11000` | 24 KiB | ESP-IDF/system-owned NVS |
| `otadata` | data/ota | `0x17000` | 8 KiB | OTA slot selection |
| `phy_init` | data/phy | `0x19000` | 4 KiB | PHY initialization data |
| `ota_0` | app/ota_0 | `0x20000` | 1700 KiB | OTA application slot A |
| `ota_1` | app/ota_1 | `0x1D0000` | 1700 KiB | OTA application slot B |
| `nvs_product` | data/nvs | `0x379000` | 32 KiB | Customer settings, credentials and ownership metadata |
| `nvs_keys` | data/nvs_keys, encrypted | `0x381000` | 4 KiB | NVS XTS key material, protected by Flash Encryption |

The highest assigned address is `0x382000`. This leaves `0x7E000` (504 KiB) unallocated at the end of the 4 MiB flash. Keep this as explicit growth/recovery margin until actual application and data measurements justify allocating it. Do not silently enlarge either OTA slot or consume the reserve.

This proposal preserves the existing OTA slot offsets and sizes. It does not add a factory application, shrink the OTA slots, or change the partition-table offset.

## 2. Why two NVS data partitions

The default `nvs` partition remains the ESP-IDF/system store. The `nvs_product` partition is exclusively owned by the product configuration layer. This avoids coupling customer-data capacity and schema migration to framework-owned records.

The product store should contain only bounded, versioned records:
- one active Wi-Fi credential record;
- approved customer preferences;
- pairing/ownership metadata;
- schema version and migration metadata.

Do not persist telemetry, frequent counters, connection state or logs. Use RAM for volatile state. The Wi-Fi driver must use RAM storage if the product configuration layer is to remain the sole durable owner of customer credentials; verify the exact initialization order and behavior in the pinned ESP-IDF release before implementation.

A 32 KiB product partition is a starting capacity candidate, not a final guarantee. Validate it against encoded maximum record sizes, NVS page/entry overhead, encryption, simultaneous old/new values during replacement, and at least one schema migration. Increase it only from measured requirements.

## 3. ESP32 NVS encryption constraint

The ESP-IDF v6.1.1 ESP32 NVS Encryption guide documents the Flash-Encryption-based key-protection scheme:
- NVS entries are encrypted using XTS-AES.
- The NVS encryption keys are stored in a separate `nvs_keys` partition.
- The `nvs_keys` partition must be 4 KiB and marked `encrypted`.
- Flash Encryption protects that key partition; therefore Flash Encryption is a prerequisite for this documented scheme.
- The same key material can be used to initialize a custom encrypted NVS partition with `nvs_flash_secure_init_partition()`.

This means the current statement “enable NVS encryption later” cannot be treated as an isolated NVS configuration toggle. For this classic ESP32 target, the production data-at-rest design must include Flash Encryption, NVS encryption, Secure Boot v2, signing, key provisioning, first-boot behavior, service/recovery and RMA as one coordinated manufacturing/security design.

Secure Boot v2 is supported by the prototype's ESP32 revision 3.1. The production signing private key must remain outside the device and outside ordinary CI. OTA images must be signed by the key matching the public-key digest provisioned on the device.

**No security feature is enabled by this proposal.** Do not burn eFuses, enable Flash Encryption, generate production keys, sign production images, lock download/debug modes or flash this layout to hardware as part of the current design work.

## 4. Initialization ownership

When implementation begins, use the native ESP-IDF NVS APIs rather than a custom storage layer:

1. Initialize the default system NVS using the selected v6.1.1 security configuration.
2. Locate the `nvs_product` partition by label.
3. Load the NVS security configuration from the provisioned `nvs_keys` partition.
4. Initialize `nvs_product` using `nvs_flash_secure_init_partition()`.
5. Open product namespaces only after successful initialization and schema validation.

The product configuration component owns product records and credential transactions. ESP-IDF components retain ownership of their own system records. Do not let unrelated components write into the product namespace.

The unencrypted development baseline may reserve these partition entries without activating encryption. That does not provide confidentiality and must never be described as production-secure. Production initialization must fail closed if required encryption/key material is absent or invalid; it must not silently fall back to plaintext storage.

## 5. Capacity and image constraints

The current measured baseline application is small, but it contains no Wi-Fi, HTTP, TLS or product logic. The 1700 KiB OTA slots therefore remain a capacity candidate, not a final promise.

For every firmware build, report:
- unsigned and, when applicable, signed/secure-padded application image size;
- remaining space in the smaller OTA slot;
- bootloader size against the Secure Boot v2 limit;
- exact generated partition geometry;
- NVS partition sizes and the unallocated flash reserve.

The OTA acceptance test must prove that a complete signed candidate fits in either inactive slot, is selected correctly, boots, passes health confirmation and can roll back. Test preservation of both NVS partitions across OTA and rollback.

The current bootloader is measured below the documented 48 KiB Secure Boot v2 ceiling, but Flash Encryption and Secure Boot increase bootloader size. Rebuild and measure with the final security configuration before freezing the partition-table offset or claiming support.

## 6. Required validation before applying this proposal

- Build the custom partition table in CI and decode the generated binary; assert every name, type, subtype, offset, size and flag.
- Assert no overlap, 4 MiB boundary, OTA slot geometry and the 504 KiB unallocated reserve.
- Confirm the `nvs_keys` entry is recognized as subtype `nvs_keys` and carries the `encrypted` flag.
- Build the bootloader with the intended security options in a non-flashing CI configuration and measure its size.
- Test system and product NVS initialization independently.
- Test encrypted custom-partition initialization with test-only keys on disposable hardware only after an explicit hardware-test authorization.
- Perform power-cut, credential replacement, schema migration, capacity and OTA rollback tests.
- Confirm production key custody, per-device provisioning, rework, RMA and recovery before enabling any irreversible security feature.

## 7. References

- [ESP-IDF v6.1.1 NVS encryption (ESP32)](https://docs.espressif.com/projects/esp-idf/en/v6.1.1/esp32/api-reference/storage/nvs_encryption.html)
- [ESP-IDF v6.1.1 Flash Encryption (ESP32)](https://docs.espressif.com/projects/esp-idf/en/v6.1.1/esp32/security/flash-encryption.html)
- [ESP-IDF v6.1.1 Secure Boot v2 (ESP32)](https://docs.espressif.com/projects/esp-idf/en/v6.1.1/esp32/security/secure-boot-v2.html)
- [ESP-IDF v6.1.1 partition tables (ESP32)](https://docs.espressif.com/projects/esp-idf/en/v6.1.1/esp32/api-guides/partition-tables.html)
