/* Placed where TinyGo's application never loads anything:
 * the APP CPU cache RAM (unused at boot) and the top 64K of SRAM1. */
ENTRY(call_start)
memcpy = 0x4000c2c8; /* in ROM */
memset = 0x4000c44c;
MEMORY
{
    IRAM (rx) : ORIGIN = 0x40078000, LENGTH = 16K
    DRAM (rw) : ORIGIN = 0x3FFF0000, LENGTH = 16K
}
SECTIONS
{
    .iram.text : { *(.iram.entry.literal) *(.iram.entry) *(.literal .literal.* .text .text.*) } > IRAM
    .dram.data : { *(.rodata .rodata.*) *(.data .data.*) . = ALIGN(4); } > DRAM
    .dram.bss (NOLOAD) : { . = ALIGN(4); _bss_start = .; *(.bss .bss.* COMMON) . = ALIGN(4); _bss_end = .; } > DRAM
    /DISCARD/ : { *(.eh_frame) }
}
