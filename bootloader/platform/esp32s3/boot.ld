/* ESP32-S3 second-stage bootloader memory map.
 *
 * Derived from ESP-IDF v5.5:
 * components/bootloader/subproject/main/ld/esp32s3/bootloader.ld
 *
 * The entry stub occupies the reclaimable lower IRAM region. All code used
 * while loading the application resides in the protected upper IRAM region.
 * Static data is kept below the ROM startup stack and shared-buffer boundary.
 */
ENTRY(call_start_cpu0)

bootloader_usable_dram_end = 0x3fce9700;
bootloader_stack_overhead = 0x2000;
bootloader_dram_seg_len = 0x5000;
bootloader_iram_loader_seg_len = 0x7000;
bootloader_iram_seg_len = 0x3000;
iram_dram_offset = 0x6f0000;

bootloader_dram_seg_end = bootloader_usable_dram_end - bootloader_stack_overhead;
bootloader_dram_seg_start = bootloader_dram_seg_end - bootloader_dram_seg_len;
bootloader_iram_loader_seg_start = bootloader_dram_seg_start - bootloader_iram_loader_seg_len + iram_dram_offset;
bootloader_iram_seg_start = bootloader_iram_loader_seg_start - bootloader_iram_seg_len;

MEMORY
{
    iram_seg (RWX) : ORIGIN = bootloader_iram_seg_start, LENGTH = bootloader_iram_seg_len
    iram_loader_seg (RWX) : ORIGIN = bootloader_iram_loader_seg_start, LENGTH = bootloader_iram_loader_seg_len
    dram_seg (RW) : ORIGIN = bootloader_dram_seg_start, LENGTH = bootloader_dram_seg_len
}

ASSERT(bootloader_iram_seg_start == 0x403C8700, "unexpected S3 entry IRAM start");
ASSERT(bootloader_iram_loader_seg_start == 0x403CB700, "S3 loader IRAM boundary changed");
ASSERT(bootloader_dram_seg_start == 0x3FCE2700, "S3 bootloader DRAM boundary changed");
ASSERT(bootloader_dram_seg_end == 0x3FCE7700, "S3 bootloader DRAM end changed");

SECTIONS
{
    .iram_loader.text :
    {
        . = ALIGN(16);
        _loader_text_start = ABSOLUTE(.);
        *(.stub .gnu.warning .gnu.linkonce.literal.* .gnu.linkonce.t.*.literal .gnu.linkonce.t.*)
        *(.literal .literal.* .text .text.*)
        *(.iram1 .iram1.*)
        . = ALIGN(16);
        _loader_text_end = ABSOLUTE(.);
    } > iram_loader_seg

    .iram.entry :
    {
        . = ALIGN(16);
        KEEP(*(.entry.text))
        . = ALIGN(16);
    } > iram_seg

    .dram0.bss (NOLOAD) :
    {
        . = ALIGN(8);
        _bss_start = ABSOLUTE(.);
        *(.sbss .sbss.* .scommon)
        *(.bss .bss.* COMMON)
        . = ALIGN(8);
        _bss_end = ABSOLUTE(.);
    } > dram_seg

    .dram0.data :
    {
        . = ALIGN(16);
        _data_start = ABSOLUTE(.);
        *(.data .data.* .sdata .sdata.*)
        *(.rodata .rodata.* .sdata2 .sdata2.*)
        . = ALIGN(4);
        _data_end = ABSOLUTE(.);
    } > dram_seg

    /DISCARD/ :
    {
        *(.eh_frame)
        *(.comment)
        *(.note*)
    }
}

ASSERT(SIZEOF(.iram_loader.text) <= LENGTH(iram_loader_seg), "S3 bootloader loader IRAM overflow");
ASSERT(SIZEOF(.iram.entry) <= LENGTH(iram_seg), "S3 bootloader entry IRAM overflow");
ASSERT(SIZEOF(.dram0.bss) + SIZEOF(.dram0.data) <= LENGTH(dram_seg), "S3 bootloader DRAM overflow");
