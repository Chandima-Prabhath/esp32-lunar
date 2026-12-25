#include <assert.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>

#include "image_descriptor.h"

static void put_le16(uint8_t *p, uint16_t value) {
    p[0] = (uint8_t)value;
    p[1] = (uint8_t)(value >> 8);
}

static void put_le32(uint8_t *p, uint32_t value) {
    p[0] = (uint8_t)value;
    p[1] = (uint8_t)(value >> 8);
    p[2] = (uint8_t)(value >> 16);
    p[3] = (uint8_t)(value >> 24);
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

static void put_id(uint8_t *dst, uint32_t width, const char *value) {
    uint32_t i = 0;
    while (i < width && value[i] != 0) {
        dst[i] = (uint8_t)value[i];
        i++;
    }
}

static void make_descriptor(uint8_t raw[BOOT_IMAGE_DESCRIPTOR_SIZE],
    const struct boot_image_identity *identity, uint8_t family, uint16_t variant) {
    memset(raw, 0, BOOT_IMAGE_DESCRIPTOR_SIZE);
    memcpy(raw, "LUNARIMG", 8);
    put_le16(raw + 8, 1);
    put_le16(raw + 10, BOOT_IMAGE_DESCRIPTOR_SIZE);
    put_le32(raw + 12, 123);
    put_le16(raw + 16, identity->hardware_revision_min);
    put_le16(raw + 18, identity->hardware_revision_max);
    put_le16(raw + 20, identity->bootloader_abi);
    raw[22] = family;
    put_le16(raw + 23, variant);
    put_le16(raw + 25, identity->mcu_revision_min);
    put_le16(raw + 27, identity->mcu_revision_max);
    raw[29] = identity->release_channel;
    put_id(raw + 30, 24, identity->product_id);
    put_id(raw + 54, 32, identity->board_id);
    put_id(raw + 86, 24, identity->flash_layout_id);
    put_le32(raw + 110, identity->flash_capacity_bytes);
    put_le32(raw + 114, 4096);
    put_le32(raw + 118, crc32_ieee(raw, 118));
}

static struct boot_image_identity classic_identity(void) {
    struct boot_image_identity identity = {
        .product_id = "moonlamp",
        .board_id = "generic-esp32-devkit-30pin",
        .flash_layout_id = "lunar-esp32-ab-v1",
        .hardware_revision = 0,
        .hardware_revision_min = 0,
        .hardware_revision_max = 0,
        .mcu_family = 1,
        .mcu_variant = 1,
        .detected_mcu_variant = 1,
        .mcu_revision = 301,
        .mcu_revision_min = 301,
        .mcu_revision_max = 301,
        .bootloader_abi = 2,
        .release_channel = 2,
        .flash_capacity_bytes = 4u * 1024u * 1024u,
        .slot_size_bytes = 0x1E0000u
    };
    return identity;
}

static struct boot_image_identity s3_identity(void) {
    struct boot_image_identity identity = {
        .product_id = "moonlamp",
        .board_id = "esp32-s3-devkitc-1-n16r8",
        .flash_layout_id = "lunar-esp32s3-candidate",
        .hardware_revision = 0,
        .hardware_revision_min = 0,
        .hardware_revision_max = 0,
        .mcu_family = 2,
        .mcu_variant = 2,
        .detected_mcu_variant = 2,
        .mcu_revision = 0,
        .mcu_revision_min = 0,
        .mcu_revision_max = 0,
        .bootloader_abi = 2,
        .release_channel = 2,
        .flash_capacity_bytes = 16u * 1024u * 1024u,
        .slot_size_bytes = 0x1E0000u
    };
    return identity;
}

int main(void) {
    uint8_t raw[BOOT_IMAGE_DESCRIPTOR_SIZE];
    uint32_t image_size = 0;
    struct boot_image_identity classic = classic_identity();
    make_descriptor(raw, &classic, 1, 1);
    assert(boot_image_descriptor_validate(raw, &classic, 123, 0, &image_size));
    assert(image_size == 4096);
    assert(!boot_image_descriptor_validate(raw, &classic, 124, 0, &image_size));
    assert(!boot_image_descriptor_validate(raw, &classic, 0, 123, &image_size));

    struct boot_image_identity s3 = s3_identity();
    make_descriptor(raw, &s3, 2, 2);
    assert(boot_image_descriptor_validate(raw, &s3, 123, 0, &image_size));
    assert(image_size == 4096);
    assert(!boot_image_descriptor_validate(raw, &classic, 123, 0, &image_size));
    s3.detected_mcu_variant = 1;
    assert(!boot_image_descriptor_validate(raw, &s3, 123, 0, &image_size));
    s3.detected_mcu_variant = 2;

    make_descriptor(raw, &classic, 1, 1);
    raw[122] = 1;
    put_le32(raw + 118, crc32_ieee(raw, 118));
    assert(!boot_image_descriptor_validate(raw, &classic, 123, 0, &image_size));

    make_descriptor(raw, &classic, 1, 1);
    raw[50] ^= 1;
    put_le32(raw + 118, crc32_ieee(raw, 118));
    assert(!boot_image_descriptor_validate(raw, &classic, 123, 0, &image_size));

    make_descriptor(raw, &classic, 1, 1);
    raw[118] ^= 1;
    assert(!boot_image_descriptor_validate(raw, &classic, 123, 0, &image_size));

    puts("shared image-descriptor tests passed");
    return 0;
}
