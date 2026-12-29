#ifndef MOONLAMP_WIFI_CREDENTIAL_RECORD_H
#define MOONLAMP_WIFI_CREDENTIAL_RECORD_H
#include <stddef.h>
#include <stdint.h>
#ifdef __cplusplus
extern "C" {
#endif
#define MOONLAMP_WIFI_SSID_MAX_BYTES 32U
#define MOONLAMP_WIFI_PASSWORD_MAX_BYTES 64U
#define MOONLAMP_WIFI_RECORD_HEADER_BYTES 7U
#define MOONLAMP_WIFI_RECORD_MAX_BYTES (MOONLAMP_WIFI_RECORD_HEADER_BYTES + MOONLAMP_WIFI_SSID_MAX_BYTES + MOONLAMP_WIFI_PASSWORD_MAX_BYTES)
#define MOONLAMP_WIFI_RECORD_VERSION 1U
typedef struct {
    uint8_t ssid_length;
    uint8_t password_length;
    uint8_t ssid[MOONLAMP_WIFI_SSID_MAX_BYTES];
    uint8_t password[MOONLAMP_WIFI_PASSWORD_MAX_BYTES];
} moonlamp_wifi_credentials_t;
typedef enum {
    MOONLAMP_WIFI_RECORD_OK = 0,
    MOONLAMP_WIFI_RECORD_INVALID_ARGUMENT,
    MOONLAMP_WIFI_RECORD_INVALID_LENGTH,
    MOONLAMP_WIFI_RECORD_BUFFER_TOO_SMALL,
    MOONLAMP_WIFI_RECORD_INVALID_FORMAT,
    MOONLAMP_WIFI_RECORD_UNSUPPORTED_VERSION
} moonlamp_wifi_record_result_t;
/* Bounded format codec only; no authentication policy, persistence or encryption. */
moonlamp_wifi_record_result_t moonlamp_wifi_record_encode(
    const moonlamp_wifi_credentials_t *credentials, uint8_t *output,
    size_t output_capacity, size_t *output_length);
/* Rejects trailing bytes; clears destination on failure. */
moonlamp_wifi_record_result_t moonlamp_wifi_record_decode(
    const uint8_t *record, size_t record_length,
    moonlamp_wifi_credentials_t *credentials);
#ifdef __cplusplus
}
#endif
#endif
