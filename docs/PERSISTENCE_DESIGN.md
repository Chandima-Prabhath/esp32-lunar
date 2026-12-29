# Persistent configuration and NVS design

**Status:** credential-record format implemented and host-tested; NVS persistence and Wi-Fi integration not started  
**Platform:** native ESP-IDF v6.1.1, initial classic ESP32 4 MiB target  
**Scope:** customer settings, Wi-Fi credentials, pairing metadata, schema migration and power-loss behavior  
**Dependencies:** connectivity, local-control ownership and production security decisions

## 1. Requirements

- Customer settings survive ordinary power loss and OTA updates.
- A failed Wi-Fi credential replacement never destroys the previous working credentials.
- An interrupted write leaves either the previous complete value or the new complete value, never a partially interpreted configuration.
- Unknown or corrupt schema versions do not cause boot loops or silent destructive resets.
- Credentials are never logged or returned through diagnostics/API.
- Persistent writes are infrequent and intentional; NVS is not a telemetry log.
- Secret-at-rest protection is designed together with Secure Boot, Flash Encryption and manufacturing key provisioning.

## 2. Use native NVS, but separate component data from product data

Use ESP-IDF NVS APIs. Do not implement a custom flash journal or filesystem for a small set of settings.

Important ESP-IDF behavior:
- NVS is designed for key/value configuration, has wear levelling and is designed to tolerate power loss during writes. If power is lost while a key/value pair is being written, the new pair may be lost while prior committed data remains available.
- NVS updates write the new value before reclaiming the old value; enough free space for the new value is therefore required.
- NVS is best suited to relatively small, infrequently updated configuration, not continuously growing logs.
- The default NVS partition may also be used by ESP-IDF components, including Wi-Fi when its flash storage mode is selected. Espressif recommends a separate partition for application data to avoid conflicts and allow sizing by workload.

The current partition candidate has a 24 KiB `nvs` partition. Do not assume this is the final home for all product settings, Wi-Fi credentials, pairing data and framework component data. Before implementing persistence, revise the partition proposal to distinguish:
- **system NVS:** ESP-IDF/framework-owned data and any required calibration/configuration;
- **product NVS:** customer settings, credential record, ownership metadata and schema version.

A separate product NVS partition is the recommended direction. Its size must be based on actual record count, NVS encryption overhead, migration headroom and power-cut testing. Do not freeze an arbitrary size or silently consume the OTA slot margin.

## 3. Proposed logical schema

Use short NVS namespace/key names within ESP-IDF limits. Keep schema versioning explicit.

The first implementation slice is `firmware/esp-idf/components/product_config/moonlamp_wifi_credential_record.c`. It encodes a single bounded record with a four-byte magic, format version, explicit SSID/password byte lengths and raw bytes. The codec rejects unknown versions, invalid lengths, truncation and trailing bytes. It deliberately does not decide whether open networks or particular authentication modes are allowed. It is not encryption, authentication, persistence or a credential policy. Host tests exercise round trips, maximum bounds and malformed records under AddressSanitizer and UndefinedBehaviorSanitizer.

| Logical record | Contents | Write frequency |
|---|---|---|
| Product schema | Schema version and migration marker | On migration only |
| Network config | One bounded record containing SSID, password, auth policy and record version | On successful onboarding/replacement |
| Product preferences | Only approved customer settings, versioned | On customer change |
| Ownership | Pairing/owner verifier and credential generation | On pairing, rotation or reset |
| Diagnostics summary | Reset counters/selected fault counters only if justified | Bounded and infrequent |

Do not persist volatile connection state, RSSI samples, periodic uptime, request logs or every lamp transition. Those belong in RAM/diagnostic counters unless a product requirement justifies persistence.

For network credentials, prefer one versioned bounded record rather than separate independently updated SSID and password keys. This makes the credential set a single logical update. Validate length and schema before writing; never log its contents.

## 4. Credential replacement transaction

The connectivity design requires candidate credentials to be tested before replacing the active set. Persistence must preserve that guarantee:

1. Keep candidate credentials in RAM while association and DHCP validation run.
2. On success, write the complete new credential record under one versioned NVS key and call `nvs_commit`.
3. Check the write/commit result and read back/validate the stored record before reporting success.
4. Only then treat the new record as active in RAM and retire any obsolete metadata.
5. On failure before commit, keep the old record unchanged.
6. On reboot during candidate validation, the old committed record remains authoritative.
7. On reboot during the NVS update, NVS recovery should expose the prior valid record or the complete new record according to NVS's documented power-loss guarantees; validate this on the pinned ESP-IDF build and hardware.

Avoid a multi-key pseudo-transaction where SSID, password and active-generation marker can be updated independently without a recovery protocol. NVS provides power-loss-safe key/value updates, not a general multi-record database transaction.

## 5. Schema migration and corruption recovery

