#include "moonlamp_product_config_storage.h"

#include <string.h>
#include "nvs.h"
#include "nvs_flash.h"

#define PRODUCT_NVS_PARTITION "nvs_product"
#define PRODUCT_NVS_NAMESPACE "product"
#define WIFI_CREDENTIALS_KEY "wifi_v1"

static bool s_initialized;

static void secure_clear(void *buffer, size_t length)
{
    volatile unsigned char *cursor = (volatile unsigned char *)buffer;
    while (length > 0U) {
        *cursor++ = 0U;
        --length;
    }
}

static bool credentials_equal(
    const moonlamp_wifi_credentials_t *left,
    const moonlamp_wifi_credentials_t *right)
{
    return left->ssid_length == right->ssid_length &&
           left->password_length == right->password_length &&
           memcmp(left->ssid, right->ssid, left->ssid_length) == 0 &&
           memcmp(left->password, right->password, left->password_length) == 0;
}

esp_err_t moonlamp_product_config_storage_init(void)
{
    if (s_initialized) {
        return ESP_OK;
    }

    /* Never erase on NVS_NO_FREE_PAGES, NEW_VERSION_FOUND, or other errors. */
    const esp_err_t result = nvs_flash_init_partition(PRODUCT_NVS_PARTITION);
    if (result == ESP_OK) {
        s_initialized = true;
    }
    return result;
}

esp_err_t moonlamp_product_config_load_wifi_credentials(
    moonlamp_wifi_credentials_t *credentials,
    bool *has_credentials)
{
    nvs_handle_t handle = 0;
    uint8_t record[MOONLAMP_WIFI_RECORD_MAX_BYTES] = {0};
    size_t record_length = 0U;
    esp_err_t result;

    if (credentials == NULL || has_credentials == NULL) {
        return ESP_ERR_INVALID_ARG;
    }
    memset(credentials, 0, sizeof(*credentials));
    *has_credentials = false;

    if (!s_initialized) {
        return ESP_ERR_INVALID_STATE;
    }

    result = nvs_open_from_partition(
        PRODUCT_NVS_PARTITION, PRODUCT_NVS_NAMESPACE, NVS_READONLY, &handle);
    if (result == ESP_ERR_NVS_NOT_FOUND) {
        return ESP_OK;
    }
    if (result != ESP_OK) {
        return result;
    }

    result = nvs_get_blob(handle, WIFI_CREDENTIALS_KEY, NULL, &record_length);
    if (result == ESP_ERR_NVS_NOT_FOUND) {
        nvs_close(handle);
        return ESP_OK;
    }
    if (result != ESP_OK) {
        nvs_close(handle);
        return result;
    }
    if (record_length == 0U ||
        record_length > MOONLAMP_WIFI_RECORD_MAX_BYTES) {
        nvs_close(handle);
        return ESP_ERR_INVALID_SIZE;
    }

    result = nvs_get_blob(handle, WIFI_CREDENTIALS_KEY, record, &record_length);
    nvs_close(handle);

    if (result == ESP_OK) {
        const moonlamp_wifi_record_result_t decoded =
            moonlamp_wifi_record_decode(record, record_length, credentials);
        if (decoded != MOONLAMP_WIFI_RECORD_OK) {
            result = ESP_ERR_INVALID_RESPONSE;
        } else {
            *has_credentials = true;
        }
    }

    secure_clear(record, sizeof(record));
    if (result != ESP_OK) {
        secure_clear(credentials, sizeof(*credentials));
    }
    return result;
}

esp_err_t moonlamp_product_config_store_wifi_credentials(
    const moonlamp_wifi_credentials_t *credentials)
{
    nvs_handle_t handle = 0;
    uint8_t record[MOONLAMP_WIFI_RECORD_MAX_BYTES] = {0};
    uint8_t readback[MOONLAMP_WIFI_RECORD_MAX_BYTES] = {0};
    moonlamp_wifi_credentials_t decoded = {0};
    size_t record_length = 0U;
    size_t readback_length = 0U;
    esp_err_t result;

    if (credentials == NULL) {
        return ESP_ERR_INVALID_ARG;
    }
    if (!s_initialized) {
        return ESP_ERR_INVALID_STATE;
    }

    const moonlamp_wifi_record_result_t encoded =
        moonlamp_wifi_record_encode(credentials, record, sizeof(record),
                                    &record_length);
    if (encoded != MOONLAMP_WIFI_RECORD_OK) {
        secure_clear(record, sizeof(record));
        return ESP_ERR_INVALID_ARG;
    }

    result = nvs_open_from_partition(
        PRODUCT_NVS_PARTITION, PRODUCT_NVS_NAMESPACE, NVS_READWRITE, &handle);
    if (result != ESP_OK) {
        goto cleanup;
    }

    result = nvs_set_blob(handle, WIFI_CREDENTIALS_KEY, record, record_length);
    if (result != ESP_OK) {
        goto close_and_cleanup;
    }
    result = nvs_commit(handle);
    if (result != ESP_OK) {
        goto close_and_cleanup;
    }

    /* Verify the committed bytes and their decoded meaning. */
    result = nvs_get_blob(handle, WIFI_CREDENTIALS_KEY, NULL, &readback_length);
    if (result != ESP_OK) {
        goto close_and_cleanup;
    }
    if (readback_length != record_length ||
        readback_length > sizeof(readback)) {
        result = ESP_ERR_INVALID_SIZE;
        goto close_and_cleanup;
    }
    result = nvs_get_blob(handle, WIFI_CREDENTIALS_KEY, readback,
                          &readback_length);
    if (result != ESP_OK) {
        goto close_and_cleanup;
    }
    if (readback_length != record_length ||
        memcmp(record, readback, record_length) != 0 ||
        moonlamp_wifi_record_decode(readback, readback_length, &decoded) !=
            MOONLAMP_WIFI_RECORD_OK ||
        !credentials_equal(credentials, &decoded)) {
        result = ESP_ERR_INVALID_RESPONSE;
    }

close_and_cleanup:
    nvs_close(handle);
cleanup:
    secure_clear(record, sizeof(record));
    secure_clear(readback, sizeof(readback));
    secure_clear(&decoded, sizeof(decoded));
    return result;
}
