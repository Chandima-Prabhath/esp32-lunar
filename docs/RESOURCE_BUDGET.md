# ESP32 resource profiling and optimization

## Scope

This baseline targets the current classic ESP32 prototype. It is not a production memory budget. ESP32-S3 development remains paused; non-classic builds use no-op linker-layout and radio-arena metric providers.

## What the measurements mean

- TinyGo `runtime.MemStats.Alloc` is live Go heap allocation.
- TinyGo `HeapSys` is the runtime heap address space, including heap blocks used by goroutine stacks. It is not total physical ESP32 RAM.
- `HeapInuse` and `HeapIdle` split the TinyGo heap into occupied and idle blocks. `HeapIdle` is aggregate idle space, not the largest allocatable contiguous block.
- TinyGo's current runtime does not expose an allocator-maintained largest-free-block metric or per-stack high-water marks. Do not invent these from `HeapIdle` or `HeapSys`.
- `TotalAlloc`, `Mallocs`, `Frees`, and `NumGC` expose allocation churn and collection activity.
- The ESP32 linker script divides internal SRAM between the Go heap in SRAM2 and a DMA-safe radio region in SRAM1. The resource report reads the linker symbols for the heap region, static BSS/data, Wi-Fi BSS, the radio region before the arena, and the arena itself.
- The espradio arena is outside the Go GC heap. `espradio.ArenaStats` reports its used bytes and allocator capacity. The linker-reported arena region is printed separately so the two can be compared.
- ESP-IDF `heap_caps` metrics describe the ESP-IDF heap allocator. This TinyGo target uses its own linker-defined heap and runtime allocator, so those APIs are not a valid substitute unless a future target explicitly links and uses that allocator.

## Hardware baseline (firmware 391)

Captured on the user's classic ESP32 prototype. These are observations from one run, not guaranteed limits.

| Lifecycle point | TinyGo Alloc | TinyGo HeapSys | HeapIdle | Radio arena used / capacity |
|---|---:|---:|---:|---:|
| Portal ready, after GC | 122,064 B | 148,480 B | — | not captured |
| Typical completed HTTP request | about 126,128 B | 148,480 B | — | not captured |
| Station Wi-Fi connected | 101,776 B | 148,385 B | 46,608 B | 28,992 / 49,152 B |
| After app initialization | 101,776 B | 148,385 B | 46,608 B | 28,848 / 49,152 B |
| Before OTA check | 102,064 B | 148,385 B | 46,320 B | 28,848 / 49,152 B |
| After OTA check | 105,872 B | 148,385 B | 42,512 B | 28,848 / 49,152 B |

The portal values came from an earlier run and did not include radio-arena counters. Do not compare the portal and station rows as if they were one continuous boot.

## Instrumentation

The `internal/resource` package reports:

- TinyGo heap counters and per-boot sampled peak allocation / minimum idle bytes;
- linker-defined heap, static BSS/data, Wi-Fi BSS, and radio-region sizes on classic ESP32;
- radio-arena usage and capacity.

Reports are emitted at setup AP/DHCP/DNS/TCP/listener stages and around HTTP requests, after station Wi-Fi connection and application initialization, and before and after OTA checks.

Reports do not force garbage collection. Existing lifecycle code explicitly collects only at boundaries where it already owns that operation. Sampled watermarks are extrema among report checkpoints, not continuous hardware high-water measurements.

## What remains unmeasured

- Largest contiguous free Go heap block: not exposed by TinyGo's public runtime statistics.
- Per-goroutine stack high-water usage: not exposed by the current TinyGo runtime.
- Radio-driver internal allocations outside the reported espradio arena: not fully observable from Go heap counters.
- Electrical power and thermal behavior: must be measured on the physical board under representative Wi-Fi traffic and ambient conditions.

Do not use ESP-IDF `heap_caps_get_free_size` or related calls as a proxy for TinyGo heap availability. They report a different allocator.

## Optimization order

1. Flash the profiling build to the physical classic ESP32 and collect the expanded layout and runtime measurements for setup AP, normal station operation, and OTA.
2. Compare linker-reported heap-region bytes with `HeapSys`; investigate any unexpected discrepancy before setting thresholds.
3. Use sampled `HeapIdle`, `HeapAlloc`, and radio-arena use to identify the largest persistent consumers. Treat aggregate idle bytes as aggregate only, not proof that a large allocation will fit.
4. Profile OTA peak separately; preserve signature verification, image validation, readback verification, and rollback guarantees while optimizing temporary buffers.
5. Measure radio lifecycle, power, and temperature on hardware before changing radio arena size, RX ring size, or Wi-Fi power behavior.
6. Re-run host tests, classic build/size checks, and emulator regressions after each coherent change. Hardware measurements remain required for RAM, timing, power, and thermal claims.

## Current guardrails

- Keep the setup portal single-client and retain the 512-byte TCP RX/TX buffers until hardware tests prove smaller sizes are reliable with real phones and request fragmentation.
- Keep DHCP DNS option behavior unchanged; the current DHCP server explicitly advertises the AP address as DNS for captive-portal redirection.
- Do not disable Wi-Fi driver features, shrink the radio arena, or change RX ring sizing without measurements and regression tests.
- Do not publish OTA or flash hardware as part of this optimization work unless explicitly requested.
