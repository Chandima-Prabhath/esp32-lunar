# CI and build caching

## Routine push / pull-request checks

One firmware job runs host-side OTA protocol/release-tool tests, Cloudflare Worker tests, portable Rust domain tests, a classic ESP32 release build, rollback-enabled ESP-IDF bootloader packaging, and emulator tests for OTA rollback and first-boot confirmation.

ESP32-S3 is currently a portability/emulator target rather than approved hardware. Its extra build and emulator run are kept behind **Actions → Rust firmware CI → Run workflow** so routine firmware changes do not pay for a second target build.

## Persistent caches

The workflow maintains three independent caches:

1. **Xtensa toolchain:** Espressif Rust, Xtensa GCC/LLVM, `ldproxy` and espup environment. A cache hit skips the toolchain installer.
2. **Cargo build outputs:** `firmware/rust/target`, including compiled dependencies, `core`/`alloc`, firmware artifacts and OTA test variants. The cache key changes when workspace manifests or target configuration changes; Cargo fingerprints still decide what must rebuild.
3. **ESP-IDF bootloader builder:** the pinned espflash builder's `target/` directory, including ESP-IDF tools and incremental CMake/Ninja outputs.

These caches are separate so a Rust source edit does not invalidate the Xtensa toolchain or ESP-IDF installation. Cache keys are tied to toolchain/builder versions; bump the relevant key when upgrading those components. GitHub may evict old caches, so a cold build remains possible after eviction or a toolchain upgrade.

## Reproducibility

CI generates a Cargo lockfile when one is not present and uses `--locked` for all subsequent build/test commands. After a successful push build, CI commits the exact tested `Cargo.lock` back to the development branch. The lockfile-only bot commit does not trigger another build; future source changes use the pinned dependency graph.

## Artifacts

The workflow uploads the portable Linux flashing package and emulator/rollback logs. Only a successful push to `experiment/rust-esp32` publishes the development flasher package to `rust-esp32-artifacts`. This is not a signed OTA release or client production release.
