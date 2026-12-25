#include "../../layout.h"
#include "../../core/platform.h"

#if DEVICE_MCU_PLATFORM != 1u
#error "classic ESP32 platform backend selected for a different MCU platform"
#endif

#define ROM(ret, addr, ...) ((ret (*)(__VA_ARGS__))(addr))
#define rom_read ROM(int, 0x40062ed8, uint32_t, uint32_t *, int32_t)
#define rom_write ROM(int, 0x40062d50, uint32_t, const uint32_t *, int32_t)
#define rom_erase ROM(int, 0x40062ccc, uint32_t)
#define rom_printf ROM(int, 0x40007d54, const char *, ...)
#define rom_uart_flush ROM(void, 0x40009258, uint8_t)

#define REG(a) (*(volatile uint32_t *)(a))

static uint32_t chip_revision(void) {
    uint32_t word3 = REG(0x3FF5A00C);
    uint32_t word5 = REG(0x3FF5A014);
    uint32_t syscon_date = REG(0x3FF6607C);
    uint32_t rev_bits = (((syscon_date >> 31) & 1u) << 2) |
        (((word5 >> 20) & 1u) << 1) | ((word3 >> 15) & 1u);
    uint32_t major;
    switch (rev_bits) {
    case 0: major = 0; break;
    case 1: major = 1; break;
    case 3: major = 2; break;
    case 7: major = 3; break;
    default: return 0;
    }
    return major * 100u + ((word5 >> 24) & 3u);
}

static uint32_t chip_variant(void) {
    uint32_t package_id = (REG(0x3FF5A00C) >> 9) & 7u;
    return package_id == 1u ? 1u : 0u;
}

static void disable_watchdogs(void) {
    REG(0x3FF480A4) = 0x50D83AA1;
    REG(0x3FF4808C) = 0;
    REG(0x3FF5F064) = 0x50D83AA1;
    REG(0x3FF5F048) = 0;
}

static int in_range(uint32_t address, uint32_t length, uint32_t low, uint32_t high) {
    return address >= low && address < high && length <= high - address;
}

void boot_platform_init(void) {
    disable_watchdogs();
    // Set the ROM flash bound from the verified board profile.
    REG(0x3ffae274) = DEVICE_FLASH_CAPACITY_BYTES;
}

int boot_platform_flash_read(uint32_t address, uint32_t *destination, uint32_t length) {
    return rom_read(address, destination, (int32_t)length);
}

int boot_platform_flash_write(uint32_t address, const uint32_t *source, uint32_t length) {
    return rom_write(address, source, (int32_t)length);
}

int boot_platform_flash_erase(uint32_t address) {
    if ((address % SECTOR) != 0u) return -1;
    return rom_erase(address / SECTOR);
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
    int iram = in_range(address, length, 0x40080000u, 0x400A0000u);
    int dram = in_range(address, length, 0x3FFB0000u, 0x3FFE0000u);
    return iram || dram;
}

int boot_platform_entry_valid(uint32_t address) {
    return in_range(address, 1u, 0x40080000u, 0x400A0000u);
}

void boot_platform_copy_to_ram(uint32_t address, const uint32_t *source, uint32_t length) {
    volatile uint32_t *destination = (volatile uint32_t *)address;
    for (uint32_t i = 0; i < length / 4u; i++)
        destination[i] = source[i];
}

void boot_platform_log(enum boot_platform_log_event event, uint32_t value) {
    switch (event) {
    case BOOT_LOG_STATE_WRITE_ERROR:
        rom_printf("ota-boot: cannot save boot state\n");
        break;
    case BOOT_LOG_ROLLBACK:
        rom_printf("ota-boot: update %u was not confirmed, rolling back\n", value);
        break;
    case BOOT_LOG_SLOT_START:
        rom_printf("ota-boot: starting slot %c\n", value ? 'B' : 'A');
        break;
    case BOOT_LOG_SLOT_INVALID:
        rom_printf("ota-boot: slot %c has no valid image\n", value ? 'B' : 'A');
        break;
    case BOOT_LOG_NO_VALID_IMAGE:
        rom_printf("ota-boot: nothing to boot, flash over USB\n");
        break;
    default:
        break;
    }
}

void boot_platform_uart_flush(void) {
    rom_uart_flush(0);
}

void boot_platform_jump(uint32_t entry) {
    ((void (*)(void))entry)();
    for (;;) {}
}
