#ifndef LUNAR_ESP32S3_FLASH_UNLOCK_H
#define LUNAR_ESP32S3_FLASH_UNLOCK_H
#include <stdint.h>

#define S3_FLASH_ISSI_ID 0x9du
#define S3_FLASH_MXIC_ID 0xc2u
#define S3_FLASH_GD_Q_ID_HIGH 0xc8u
#define S3_FLASH_GD_Q_ID_MID 0x40u
#define S3_FLASH_GD_Q_ID_LOW 0x16u
#define S3_FLASH_ISSI_BP_MASK 0xbcu
#define S3_FLASH_GD_QE_SR2 0x02u
#define S3_FLASH_QE_SR1_2BYTE 0x0200u
#define S3_FLASH_STATUS_WEL 0x02u

#define S3_FLASH_CMD_WRSR  0x01u
#define S3_FLASH_CMD_WRSR2 0x31u
#define S3_FLASH_CMD_WREN  0x06u
#define S3_FLASH_CMD_WRDI  0x04u

struct s3_flash_unlock_plan {
    uint16_t status_value;
    uint8_t status_bits;
    uint8_t status2_value;
    uint8_t write_status;
    uint8_t write_status2;
};

static inline struct s3_flash_unlock_plan
s3_flash_make_unlock_plan(uint32_t device_id, uint8_t status1, uint8_t status2)
{
    struct s3_flash_unlock_plan plan = {0};
    const uint8_t manufacturer = (uint8_t)(device_id >> 16);
    const uint8_t mid = (uint8_t)(device_id >> 8);
    const uint8_t product = (uint8_t)device_id;
    if (manufacturer == S3_FLASH_ISSI_ID || manufacturer == S3_FLASH_MXIC_ID) {
        plan.status_bits = 8u;
        plan.status_value = (uint16_t)(status1 & (uint8_t)~S3_FLASH_ISSI_BP_MASK);
        plan.write_status = plan.status_value != status1;
    } else if (manufacturer == S3_FLASH_GD_Q_ID_HIGH &&
               mid == S3_FLASH_GD_Q_ID_MID && product >= S3_FLASH_GD_Q_ID_LOW) {
        plan.status_bits = 8u;
        plan.status_value = 0u;
        plan.status2_value = (uint8_t)(status2 & S3_FLASH_GD_QE_SR2);
        plan.write_status = status1 != 0u;
        plan.write_status2 = plan.status2_value != status2;
    } else {
        const uint16_t old_status = (uint16_t)status1 | ((uint16_t)status2 << 8);
        plan.status_bits = 16u;
        plan.status_value = old_status & S3_FLASH_QE_SR1_2BYTE;
        plan.write_status = plan.status_value != old_status;
    }
    return plan;
}

/*
 * Keep the policy testable without MMIO. The platform supplies ROM wait/read
 * operations and a bounded SPI command executor. Every write is checked by
 * reading the status registers back; a successful command launch alone is
 * not treated as proof that the flash accepted the write.
 */
struct s3_flash_unlock_io {
    void *context;
    int (*wait_idle)(void *context);
    int (*read_status1)(void *context, uint8_t *status);
    int (*read_status2)(void *context, uint8_t *status);
    int (*command)(void *context, uint8_t command, uint32_t data, uint8_t bits);
};

static inline int s3_flash_unlock_write_enable(
    const struct s3_flash_unlock_io *io, int *write_enable_may_be_set)
{
    uint8_t status = 0u;
    if (io->wait_idle(io->context) != 0 ||
        io->command(io->context, S3_FLASH_CMD_WREN, 0u, 0u) != 0)
        return -1;
    *write_enable_may_be_set = 1;
    if (io->read_status1(io->context, &status) != 0 ||
        (status & S3_FLASH_STATUS_WEL) == 0u)
        return -1;
    return 0;
}

static inline int s3_flash_unlock_verify(
    const struct s3_flash_unlock_io *io, uint8_t expected1,
    uint8_t expected2, int verify_status2)
{
    uint8_t actual1 = 0u;
    uint8_t actual2 = 0u;
    if (io->wait_idle(io->context) != 0 ||
        io->read_status1(io->context, &actual1) != 0 ||
        actual1 != expected1)
        return -1;
    if (verify_status2 &&
        (io->read_status2(io->context, &actual2) != 0 ||
         actual2 != expected2))
        return -1;
    return 0;
}

static inline int s3_flash_unlock_apply(
    const struct s3_flash_unlock_io *io,
    const struct s3_flash_unlock_plan *plan,
    uint8_t initial_status1, uint8_t initial_status2,
    int verify_status2)
{
    uint8_t expected1 = initial_status1;
    uint8_t expected2 = initial_status2;
    int write_enable_may_be_set = 0;
    int failed = 0;

    if (plan->write_status) {
        expected1 = (uint8_t)plan->status_value;
        if (plan->status_bits == 16u)
            expected2 = (uint8_t)(plan->status_value >> 8);
        if (s3_flash_unlock_write_enable(io, &write_enable_may_be_set) != 0 ||
            io->command(io->context, S3_FLASH_CMD_WRSR,
                        plan->status_value, plan->status_bits) != 0 ||
            s3_flash_unlock_verify(io, expected1, expected2,
                                   verify_status2) != 0)
            failed = 1;
    }

    if (!failed && plan->write_status2) {
        if (s3_flash_unlock_write_enable(io, &write_enable_may_be_set) != 0 ||
            io->command(io->context, S3_FLASH_CMD_WRSR2,
                        plan->status2_value, 8u) != 0)
            failed = 1;
        else {
            expected2 = plan->status2_value;
            if (s3_flash_unlock_verify(io, expected1, expected2, 1) != 0)
                failed = 1;
        }
    }

    if (write_enable_may_be_set) {
        uint8_t status = 0u;
        if (io->wait_idle(io->context) != 0 ||
            io->command(io->context, S3_FLASH_CMD_WRDI, 0u, 0u) != 0 ||
            io->wait_idle(io->context) != 0 ||
            io->read_status1(io->context, &status) != 0 ||
            (status & S3_FLASH_STATUS_WEL) != 0u)
            failed = 1;
    }
    return failed ? -1 : 0;
}
#endif
