#ifndef MOONLAMP_OTA_MANIFEST_H
#define MOONLAMP_OTA_MANIFEST_H
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#ifdef __cplusplus
extern "C" {
#endif
#define MOONLAMP_OTA_MANIFEST_BODY_SIZE 152U
#define MOONLAMP_OTA_SIGNATURE_SIZE 64U
#define MOONLAMP_OTA_SIGNED_MANIFEST_SIZE 216U
typedef enum { MOONLAMP_OTA_CHANNEL_STABLE = 1, MOONLAMP_OTA_CHANNEL_DEVELOPMENT = 2 } moonlamp_ota_channel_t;
typedef struct {
 uint32_t firmware_version, security_version;
 moonlamp_ota_channel_t channel;
 uint8_t mcu_family;
 uint16_t mcu_variant, hardware_revision_min, hardware_revision_max;
 uint16_t silicon_revision_min, silicon_revision_max, bootloader_abi;
 uint32_t minimum_flash_bytes, image_size;
 uint8_t product_id[16], board_id[24], layout_id[16], image_sha256[32], key_id[8];
 uint8_t signature[MOONLAMP_OTA_SIGNATURE_SIZE];
} moonlamp_ota_manifest_t;
bool moonlamp_ota_manifest_parse(const uint8_t *raw, size_t length, moonlamp_ota_manifest_t *out);
bool moonlamp_ota_manifest_verify(const uint8_t *raw, size_t length);
#ifdef __cplusplus
}
#endif
#endif
