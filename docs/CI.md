# CI and build caching

## Routine checks

The Rust firmware workflow runs on pushes to `experimental` and pull requests
targeting `dev`. It runs Cloudflare Worker v3 tests, portable Rust domain and
release-tool tests, the classic ESP32 release build, eFuse fail-closed checks,
the rollback-enabled ESP-IDF bootloader build, and emulator tests for OTA
rollback and first-boot confirmation.

ESP32-S3 remains a portability/emulator target rather than approved hardware.
Its extra build is available through **Actions → Rust firmware CI → Run
workflow** so routine classic ESP32 changes do not pay for a second target.

## Persistent caches

Three independent caches are maintained:

1. **Xtensa toolchain:** Espressif Rust, Xtensa GCC/LLVM, `ldproxy` and espup.
2. **Cargo outputs:** `firmware/rust/target`, including compiled dependencies,
   firmware and OTA test variants.
3. **ESP-IDF bootloader builder:** pinned espflash builder tools and incremental
   CMake/Ninja outputs.

The caches are versioned separately so Rust source changes do not invalidate
the toolchain or bootloader installation. GitHub may evict caches; cold builds
remain supported.

## Reproducibility

`firmware/rust/Cargo.lock` is committed and all builds/tests use `--locked`.
Dependency updates are explicit: a commit to `experimental` with
`[refresh-lockfile]` runs the lockfile refresh job, commits the resulting
lockfile and dispatches a full validation run against that new commit. CI does
not silently resolve dependencies during ordinary builds.

## Artifacts and releases

A successful push to `experimental` publishes the development flashing
package to the dedicated `rust-esp32-artifacts` branch. This is not an OTA
release or a client production release.

OTA release publishing is a separate manual workflow dispatch on
`experimental`. It requires `publish_ota=true`, a firmware version and the
development-only Actions secret `LUNAR_OTA_DEVELOPMENT_SIGNING_KEY_HEX`.
Ordinary pushes and pull requests never publish OTA assets. The workflow does
not deploy the Cloudflare Worker, flash hardware or program eFuses.
