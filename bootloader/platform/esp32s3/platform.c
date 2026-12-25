#include "../../layout.h"
#include "../../core/platform.h"
#include "identity.h"
#include "flash_cache.h"
#include "flash_unlock.h"
#include "hal/spi_flash_ll.h"

#if DEVICE_MCU_PLATFORM != 2u
#error "ESP32-S3 platform backend selected for a different MCU platform"
#endif

#define ROM(ret, addr, ...) ((ret (*)(__VA_ARGS__))(addr))
#define rom_read ROM(int, 0x40000a20, uint32_t, uint32_t *, int32_t)
#define rom_write ROM(int, 0x40000a14, uint32_t, const uint32_t *, int32_t)
#define rom_erase_sector ROM(int, 0x400009fc, uint32_t)
#define rom_printf ROM(int, 0x400005d0, const char *, ...)
#define rom_uart_wait_idle ROM(void, 0x4000069c, uint8_t)
#define rom_cache_disable_i ROM(uint32_t, 0x4000186c, void)
#define rom_cache_enable_i ROM(void, 0x40001878, uint32_t)
#define rom_cache_disable_d ROM(uint32_t, 0x40001884, void)
#define rom_cache_enable_d ROM(void, 0x40001890, uint32_t)
typedef struct {
    uint32_t device_id, chip_size, block_size, sector_size, page_size, status_mask;
} s3_rom_flash_chip_t;
typedef struct {
    s3_rom_flash_chip_t chip;
    uint8_t dummy_len_plus[3];
    uint8_t sig_matrix;
} s3_rom_flash_legacy_data_t;
#define ROM_FLASH_DATA_PTR (*(s3_rom_flash_legacy_data_t * volatile *)0x3fceffe4u)
#define rom_flash_wait_idle ROM(int, 0x40000960, s3_rom_flash_chip_t *)
#define rom_flash_read_status ROM(int, 0x40000ab0, s3_rom_flash_chip_t *, uint32_t *)
#define rom_flash_read_status_high ROM(int, 0x40000abc, s3_rom_flash_chip_t *, uint32_t *)

#define REG(a) (*(volatile uint32_t *)(a))
#define S3_SPI_COMMAND_POLL_LIMIT 1000000u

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

static int s3_execute_flash_command(uint8_t command, uint32_t mosi_data,
                                    uint8_t mosi_len, uint8_t miso_len,
                                    uint32_t *output) {
    uint32_t old_ctrl = 0u, old_user = 0u, old_user1 = 0u, old_user2 = 0u;
    uint32_t polls = 0u;
    uint32_t result = 0u;
    s3_rom_flash_legacy_data_t *flash_data = ROM_FLASH_DATA_PTR;
    if (flash_data == 0 || output == 0 || mosi_len > 32u || miso_len > 32u ||
        (mosi_len & 7u) != 0u || (miso_len & 7u) != 0u)
        return -1;

    spi_flash_ll_get_common_command_register_info(&SPIMEM_LL_APB, &old_ctrl, &old_user, &old_user1, &old_user2);
    SPIMEM_LL_APB.ctrl.val = 0u;
    spimem_flash_ll_set_wp_level(&SPIMEM_LL_APB, true);
    spi_flash_ll_set_command(&SPIMEM_LL_APB, command, 8u);
    spi_flash_ll_set_addr_bitlen(&SPIMEM_LL_APB, 0u);
    spi_flash_ll_set_usr_address(&SPIMEM_LL_APB, 0u, 0u);
    const uint32_t dummy = miso_len ? flash_data->dummy_len_plus[1] : 0u;
    spi_flash_ll_set_dummy(&SPIMEM_LL_APB, dummy);
    spi_flash_ll_set_mosi_bitlen(&SPIMEM_LL_APB, mosi_len);
    spi_flash_ll_set_buffer_data(&SPIMEM_LL_APB, &mosi_data, mosi_len / 8u);
    spi_flash_ll_set_miso_bitlen(&SPIMEM_LL_APB, miso_len);
    spi_flash_ll_user_start(&SPIMEM_LL_APB, false);
    while (!spi_flash_ll_cmd_is_done(&SPIMEM_LL_APB) &&
           ++polls < S3_SPI_COMMAND_POLL_LIMIT) {
    }
    if (!spi_flash_ll_cmd_is_done(&SPIMEM_LL_APB)) {
        /* Do not touch the command registers while the peripheral is busy. */
        return -1;
    }
    spi_flash_ll_set_common_command_register_info(&SPIMEM_LL_APB, old_ctrl, old_user, old_user1, old_user2);
    spi_flash_ll_get_buffer_data(&SPIMEM_LL_APB, &result, miso_len / 8u);
    if (miso_len < 32u) result &= ~(UINT32_MAX << miso_len);
    *output = result;
    return 0;
}

