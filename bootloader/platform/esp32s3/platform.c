#include "../../layout.h"
#include "../../core/platform.h"

#if DEVICE_MCU_PLATFORM != 2u
#error "ESP32-S3 platform backend selected for a different MCU platform"
#endif

#define ROM(ret, addr, ...) ((ret (*)(__VA_ARGS__))(addr))
#define rom_read ROM(int, 0x40000a20, uint32_t, uint32_t *, int32_t)
#define rom_write ROM(int, 0x40000a14, uint32_t, const uint32_t *, int32_t)
#define rom_erase_sector ROM(int, 0x400009fc, uint32_t)
#define rom_unlock ROM(int, 0x40000a2c)
#define rom_printf ROM(int, 0x400005d0, const char *, ...)
#define rom_uart_wait_idle ROM(void, 0x4000069c, uint8_t)

#define REG(a) (*(volatile uint32_t *)(a))

/* ESP32-S3 eFuse addresses and field layout from ESP-IDF v5.5 / esptool 5.5. */
#define EFUSE_BLOCK1_WORD3 0x60007050u
#define EFUSE_BLOCK1_WORD4 0x60007054u
#define EFUSE_BLOCK1_WORD5 0x60007058u
#define EFUSE_BLOCK2_WORD4 0x6000706cu

#define RTC_CNTL_WDTCONFIG0_REG 0x60008098u
#define RTC_CNTL_WDTWPROTECT_REG 0x600080b0u
#define RTC_CNTL_SWD_CONF_REG 0x600080b4u
#define RTC_CNTL_SWD_WPROTECT_REG 0x600080b8u
#define RTC_CNTL_WDT_WKEY 0x50d83aa1u
#define RTC_CNTL_SWD_WKEY 0x8f1d312au
#define RTC_CNTL_SWD_AUTO_FEED_EN (1u << 31)

static int in_range(uint32_t address, uint32_t length, uint32_t low, uint32_t high) {
    return length != 0u && address >= low && address < high && length <= high - address;
}

static uint32_t chip_revision(void) {
    uint32_t word3 = REG(EFUSE_BLOCK1_WORD3);
    uint32_t word5 = REG(EFUSE_BLOCK1_WORD5);
    uint32_t blk_word4 = REG(EFUSE_BLOCK2_WORD4);

    uint32_t minor_raw = (((word5 >> 23) & 1u) << 3) | ((word3 >> 18) & 7u);
    uint32_t blk_minor = (word3 >> 24) & 7u;
    uint32_t blk_major = blk_word4 & 3u;

    /* ESP-IDF/esptool ECO0 compatibility rule. */
    if ((minor_raw & 7u) == 0u && blk_major == 1u && blk_minor == 1u)
        return 0u;

    return (((word5 >> 24) & 3u) * 100u) + minor_raw;
}

static uint32_t chip_variant(void) {
    uint32_t word3 = REG(EFUSE_BLOCK1_WORD3);
    uint32_t word4 = REG(EFUSE_BLOCK1_WORD4);
    uint32_t word5 = REG(EFUSE_BLOCK1_WORD5);
    uint32_t package = (word3 >> 21) & 7u;
    uint32_t psram_cap = (((word5 >> 19) & 1u) << 2) | ((word4 >> 3) & 3u);

    /* Package 0 is S3 QFN56; embedded PSRAM capability 1 means 8 MB.
     * Together these identify the ESP32-S3R8 package used by N16R8 modules.
     * Unknown package/capacity combinations deliberately fail closed.
     */
    return (package == 0u && psram_cap == 1u) ? 2u : 0u;
}

static void disable_boot_watchdogs(void) {
    REG(RTC_CNTL_WDTWPROTECT_REG) = RTC_CNTL_WDT_WKEY;
    REG(RTC_CNTL_WDTCONFIG0_REG) = 0u;
    REG(RTC_CNTL_WDTWPROTECT_REG) = 0u;

    REG(RTC_CNTL_SWD_WPROTECT_REG) = RTC_CNTL_SWD_WKEY;
    REG(RTC_CNTL_SWD_CONF_REG) |= RTC_CNTL_SWD_AUTO_FEED_EN;
    REG(RTC_CNTL_SWD_WPROTECT_REG) = 0u;
}

void boot_platform_init(void) {
    disable_boot_watchdogs();
    (void)rom_unlock();
}

