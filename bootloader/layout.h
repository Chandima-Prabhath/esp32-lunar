// Flash layout and boot state, shared by the bootloader and the firmware.
// ota/layout.go and tools/ota/main.go repeat these values.
#pragma once
#include <stdint.h>

#define SECTOR 0x1000u
#define STATE_ADDR 0x8000u // two sectors
#define SLOT_A 0x11000u    // slots start at N*64K + 0x1000, see README
#define SLOT_B 0x201000u
#define SLOT_SIZE 0x1E0000u

#define STATE_MAGIC 0x3254534Cu // "LST2"
#define STATE_FORMAT_VERSION 2u
#define STATE_RECORD_SIZE 32u
#define DEVICE_RELEASE_CHANNEL 2u // development; generated from board profile
#define DEVICE_PRODUCT_ID "moonlamp"
#define DEVICE_BOARD_ID "generic-esp32-devkit-30pin"
#define DEVICE_FLASH_LAYOUT_ID "lunar-esp32-ab-v1"
#define DEVICE_HARDWARE_REVISION 0u
#define DEVICE_HARDWARE_REVISION_MIN 0u
#define DEVICE_HARDWARE_REVISION_MAX 0u
#define DEVICE_MCU_FAMILY 1u
#define DEVICE_MCU_VARIANT 1u
#define DEVICE_MCU_REVISION_MIN 301u
#define DEVICE_MCU_REVISION_MAX 301u
#define DEVICE_FLASH_CAPACITY_BYTES 0x400000u
#define DEVICE_BOOTLOADER_ABI 1u
#define STATE_CONFIRMED 0u
#define STATE_PENDING 1u
#define STATE_TRYING 2u

struct boot_state {
    uint32_t magic;
    uint16_t format_version;
    uint16_t record_size;
    uint32_t seq;
    uint8_t active; // 0 = A, 1 = B
    uint8_t state;
    uint8_t reserved0[2];
    uint32_t pending_version;
    uint32_t rejected_version;
    uint32_t reserved1;
    uint32_t crc; // CRC-32/IEEE over the first 28 bytes
};

typedef char boot_state_size_must_be_32[(sizeof(struct boot_state) == STATE_RECORD_SIZE) ? 1 : -1];

// CRC-32 (IEEE), the same as Go's crc32.ChecksumIEEE.
static inline uint32_t state_crc(const struct boot_state *s) {
    const uint8_t *p = (const uint8_t *)s;
    uint32_t c = 0xFFFFFFFFu;
    for (unsigned i = 0; i < sizeof *s - 4; i++) {
        c ^= p[i];
        for (int k = 0; k < 8; k++) c = (c >> 1) ^ (0xEDB88320u & -(c & 1));
    }
    return ~c;
}
