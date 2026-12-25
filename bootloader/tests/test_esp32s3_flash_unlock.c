#include <assert.h>
#include <stdint.h>
#include "../platform/esp32s3/flash_unlock.h"
int main(void) {
    struct s3_flash_unlock_plan p;
    p = s3_flash_make_unlock_plan(0x9d6018u, 0xffu, 0xffu);
    assert(p.status_bits == 8u && p.status_value == 0x43u && p.write_status && !p.write_status2);
    p = s3_flash_make_unlock_plan(0xc22018u, 0x7fu, 0u);
    assert(p.status_value == (uint16_t)(0x7fu & (uint8_t)~0xbcu) && p.write_status);
    p = s3_flash_make_unlock_plan(0xc84018u, 0xffu, 0xffu);
    assert(p.status_bits == 8u && p.status_value == 0u && p.status2_value == 0x02u);
    assert(p.write_status && p.write_status2);
    p = s3_flash_make_unlock_plan(0xc84018u, 0u, 0x02u);
    assert(!p.write_status && !p.write_status2);
    p = s3_flash_make_unlock_plan(0xef4018u, 0xffu, 0xffu);
    assert(p.status_bits == 16u && p.status_value == 0x0200u && p.write_status);
    p = s3_flash_make_unlock_plan(0xef4018u, 0u, 0x02u);
    assert(!p.write_status);
    return 0;
}
