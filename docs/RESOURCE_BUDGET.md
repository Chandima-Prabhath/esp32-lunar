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

- Keep the setup portal single-client and retain its 512-byte TCP RX/TX buffers until hardware tests prove smaller sizes are reliable with real phones and request fragmentation. The station control server has a separate 2,048-byte TX / 512-byte RX budget for its embedded UI response.
- Keep DHCP DNS option behavior unchanged; the current DHCP server explicitly advertises the AP address as DNS for captive-portal redirection.
- Do not disable Wi-Fi driver features, shrink the radio arena, or change RX ring sizing without measurements and regression tests.
- Do not publish OTA or flash hardware as part of this optimization work unless explicitly requested.

## Bounded Moon Lamp control application

The development application serves a local control page over the already-connected station interface. It exposes power, brightness, and three logical lighting scenes (steady, breathing, pulse). The selected LED output remains simulated: the physical LED strip and driver are not finalized, and the board heartbeat LED is not treated as the product output.

The HTTP server uses `github.com/soypat/lneto/http/httphi`, not `net/http`. Its router is configured once with one worker, a 768-byte request-header buffer, a 128-byte response-header reserve, and a 12-field header limit. Its exchange buffers and worker stack are allocated at startup; the router does not allocate a new request object or goroutine for each request. The TCP pool is limited to one accepted connection with a 1,536-byte TX buffer and 512-byte RX buffer. Requests have an eight-second deadline. Connections arriving while the single worker is occupied are refused rather than queued without bound.

The application renderer runs on the foreground task at 10 Hz. The board heartbeat changes once per second. The local control server adds one accept goroutine and one fixed HTTP worker; there is no goroutine-per-connection behavior. The current Esplink stack has one active TCP-port slot shared by listeners and outbound dials. The first OTA check therefore runs before the listener is opened. For later checks, the listener is closed, accepted work is drained, and the listener is reopened after OTA. Resource reports are emitted after server startup and every 16 handled requests.

## CPU clock and Wi-Fi power caveats

The TinyGo `esp32-coreboard-v2` machine API currently documents CPU frequency as fixed; it exposes `machine.CPUFrequency()` for observation but no supported runtime frequency setter. The firmware logs the reported frequency and avoids direct clock-register changes. The foreground application cadence was reduced from 100 Hz to 10 Hz to avoid unnecessary wakeups, but this does not change the silicon clock frequency.

The pinned `tinygo.org/x/espradio v0.6.0` implementation explicitly calls `esp_wifi_set_ps(WIFI_PS_NONE)` after Wi-Fi start. Its source explains that the Wi-Fi power-management callback path can crash under the current cooperative TinyGo environment. This means station modem-sleep is disabled by the driver today. Do not force-enable it as an application-level tweak: first repair and test the driver callback/OSI integration, then validate connection reliability, current draw, and temperature on hardware. CPU underclocking and Wi-Fi modem-sleep are separate controls; changing one does not substitute for the other.

The application workload is intended to measure the combined cost of a realistic local control interface plus the existing Wi-Fi and OTA services. Heap counters alone are not electrical or thermal measurements. Record ambient temperature, board temperature, supply current, and workload when evaluating thermal changes.
