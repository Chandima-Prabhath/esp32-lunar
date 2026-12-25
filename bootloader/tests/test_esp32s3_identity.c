#include <assert.h>
#include <stdint.h>
#include "../platform/esp32s3/identity.h"

int main(void) {
    assert(s3_detect_mcu_variant(0u, 0u, 0u) == S3_MCU_VARIANT_BASE);
    assert(s3_detect_mcu_variant(0u, 1u << 3, 0u) == S3_MCU_VARIANT_R8);
    assert(s3_detect_mcu_variant(1u << 21, 0u, 0u) == S3_MCU_VARIANT_UNKNOWN);
    /* PSRAM_CAP's third bit is BLOCK1 bit 179 (WORD5 bit 19). */
    assert(s3_detect_mcu_variant(0u, 0u, 1u << 19) == S3_MCU_VARIANT_UNKNOWN);
    assert(s3_detect_mcu_variant(0u, 2u << 3, 0u) == S3_MCU_VARIANT_UNKNOWN);

    /* Espressif encoding: major 1, minor 2 => project revision 102. */
    assert(s3_detect_mcu_revision(2u << 18, 1u << 24, 0u) == 102u);
    /* ECO0 special case: BLOCK2 major 1 and BLOCK1 minor 1 => v0.0. */
    assert(s3_detect_mcu_revision(1u << 24, 2u << 24, 1u) == 0u);
    return 0;
}
