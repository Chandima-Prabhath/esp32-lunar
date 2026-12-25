#include <assert.h>
#include <stdint.h>
#include <string.h>
#include "../platform/esp32s3/flash_unlock.h"

struct fake_flash {
    uint8_t status1;
    uint8_t status2;
    int fail_command;
    unsigned commands;
};

static int wait_idle(void *context) {
    (void)context;
    return 0;
}
static int read_status1(void *context, uint8_t *status) {
    *status = ((struct fake_flash *)context)->status1;
    return 0;
}
static int read_status2(void *context, uint8_t *status) {
    *status = ((struct fake_flash *)context)->status2;
    return 0;
}
static int command(void *context, uint8_t cmd, uint32_t data, uint8_t bits) {
    struct fake_flash *flash = context;
    flash->commands++;
    if (flash->fail_command == cmd) return -1;
    if (cmd == S3_FLASH_CMD_WREN) {
        flash->status1 |= S3_FLASH_STATUS_WEL;
    } else if (cmd == S3_FLASH_CMD_WRSR) {
        flash->status1 = (uint8_t)data;
        if (bits == 16u) flash->status2 = (uint8_t)(data >> 8);
        flash->status1 &= (uint8_t)~S3_FLASH_STATUS_WEL;
    } else if (cmd == S3_FLASH_CMD_WRSR2) {
        flash->status2 = (uint8_t)data;
        flash->status1 &= (uint8_t)~S3_FLASH_STATUS_WEL;
    } else if (cmd == S3_FLASH_CMD_WRDI) {
        flash->status1 &= (uint8_t)~S3_FLASH_STATUS_WEL;
    }
    return 0;
}

static void test_plans(void) {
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
}

static void test_checked_unlock(void) {
    struct fake_flash flash;
    struct s3_flash_unlock_plan plan;
    struct s3_flash_unlock_io io = {
        &flash, wait_idle, read_status1, read_status2, command
    };

    memset(&flash, 0, sizeof(flash));
    flash.status1 = 0xffu;
    flash.status2 = 0xffu;
    plan = s3_flash_make_unlock_plan(0xc84018u, flash.status1, flash.status2);
    assert(s3_flash_unlock_apply(&io, &plan, flash.status1, flash.status2, 1) == 0);
    assert(flash.status1 == 0u && flash.status2 == 0x02u);
    assert((flash.status1 & S3_FLASH_STATUS_WEL) == 0u);

    memset(&flash, 0, sizeof(flash));
    flash.status1 = 0xffu;
    flash.status2 = 0xffu;
    flash.fail_command = S3_FLASH_CMD_WRSR2;
    plan = s3_flash_make_unlock_plan(0xc84018u, flash.status1, flash.status2);
    assert(s3_flash_unlock_apply(&io, &plan, flash.status1, flash.status2, 1) == -1);
    assert((flash.status1 & S3_FLASH_STATUS_WEL) == 0u);

    memset(&flash, 0, sizeof(flash));
    flash.status1 = 0x43u;
    flash.status2 = 0x02u;
    plan = s3_flash_make_unlock_plan(0x9d6018u, flash.status1, flash.status2);
    assert(s3_flash_unlock_apply(&io, &plan, flash.status1, flash.status2, 0) == 0);
    assert(flash.commands == 4u); /* one WREN/WRDI pair per completed change only */
}

int main(void) {
    test_plans();
    test_checked_unlock();
    return 0;
}