static int s3_unlock_wait_idle(void *context) {
    s3_rom_flash_chip_t *chip = context;
    return rom_flash_wait_idle(chip);
}
static int s3_unlock_read_status1(void *context, uint8_t *status) {
    s3_rom_flash_chip_t *chip = context;
    uint32_t value = 0u;
    if (rom_flash_read_status(chip, &value) != 0) return -1;
    *status = (uint8_t)value;
    return 0;
}
static int s3_unlock_read_status2(void *context, uint8_t *status) {
    s3_rom_flash_chip_t *chip = context;
    uint32_t value = 0u;
    if (rom_flash_read_status_high(chip, &value) != 0) return -1;
    *status = (uint8_t)(value >> 8);
    return 0;
}
static int s3_unlock_command(void *context, uint8_t command, uint32_t data, uint8_t bits) {
    uint32_t ignored = 0u;
    (void)context;
    return s3_execute_flash_command(command, data, bits, 0u, &ignored);
}

static int s3_flash_unlock(void) {
    s3_rom_flash_legacy_data_t *flash_data = ROM_FLASH_DATA_PTR;
    if (flash_data == 0) return -1;
    s3_rom_flash_chip_t *chip = &flash_data->chip;
    uint32_t status1_raw = 0u, status2_raw = 0u;
    if (rom_flash_wait_idle(chip) != 0 ||
        rom_flash_read_status(chip, &status1_raw) != 0)
        return -1;

    const uint32_t device_id = chip->device_id;
    const uint8_t manufacturer = (uint8_t)(device_id >> 16);
    const int issi_or_mxic =
        manufacturer == S3_FLASH_ISSI_ID || manufacturer == S3_FLASH_MXIC_ID;
    if (!issi_or_mxic && rom_flash_read_status_high(chip, &status2_raw) != 0)
        return -1;

    const uint8_t status1 = (uint8_t)status1_raw;
    const uint8_t status2 = (uint8_t)(status2_raw >> 8);
    const struct s3_flash_unlock_plan plan =
        s3_flash_make_unlock_plan(device_id, status1, status2);
    const struct s3_flash_unlock_io io = {
        chip, s3_unlock_wait_idle, s3_unlock_read_status1,
        s3_unlock_read_status2, s3_unlock_command
    };
    return s3_flash_unlock_apply(&io, &plan, status1, status2, !issi_or_mxic);
}

static uint32_t cache_disable_i(void) { return rom_cache_disable_i(); }
static uint32_t cache_disable_d(void) { return rom_cache_disable_d(); }
static void cache_enable_i(uint32_t state) { rom_cache_enable_i(state); }
static void cache_enable_d(uint32_t state) { rom_cache_enable_d(state); }
static int flash_read_raw(uint32_t address, uint32_t *destination, int32_t length) {
    return rom_read(address, destination, length);
}

static int in_range(uint32_t address, uint32_t length, uint32_t low, uint32_t high) {
    return length != 0u && address >= low && address < high && length <= high - address;
}

static uint32_t chip_revision(void) {
    return s3_detect_mcu_revision(REG(EFUSE_BLOCK1_WORD3),
                                  REG(EFUSE_BLOCK1_WORD5),
                                  REG(EFUSE_BLOCK2_WORD4));
}

static uint32_t chip_variant(void) {
    return s3_detect_mcu_variant(REG(EFUSE_BLOCK1_WORD3),
                                 REG(EFUSE_BLOCK1_WORD4),
                                 REG(EFUSE_BLOCK1_WORD5));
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
}

int boot_platform_flash_read(uint32_t address, uint32_t *destination, uint32_t length) {
    if ((address & 3u) || (length & 3u) || ((uintptr_t)destination & 3u))
        return -1;
    if (address > DEVICE_FLASH_CAPACITY_BYTES || length > DEVICE_FLASH_CAPACITY_BYTES - address)
        return -1;
    const struct s3_flash_cache_ops ops = {
        cache_disable_i, cache_disable_d, cache_enable_i, cache_enable_d, flash_read_raw
    };
    return s3_flash_read_with_cache(&ops, address, destination, (int32_t)length);
}

int boot_platform_flash_write(uint32_t address, const uint32_t *source, uint32_t length) {
    if ((address & 3u) || (length & 3u) || ((uintptr_t)source & 3u))
        return -1;
    if (address > DEVICE_FLASH_CAPACITY_BYTES || length > DEVICE_FLASH_CAPACITY_BYTES - address)
        return -1;
    if (s3_flash_unlock() != 0) return -1;
    return rom_write(address, source, (int32_t)length);
}

int boot_platform_flash_erase(uint32_t address) {
    if ((address % SECTOR) != 0u || address >= DEVICE_FLASH_CAPACITY_BYTES)
        return -1;
    if (s3_flash_unlock() != 0) return -1;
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
