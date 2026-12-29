# Persistent configuration and NVS design

**Status:** bounded credential codec and initial ESP-IDF NVS adapter implemented; hardware power-cut qualification and Wi-Fi integration remain pending  
**Platform:** native ESP-IDF v6.1.1, initial classic ESP32 4 MiB target

## Requirements

- Settings survive ordinary power loss and OTA updates.
- Failed Wi-Fi replacement must not destroy the previous working credentials.
- Interrupted writes must never produce a partially interpreted credential record.
- Unknown/corrupt schema versions must not cause boot loops or silent destructive resets.
- Credentials are never logged or returned through diagnostics/API.
- Persistent writes are infrequent and intentional; NVS is not a telemetry log.
- Secret-at-rest protection is designed with Secure Boot, Flash Encryption and manufacturing key provisioning.

## Partition ownership

Use ESP-IDF NVS; do not build a custom flash journal or filesystem for this small configuration set.

The partition table separates framework/system `nvs` from product-owned `nvs_product`. The product adapter explicitly calls `nvs_flash_init_partition("nvs_product")` and opens the `product` namespace there. It never initializes or erases the default/framework partition.

Both partition sizes remain provisional. Final sizing must include record count, NVS encryption overhead, migration headroom, free-entry reserve and power-cut testing. Do not consume OTA slot margin to enlarge storage without revalidating the complete flash geometry.

## Implemented storage slice

Files:
- `components/product_config/moonlamp_wifi_credential_record.c`: bounded, versioned `MLWC` record codec.
- `components/product_config/moonlamp_product_config_storage.c`: NVS adapter.
- `components/product_config/include/moonlamp_product_config_storage.h`: small storage API.

Behavior:
- `moonlamp_product_config_storage_init()` initializes only `nvs_product`.
- It never auto-erases on `ESP_ERR_NVS_NO_FREE_PAGES`, `ESP_ERR_NVS_NEW_VERSION_FOUND`, corruption or any other error. Errors are surfaced while flash data remains available for diagnosis/recovery.
- One complete encoded credential set is stored as a single blob in namespace `product`, key `wifi_v1`.
- Writes call `nvs_set_blob()`, `nvs_commit()`, then read back and verify the exact bytes and decoded fields.
- Reads query blob length before using a fixed-size buffer; oversized, malformed and unsupported records fail closed.
- A missing namespace/key is a normal no-credentials state. No secret contents are logged.
- Temporary credential buffers are explicitly cleared after use. Callers must serialize access.
- The boot path initializes storage and checks record presence only. It does not start Wi-Fi or write credentials.

The caller must test candidate Wi-Fi credentials (association plus DHCP) before calling the store function. The adapter does not provide an application-wide transaction or rollback after a successful NVS commit. A post-commit verification failure is reported without attempting destructive recovery.

**Development security limitation:** ordinary NVS is unencrypted here. Credentials are plaintext in flash and are not protected against physical flash access. This adapter does not enable NVS encryption, Flash Encryption, Secure Boot, key provisioning, or any eFuse operation.

## Credential record and replacement flow

The codec stores a four-byte magic, format version, explicit SSID/password lengths and raw bytes. It rejects unknown versions, invalid lengths, truncation and trailing bytes. It does not define authentication policy or encryption. Host tests cover round trips, maximum bounds and malformed records with AddressSanitizer and UndefinedBehaviorSanitizer.

Intended replacement flow:
1. Keep candidate credentials in RAM while association and DHCP validation run.
2. If validation succeeds, write the complete candidate as one blob.
3. Commit and read back/validate the stored record.
4. Only then publish the new record as active in the product model.
5. Never persist a candidate that failed validation.

NVS updates are key/value operations, not a general multi-record database transaction. Hardware power-cut tests are required to qualify old-or-new behavior on the pinned ESP-IDF build and target.

## Recovery and migration

- Decode into a temporary structure and validate before publishing.
- Never reinterpret unknown future versions as the current structure.
- Migrate one version at a time with a recoverable write order; retain the old record until the new one is committed and validated.
- Corrupt credentials must lead to a recoverable onboarding path, not a reboot loop or automatic erase.
- Initialization errors must be diagnosed explicitly. Do not call `nvs_flash_erase()` automatically.
- Factory reset must explicitly define which product records are erased and which calibration/manufacturing records are preserved.

## Production security lifecycle

Plain NVS is not a physical-access security boundary. ESP-IDF's documented NVS encryption on classic ESP32 uses XTS-AES and a dedicated `nvs_keys` partition marked `encrypted`; Flash Encryption protects that key partition. Treat NVS encryption, Flash Encryption, Secure Boot v2, signing, per-device provisioning and recovery as one production security design.

Open work:
- select a target-supported NVS encryption scheme;
- design key generation, provisioning, protection and recovery;
- define credential replacement/reset purging requirements;
- define ownership transfer, returned-device and RMA procedures;
- define factory recovery for damaged encryption keys or NVS records.

**No eFuse operation is part of this development phase.** Do not burn eFuses, enable production Flash Encryption, generate/replace production signing keys, or lock debug access.

## Capacity and wear

The 24 KiB system NVS and 32 KiB product NVS partitions are provisional. Before production, count bounded records, include encryption/page-reclaim overhead, ensure space for replacement while old data remains, reserve migration capacity, inspect NVS free entries, and verify OTA preservation. Do not store logs, RSSI samples, uptime ticks or frequent lamp transitions in NVS.

## Acceptance tests still required

| Test | Pass condition |
|---|---|
| Normal reboot | Committed settings and credentials load unchanged |
| Power cut during write | Previous complete value or complete new value; never a partial decoded record |
| Candidate validation failure | Previous committed credential record remains unchanged |
| Power cut during candidate validation | Old committed credentials are used after reboot |
| Power cut during NVS commit | Device recovers without boot loop; record selection is deterministic |
| Unknown/corrupt record | No destructive erase; recoverable behavior |
| OTA update/rollback | Product configuration remains intact |
| Capacity stress | Worst-case records and one migration fit with free-entry reserve |
| Wear policy | No high-frequency writes in normal operation |
| Secret audit | No credentials or ownership secrets in logs/API/errors |

Software-only tests cannot prove flash behavior. Run controlled hardware power-cut tests at each write boundary before qualification.

## Official references

- [ESP-IDF v6.1.1 NVS library (ESP32)](https://docs.espressif.com/projects/esp-idf/en/v6.1.1/esp32/api-reference/storage/nvs_flash.html)
- [ESP-IDF v6.1.1 NVS encryption (ESP32)](https://docs.espressif.com/projects/esp-idf/en/v6.1.1/esp32/api-reference/storage/nvs_encryption.html)
- [ESP-IDF v6.1.1 partition tables (ESP32)](https://docs.espressif.com/projects/esp-idf/en/v6.1.1/esp32/api-guides/partition-tables.html)
