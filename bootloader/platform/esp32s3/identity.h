#ifndef LUNAR_ESP32S3_IDENTITY_H
#define LUNAR_ESP32S3_IDENTITY_H

#include <stdint.h>

/* MCU variants describe the silicon package, not module-level memory. */
#define S3_MCU_VARIANT_UNKNOWN 0u
#define S3_MCU_VARIANT_BASE 1u
#define S3_MCU_VARIANT_R8 2u

static inline uint16_t s3_detect_mcu_variant(uint32_t block1_word3,
                                             uint32_t block1_word4,
                                             uint32_t block1_word5) {
    const uint32_t package = (block1_word3 >> 21) & 7u;
    const uint32_t psram_capacity =
        (((block1_word5 >> 19) & 1u) << 2) | ((block1_word4 >> 3) & 3u);

    if (package != 0u) return S3_MCU_VARIANT_UNKNOWN;
    if (psram_capacity == 0u) return S3_MCU_VARIANT_BASE;
    if (psram_capacity == 1u) return S3_MCU_VARIANT_R8;
    return S3_MCU_VARIANT_UNKNOWN;
}

static inline uint16_t s3_detect_mcu_revision(uint32_t block1_word3,
                                               uint32_t block1_word5,
                                               uint32_t block2_word4) {
    const uint32_t minor_raw =
        (((block1_word5 >> 23) & 1u) << 3) | ((block1_word3 >> 18) & 7u);
    const uint32_t block_minor = (block1_word3 >> 24) & 7u;
    const uint32_t block_major = block2_word4 & 3u;

    /* Espressif's ECO0 workaround: those fields were repurposed in BLK v1.1. */
    if ((minor_raw & 7u) == 0u && block_major == 1u && block_minor == 1u)
        return 0u;
    return (uint16_t)((((block1_word5 >> 24) & 3u) * 100u) + minor_raw);
}

#endif
