#pragma once

#include <stdint.h>

#define BOOT_IMAGE_DESCRIPTOR_SIZE 128u
#define BOOT_IMAGE_DESCRIPTOR_PREFIX_SIZE 152u

// Identity expected by this bootloader instance. Hardware-specific backends
// supply detected silicon revision and variant; all policy checks stay shared.
struct boot_image_identity {
    const char *product_id;
    const char *board_id;
    const char *flash_layout_id;
    uint16_t hardware_revision;
    uint16_t hardware_revision_min;
    uint16_t hardware_revision_max;
    uint8_t mcu_family;
    uint16_t mcu_variant;
    uint16_t detected_mcu_variant;
    uint16_t mcu_revision;
    uint16_t mcu_revision_min;
    uint16_t mcu_revision_max;
    uint16_t bootloader_abi;
    uint8_t release_channel;
    uint32_t flash_capacity_bytes;
    uint32_t slot_size_bytes;
};

// Validates the canonical embedded image descriptor and returns its signed
// image length. The caller supplies bytes read from flash; no hardware access
// or segment loading occurs in this function.
int boot_image_descriptor_validate(
    const uint8_t raw[BOOT_IMAGE_DESCRIPTOR_SIZE],
    const struct boot_image_identity *expected,
    uint32_t expected_version,
    uint32_t rejected_version,
    uint32_t *image_size_out);
