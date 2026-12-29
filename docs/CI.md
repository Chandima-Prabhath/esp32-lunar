# CI and build validation

## Workflow separation

CI must be scoped to the implementation it validates.

- The legacy Rust workflow is regression coverage for the retained `firmware/rust/` prototype and associated Rust release/relay tooling. It must not run for documentation-only changes.
- The native ESP-IDF workflow will validate `firmware/esp-idf/`, its component/build configuration, partition definitions, and the workflow/tooling that builds it.
- Documentation, product requirements and architecture-note changes must not compile or package firmware. A separate lightweight Markdown/link check may be added if useful.
- Workflow dispatch is reserved for explicitly requested validation or release operations. A normal push must never publish OTA firmware or production artifacts.

## What CI does not prove

Host tests and emulators do not qualify physical Wi-Fi behavior, RF performance, real router interoperability, flash electrical characteristics, brownouts, power/thermal behavior or manufacturing identity. CI success is necessary but is not physical qualification.

## Reproducibility and artifacts

Pin the ESP-IDF release, toolchain and external component versions. Validate partition alignment, overlap, flash bounds and image capacity from the actual build outputs. Keep ordinary CI artifacts separate from signed OTA release assets.

No CI workflow may flash physical hardware, deploy a service, program physical eFuses or promote a production release.
