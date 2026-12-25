// ESP32-S3 second-stage bootloader entry.
//
// The ROM enters with a working stack and windowed registers. This small
// entry stub lives in the reclaimable IRAM region; all code that remains
// active while application RAM is populated is linked into iram_loader_seg.
    .section .entry.text, "ax"
    .literal_position
    .align 4
.Lbss_start:
    .long _bss_start
.Lbss_end:
    .long _bss_end

    .global call_start_cpu0
    .type call_start_cpu0, @function
call_start_cpu0:
    entry a1, 32
    l32r a2, .Lbss_start
    l32r a3, .Lbss_end
    movi a4, 0
1:
    bgeu a2, a3, 2f
    s32i a4, a2, 0
    addi a2, a2, 4
    j 1b
2:
    call8 boot_main
3:
    j 3b
    .size call_start_cpu0, .-call_start_cpu0
