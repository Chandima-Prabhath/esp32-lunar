#ifndef MOONLAMP_CONNECTIVITY_H
#define MOONLAMP_CONNECTIVITY_H

#include "esp_err.h"
#include "moonlamp_wifi_credential_record.h"

#ifdef __cplusplus
extern "C" {
#endif

/*
 * Start the normal station-only network lifecycle using the supplied active
 * credentials. Credentials are copied into the ESP-IDF driver configuration
 * and are not retained by this component.
 *
 * The function initializes the default event loop, esp-netif and Wi-Fi
 * station. It never starts SoftAP or a provisioning service.
 */
esp_err_t moonlamp_connectivity_start(
    const moonlamp_wifi_credentials_t *credentials);

#ifdef __cplusplus
}
#endif

#endif
