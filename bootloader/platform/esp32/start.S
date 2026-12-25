// The ROM jumps here with a working stack and windowed registers.
    .section .iram.entry, "ax"
    .literal_position
    .align 4
    .global call_start
call_start:
    entry a1, 32
    movi a2, _bss_start
    movi a3, _bss_end
    movi a4, 0
1:  bgeu a2, a3, 2f
    s32i a4, a2, 0
    addi a2, a2, 4
    j 1b
2:  call8 boot_main
3:  j 3b
