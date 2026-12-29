# Repository architecture and implementation status

## Active development

The native ESP-IDF rebuild is being developed on `esp-idf/rebuild`. The design proposal is in [ESP-IDF architecture](ESP_IDF_ARCHITECTURE.md), with requirements in [ESP-IDF migration](ESP_IDF_MIGRATION.md).

The `firmware/rust/` tree is the previous prototype. It is retained as a source of customer-visible behavior, known failures, product safety goals and measured hardware facts only. It is not the active firmware architecture and must not be mechanically ported.

## Intended native architecture

The replacement should use ESP-IDF's own Wi-Fi, event loop, `esp_netif`/lwIP, FreeRTOS, NVS, HTTP, TLS and OTA facilities. Product code should remain independent of board-specific LED electrical details. See the architecture proposal for component boundaries, security choices and open product decisions.

## Branch boundaries

- `esp-idf/rebuild`: active native ESP-IDF engineering branch.
- `experimental`: preserved legacy engineering baseline and earlier migration documentation.
- `dev`: integration branch; no changes without the approved workflow.
- `main`: production-only; promotion requires explicit approval and qualification.

## Legacy implementation notes

The Rust prototype used a shared setup-AP password, an unauthenticated local HTTP control API, a custom mDNS responder and TLS server-certificate verification disabled for OTA. These are known prototype limitations, not requirements. The new design must address them rather than preserve them.