- Every persisted record has a version and bounded length.
- Decode into a temporary structure, validate all fields, then publish it to the product model.
- Never reinterpret unknown future versions as the current structure.
- Migrate one version at a time with a recoverable write order. Keep the old record until the new version is committed and validated.
- If one non-secret preference record is invalid, default that preference without discarding valid network credentials.
- If the active credential record is corrupt or unreadable, enter a recoverable onboarding path; do not loop rebooting or erase unrelated settings.
- Treat NVS initialization errors deliberately. Do not automatically erase the whole NVS partition on every error; distinguish known recoverable no-free-pages/version cases from unexpected corruption and preserve diagnostics.
- Factory reset must explicitly define which namespaces/records are erased, how ownership is revoked, and whether calibration/manufacturing data is preserved.

## 6. Secret protection and lifecycle

Plain NVS is not a security boundary against someone with physical access to the flash chip. On classic ESP32 with ESP-IDF v6.1.1, the documented NVS encryption scheme encrypts entries with XTS-AES and stores the encryption/tweak keys in a dedicated 4 KiB `nvs_keys` partition marked `encrypted`. Flash Encryption protects that key partition, so Flash Encryption is a prerequisite for this documented scheme. The same key configuration can initialize a custom encrypted product NVS partition using `nvs_flash_secure_init_partition()`. Treat NVS encryption, Flash Encryption, Secure Boot v2, signing, per-device provisioning and recovery as one production security design. See [4 MiB flash layout and NVS partition proposal](FLASH_LAYOUT_DESIGN.md).

Open security/manufacturing work:
- choose the NVS encryption scheme supported by the selected ESP32 target and ESP-IDF v6.1.1;
- decide how encryption keys are generated, provisioned, protected and recovered;
- decide whether credentials must be physically purged on replacement/reset and assess the additional flash-write cost;
- define ownership transfer, returned-device handling and RMA/service procedures;
- define factory recovery when encryption keys or NVS records are damaged.

Do not burn eFuses, enable production Flash Encryption, generate or replace production signing keys, or lock debug access as part of this development phase.

## 7. Capacity and wear

The current 24 KiB NVS partition is provisional. ESP-IDF recommends at least 0x3000 bytes for NVS and recommends increasing the partition when many records are stored. A separate product partition may be necessary to avoid framework contention.

Before fixing partition sizes:
- count the actual bounded records and worst-case lengths;
- include NVS encryption and page-reclaim overhead;
- ensure a new value can be written while the old value still exists;
- reserve space for at least one schema migration;
- inspect NVS statistics and free entries under worst-case configuration;
- verify OTA updates preserve product data;
- keep diagnostic counters bounded and avoid frequent flash writes.

Do not store logs or periodic measurements in NVS. Use RAM counters and a bounded diagnostic snapshot only when there is a concrete support requirement.

## 8. Proposed acceptance tests

| Test | Pass condition |
|---|---|
| Normal reboot | All committed settings and credentials load unchanged |
| Power cut during write | Prior complete value or complete new value is available; never a partial decoded record |
| Credential replacement failure | Previous working credential record remains byte-for-byte/logically unchanged |
| Power cut during candidate validation | Old committed credentials are used after reboot |
| Power cut during NVS commit | Device recovers without boot loop; valid record selection is deterministic |
| Unknown schema version | No destructive erase; device enters documented safe/recovery behavior |
| Corrupt preference | Safe default for that preference; valid network credentials retained |
| Corrupt credential record | Recoverable onboarding path; no reboot loop |
| OTA update | Customer configuration remains intact across app-slot switch/rollback |
| Capacity stress | Worst-case records plus one migration fit with documented free-entry reserve |
| Wear policy | No high-frequency writes during ordinary connection/brightness/status activity |
| Secret audit | No credentials or ownership secrets in logs, API status or error output |

Run power-cut tests with controlled hardware interruption at each write boundary; software-only unit tests cannot prove flash behavior.

## 9. Decisions required before implementation

1. Confirm system/product NVS partition separation and approve the resulting partition geometry.
2. Select the production NVS encryption and key-provisioning strategy with Secure Boot/Flash Encryption.
3. Approve the exact customer preference set and which settings are persistent.
4. Define factory reset versus ownership transfer versus service/RMA reset semantics.
5. Decide whether physical purging of replaced credentials is required by the threat model.

## 10. Official references

- [ESP-IDF v6.1.1 NVS library (ESP32)](https://docs.espressif.com/projects/esp-idf/en/v6.1.1/esp32/api-reference/storage/nvs_flash.html)
- [ESP-IDF v6.1.1 NVS encryption (ESP32)](https://docs.espressif.com/projects/esp-idf/en/v6.1.1/esp32/api-reference/storage/nvs_encryption.html)
- [ESP-IDF v6.1.1 partition tables (ESP32)](https://docs.espressif.com/projects/esp-idf/en/v6.1.1/esp32/api-guides/partition-tables.html)
