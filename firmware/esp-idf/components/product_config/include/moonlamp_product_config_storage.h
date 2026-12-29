#ifndef MOONLAMP_PRODUCT_CONFIG_STORAGE_H
#define MOONLAMP_PRODUCT_CONFIG_STORAGE_H

#include <stdbool.h>
#include "esp_err.h"
#include "moonlamp_wifi_credential_record.h"

#ifdef __cplusplus
extern "C" {
#endif

/* Development storage only: dedicated product NVS, currently plaintext.
 * Never initializes or erases framework/default NVS. Call init once before
 * load/store. Callers must serialize access.
 */
esp_err_t moonlamp_product_config_storage_init(void);

/* ESP_OK + has_credentials=false means no record. Corruption and NVS errors
 * are returned without erasing data.
 */
esp_err_t moonlamp_product_config_load_wifi_credentials(
    moonlamp_wifi_credentials_t *credentials, bool *has_credentials);

/* Caller must test candidate credentials before persisting them. */
esp_err_t moonlamp_product_config_store_wifi_credentials(
    const moonlamp_wifi_credentials_t *credentials);

#ifdef __cplusplus
}
#endif
#endif