int boot_platform_flash_read(uint32_t address, uint32_t *destination, uint32_t length) {
    if ((address & 3u) || (length & 3u) || ((uintptr_t)destination & 3u))
        return -1;
    if (address > DEVICE_FLASH_CAPACITY_BYTES || length > DEVICE_FLASH_CAPACITY_BYTES - address)
        return -1;
    return rom_read(address, destination, (int32_t)length);
}

int boot_platform_flash_write(uint32_t address, const uint32_t *source, uint32_t length) {
    if ((address & 3u) || (length & 3u) || ((uintptr_t)source & 3u))
        return -1;
    if (address > DEVICE_FLASH_CAPACITY_BYTES || length > DEVICE_FLASH_CAPACITY_BYTES - address)
        return -1;
    return rom_write(address, source, (int32_t)length);
}

int boot_platform_flash_erase(uint32_t address) {
    if ((address % SECTOR) != 0u || address >= DEVICE_FLASH_CAPACITY_BYTES)
        return -1;
    return rom_erase_sector(address / SECTOR);
}

void boot_platform_get_image_identity(struct boot_image_identity *identity) {
    identity->product_id = DEVICE_PRODUCT_ID;
    identity->board_id = DEVICE_BOARD_ID;
    identity->flash_layout_id = DEVICE_FLASH_LAYOUT_ID;
    identity->hardware_revision = DEVICE_HARDWARE_REVISION;
    identity->hardware_revision_min = DEVICE_HARDWARE_REVISION_MIN;
    identity->hardware_revision_max = DEVICE_HARDWARE_REVISION_MAX;
    identity->mcu_family = DEVICE_MCU_FAMILY;
    identity->mcu_variant = DEVICE_MCU_VARIANT;
    identity->detected_mcu_variant = chip_variant();
    identity->mcu_revision = chip_revision();
    identity->mcu_revision_min = DEVICE_MCU_REVISION_MIN;
    identity->mcu_revision_max = DEVICE_MCU_REVISION_MAX;
    identity->bootloader_abi = DEVICE_BOOTLOADER_ABI;
    identity->release_channel = DEVICE_RELEASE_CHANNEL;
    identity->flash_capacity_bytes = DEVICE_FLASH_CAPACITY_BYTES;
    identity->slot_size_bytes = SLOT_SIZE;
}

int boot_platform_segment_valid(uint32_t address, uint32_t length) {
    int iram = in_range(address, length, 0x40378000u, 0x403cb700u);
    int dram = in_range(address, length, 0x3fc88000u, 0x3fcdb700u);
    int irom = in_range(address, length, 0x42000000u, 0x43000000u);
    int drom = in_range(address, length, 0x3c000000u, 0x3d000000u);
    return iram || dram || irom || drom;
}

int boot_platform_entry_valid(uint32_t address) {
    return in_range(address, 1u, 0x40378000u, 0x403cb700u);
}

void boot_platform_copy_to_ram(uint32_t address, const uint32_t *source, uint32_t length) {
    /* TinyGo's S3 entry stub maps IROM/DROM and machine.Flash itself, using
     * the physical offsets embedded in the application's loaded .data.
     * Those XIP segments must remain in flash; only internal RAM is copied.
     */
    if (in_range(address, length, 0x42000000u, 0x43000000u) ||
        in_range(address, length, 0x3c000000u, 0x3d000000u))
        return;

    volatile uint32_t *destination = (volatile uint32_t *)address;
    for (uint32_t i = 0; i < length / 4u; i++)
        destination[i] = source[i];
}

void boot_platform_log(enum boot_platform_log_event event, uint32_t value) {
    switch (event) {
    case BOOT_LOG_STATE_WRITE_ERROR:
        rom_printf("ota-boot-s3: cannot save boot state\n");
        break;
    case BOOT_LOG_ROLLBACK:
        rom_printf("ota-boot-s3: update %u was not confirmed, rolling back\n", value);
        break;
    case BOOT_LOG_SLOT_START:
        rom_printf("ota-boot-s3: starting slot %c\n", value ? 'B' : 'A');
        break;
    case BOOT_LOG_SLOT_INVALID:
        rom_printf("ota-boot-s3: slot %c has no valid image\n", value ? 'B' : 'A');
        break;
    case BOOT_LOG_NO_VALID_IMAGE:
        rom_printf("ota-boot-s3: nothing to boot, flash over USB\n");
        break;
    default:
        break;
    }
}

void boot_platform_uart_flush(void) {
    rom_uart_wait_idle(0u);
}

void boot_platform_jump(uint32_t entry) {
    ((void (*)(void))entry)();
    for (;;) {}
}
