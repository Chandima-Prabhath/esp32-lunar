#include "moonlamp_wifi_credential_record.h"
#include <string.h>
static const uint8_t RECORD_MAGIC[4] = {'M','L','W','C'};
static int valid_lengths(const moonlamp_wifi_credentials_t *c) {
    return c != NULL && c->ssid_length >= 1U &&
        c->ssid_length <= MOONLAMP_WIFI_SSID_MAX_BYTES &&
        c->password_length <= MOONLAMP_WIFI_PASSWORD_MAX_BYTES;
}
moonlamp_wifi_record_result_t moonlamp_wifi_record_encode(
    const moonlamp_wifi_credentials_t *c, uint8_t *out,
    size_t capacity, size_t *out_length) {
    size_t required;
    if (out_length != NULL) *out_length = 0U;
    if (c == NULL || out == NULL || out_length == NULL)
        return MOONLAMP_WIFI_RECORD_INVALID_ARGUMENT;
    if (!valid_lengths(c)) return MOONLAMP_WIFI_RECORD_INVALID_LENGTH;
    required = MOONLAMP_WIFI_RECORD_HEADER_BYTES +
        (size_t)c->ssid_length + (size_t)c->password_length;
    if (capacity < required) return MOONLAMP_WIFI_RECORD_BUFFER_TOO_SMALL;
    memcpy(out, RECORD_MAGIC, sizeof(RECORD_MAGIC));
    out[4] = MOONLAMP_WIFI_RECORD_VERSION;
    out[5] = c->ssid_length;
    out[6] = c->password_length;
    memcpy(&out[MOONLAMP_WIFI_RECORD_HEADER_BYTES], c->ssid, c->ssid_length);
    memcpy(&out[MOONLAMP_WIFI_RECORD_HEADER_BYTES + c->ssid_length],
           c->password, c->password_length);
    *out_length = required;
    return MOONLAMP_WIFI_RECORD_OK;
}
moonlamp_wifi_record_result_t moonlamp_wifi_record_decode(
    const uint8_t *record, size_t length, moonlamp_wifi_credentials_t *c) {
    size_t expected;
    uint8_t ssid_length, password_length;
    if (c == NULL) return MOONLAMP_WIFI_RECORD_INVALID_ARGUMENT;
    memset(c, 0, sizeof(*c));
    if (record == NULL) return MOONLAMP_WIFI_RECORD_INVALID_ARGUMENT;
    if (length < MOONLAMP_WIFI_RECORD_HEADER_BYTES ||
        memcmp(record, RECORD_MAGIC, sizeof(RECORD_MAGIC)) != 0)
        return MOONLAMP_WIFI_RECORD_INVALID_FORMAT;
    if (record[4] != MOONLAMP_WIFI_RECORD_VERSION)
        return MOONLAMP_WIFI_RECORD_UNSUPPORTED_VERSION;
    ssid_length = record[5];
    password_length = record[6];
    if (ssid_length == 0U || ssid_length > MOONLAMP_WIFI_SSID_MAX_BYTES ||
        password_length > MOONLAMP_WIFI_PASSWORD_MAX_BYTES)
        return MOONLAMP_WIFI_RECORD_INVALID_LENGTH;
    expected = MOONLAMP_WIFI_RECORD_HEADER_BYTES +
        (size_t)ssid_length + (size_t)password_length;
    if (length != expected) return MOONLAMP_WIFI_RECORD_INVALID_FORMAT;
    c->ssid_length = ssid_length;
    c->password_length = password_length;
    memcpy(c->ssid, &record[MOONLAMP_WIFI_RECORD_HEADER_BYTES], ssid_length);
    memcpy(c->password, &record[MOONLAMP_WIFI_RECORD_HEADER_BYTES + ssid_length],
           password_length);
    return MOONLAMP_WIFI_RECORD_OK;
}
