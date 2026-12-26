# ESP32 resource profiling and optimization

## Scope

This baseline targets the current classic ESP32 prototype. It is not a production memory budget and does not assume that all RAM reported by the Go runtime is available to the application. ESP32-S3 work remains paused; the generic non-classic build receives a no-op radio-arena metric provider.

## What the measurements mean

- TinyGo `runtime.MemStats.Alloc` is live Go heap allocation.
- `HeapSys` is memory reserved by the TinyGo runtime. In TinyGo, this includes heap blocks occupied by goroutine stacks; it is not a measure of total physical ESP32 RAM.
- `HeapInuse`, `HeapIdle`, and `HeapReleased` help distinguish active runtime blocks from idle/released blocks.
- `TotalAlloc`, `Mallocs`, `Frees`, and `NumGC` expose allocation churn and collection activity.
- The ESP32 espradio backend reserves a dedicated radio arena outside the Go GC heap. `espradio.ArenaStats` reports its used bytes and capacity. The current backend's default arena capacity is 48 KiB; the actual use must be measured on hardware.
- These metrics still do not report ESP-IDF's total free internal heap or largest contiguous free block. Those are separate allocator metrics and must be added through a verified ESP-IDF heap API before setting final RAM safety thresholds.

## Hardware baseline (firmware 391)

Captured on the user's classic ESP32 prototype:

| Lifecycle point | TinyGo Alloc | TinyGo HeapSys |
|---|---:|---:|
| Portal ready, after GC | 122,064 B | 148,480 B |
| Typical completed HTTP request | about 126,128 B | 148,480 B |
| Station Wi-Fi connected | 102,048 B | 148,480 B |
| After OTA check | 106,128 B | 148,480 B |

These values are observations from one board/run, not guaranteed limits. The radio-arena usage was not recorded in this baseline.

## Instrumentation

The `internal/resource` package reports runtime allocator counters and, on classic ESP32, the radio arena. Reports are emitted at:

- setup AP/DHCP/DNS/TCP/listener stages and around HTTP requests;
- after station Wi-Fi connection;
- after application initialization;
- before and after OTA checks.

Reports do not force a garbage collection. Existing lifecycle code explicitly calls GC where it already owns that boundary, so the counters remain interpretable.

## Optimization order

1. Collect the expanded measurements on the physical classic ESP32, including radio arena use.
2. Add verified ESP-IDF free-internal-heap, minimum-ever-free, and largest-free-block metrics. Do not infer these from TinyGo heap values.
3. Establish separate measured budgets for setup AP, normal STA operation, OTA peak, and application steady state.
4. Reduce the largest persistent consumers first: radio arena/ring sizing, TCP pool and buffers, passive peer cache, and goroutine stacks.
5. Profile OTA peak separately; preserve signature verification, image validation, readback verification, and rollback guarantees while optimizing its temporary buffers.
6. Re-run host tests, classic build/size checks, and emulator regressions after each coherent change. Hardware measurements remain required for RAM and timing claims.

## Current guardrails

- Keep the setup portal single-client and retain the 512-byte TCP RX/TX buffers until hardware tests prove smaller sizes are reliable with real phones and request fragmentation.
- Keep DHCP DNS option behavior unchanged; the current DHCP server explicitly advertises the AP address as DNS for captive-portal redirection.
- Do not disable Wi-Fi driver features, shrink the radio arena, or change RX ring sizing without measurements and regression tests.
- Do not publish OTA or flash hardware as part of this optimization work unless explicitly requested.
