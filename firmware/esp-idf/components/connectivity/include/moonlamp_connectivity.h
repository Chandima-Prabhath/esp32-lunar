#ifndef MOONLAMP_CONNECTIVITY_H
#define MOONLAMP_CONNECTIVITY_H

#include "esp_err.h"
#include "moonlamp_wifi_credential_record.h"

#ifdef __cplusplus
extern "C" {
#endif

typedef enum {
    MOONLAMP_CONNECTIVITY_STOPPED = 0,
    MOONLAMP_CONNECTIVITY_CONNECTING,
    MOONLAMP_CONNECTIVITY_ONLINE,
    MOONLAMP_CONNECTIVITY_RECONNECTING
} moonlamp_connectivity_state_t;

typedef struct {
    moonlamp_connectivity_state_t state;
} moonlamp_connectivity_status_t;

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

/*
 * Read the current connectivity lifecycle state.
 *
 * ONLINE means the station has acquired an IPv4 address; it does not assert
 * Internet/WAN reachability. STOPPED means this component has not completed
 * station startup (including the normal no-credentials case).
 *
 * The snapshot is safe to read from application tasks and event handlers.
 */
esp_err_t moonlamp_connectivity_get_status(
    moonlamp_connectivity_status_t *status);

#ifdef __cplusplus
}
#endif

#endif
