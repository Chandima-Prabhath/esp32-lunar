#include "image_descriptor.h"

#include <stddef.h>

static uint16_t read_le16(const uint8_t *p) {
    return (uint16_t)p[0] | ((uint16_t)p[1] << 8);
}

static uint32_t read_le32(const uint8_t *p) {
    return (uint32_t)p[0] | ((uint32_t)p[1] << 8) |
        ((uint32_t)p[2] << 16) | ((uint32_t)p[3] << 24);
}

static uint32_t crc32_ieee(const uint8_t *data, uint32_t len) {
    uint32_t crc = 0xFFFFFFFFu;
    for (uint32_t i = 0; i < len; i++) {
        crc ^= data[i];
        for (int bit = 0; bit < 8; bit++)
            crc = (crc >> 1) ^ (0xEDB88320u & (0u - (crc & 1u)));
    }
    return ~crc;
}

static int id_matches(const uint8_t *field, uint32_t width, const char *expected) {
    if (expected == NULL) return 0;
    uint32_t i = 0;
    while (i < width && expected[i] != 0) {
        if (field[i] != (uint8_t)expected[i]) return 0;
        i++;
    }
    if (i == width) return expected[i] == 0;
    for (; i < width; i++) if (field[i] != 0) return 0;
    return 1;
}

int boot_image_descriptor_validate(
    const uint8_t raw[BOOT_IMAGE_DESCRIPTOR_SIZE],
    const struct boot_image_identity *expected,
    uint32_t expected_version,
    uint32_t rejected_version,
    uint32_t *image_size_out) {
    static const uint8_t magic[8] = {'L','U','N','A','R','I','M','G'};
    if (raw == NULL || expected == NULL || image_size_out == NULL ||
        expected->product_id == NULL || expected->board_id == NULL ||
        expected->flash_layout_id == NULL)
        return 0;

    for (uint32_t i = 0; i < sizeof magic; i++)
        if (raw[i] != magic[i]) return 0;
    if (read_le16(raw + 8) != 1u ||
        read_le16(raw + 10) != BOOT_IMAGE_DESCRIPTOR_SIZE ||
        read_le32(raw + 118) != crc32_ieee(raw, 118u))
        return 0;
    for (uint32_t i = 122; i < BOOT_IMAGE_DESCRIPTOR_SIZE; i++)
        if (raw[i] != 0u) return 0;

    uint32_t firmware_version = read_le32(raw + 12);
    uint16_t hw_min = read_le16(raw + 16);
    uint16_t hw_max = read_le16(raw + 18);
    uint16_t boot_abi = read_le16(raw + 20);
    uint8_t mcu_family = raw[22];
    uint16_t mcu_variant = read_le16(raw + 23);
    uint16_t mcu_rev_min = read_le16(raw + 25);
    uint16_t mcu_rev_max = read_le16(raw + 27);
    uint8_t channel = raw[29];
    uint32_t minimum_flash = read_le32(raw + 110);
    uint32_t image_size = read_le32(raw + 114);

    if (firmware_version == 0u ||
        (expected_version != 0u && firmware_version != expected_version) ||
        (rejected_version != 0u && firmware_version == rejected_version) ||
        hw_max < hw_min ||
        hw_min < expected->hardware_revision_min ||
        hw_max > expected->hardware_revision_max ||
        expected->hardware_revision < hw_min ||
        expected->hardware_revision > hw_max ||
        boot_abi != expected->bootloader_abi ||
        mcu_family != expected->mcu_family ||
        mcu_variant != expected->mcu_variant ||
        expected->detected_mcu_variant != expected->mcu_variant ||
        mcu_rev_max < mcu_rev_min ||
        mcu_rev_min < expected->mcu_revision_min ||
        mcu_rev_max > expected->mcu_revision_max ||
        expected->mcu_revision < mcu_rev_min ||
        expected->mcu_revision > mcu_rev_max ||
        channel != expected->release_channel ||
        minimum_flash == 0u ||
        minimum_flash > expected->flash_capacity_bytes ||
        image_size < BOOT_IMAGE_DESCRIPTOR_PREFIX_SIZE ||
        image_size > expected->slot_size_bytes ||
        !id_matches(raw + 30, 24u, expected->product_id) ||
        !id_matches(raw + 54, 32u, expected->board_id) ||
        !id_matches(raw + 86, 24u, expected->flash_layout_id))
        return 0;

    *image_size_out = image_size;
    return 1;
}
