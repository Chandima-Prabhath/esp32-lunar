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
#endif
