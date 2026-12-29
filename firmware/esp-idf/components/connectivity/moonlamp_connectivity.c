#include "moonlamp_connectivity.h"

#include <inttypes.h>
#include <stdbool.h>
#include <stdint.h>
#include <string.h>

#include "esp_event.h"
#include "esp_log.h"
#include "esp_netif.h"
#include "esp_wifi.h"
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"

#define RECONNECT_TASK_STACK_BYTES 3072U
#define RECONNECT_TASK_PRIORITY 4U
#define RECONNECT_INITIAL_DELAY_MS 1000U
#define RECONNECT_MAX_DELAY_MS 30000U
#define CONNECT_ATTEMPT_TIMEOUT_MS 30000U

#define CONNECTIVITY_EVENT_DISCONNECTED (1UL << 0)
#define CONNECTIVITY_EVENT_GOT_IP       (1UL << 1)
#define CONNECTIVITY_EVENT_IP_LOST      (1UL << 2)

static const char *TAG = "moon_connect";
static TaskHandle_t s_reconnect_task;
static esp_netif_t *s_sta_netif;
static portMUX_TYPE s_state_lock = portMUX_INITIALIZER_UNLOCKED;
static moonlamp_connectivity_state_t s_connectivity_state = MOONLAMP_CONNECTIVITY_STOPPED;
static bool s_started;

static void clear_bytes(void *buffer, size_t length)
{
    volatile uint8_t *bytes = (volatile uint8_t *)buffer;
    while (length > 0U) {
        *bytes++ = 0U;
        --length;
    }
}

static void set_connectivity_state(moonlamp_connectivity_state_t state)
{
    portENTER_CRITICAL(&s_state_lock);
    s_connectivity_state = state;
    portEXIT_CRITICAL(&s_state_lock);
}

static moonlamp_connectivity_state_t get_connectivity_state(void)
{
    moonlamp_connectivity_state_t state;
    portENTER_CRITICAL(&s_state_lock);
    state = s_connectivity_state;
    portEXIT_CRITICAL(&s_state_lock);
    return state;
}

static void on_wifi_event(
    void *argument, esp_event_base_t event_base, int32_t event_id,
    void *event_data)
{
    (void)argument;
    if (event_base == WIFI_EVENT && event_id == WIFI_EVENT_STA_DISCONNECTED) {
        const wifi_event_sta_disconnected_t *event =
            (const wifi_event_sta_disconnected_t *)event_data;
        set_connectivity_state(MOONLAMP_CONNECTIVITY_RECONNECTING);
        ESP_LOGW(TAG, "Station disconnected; reason=%u",
                 event != NULL ? (unsigned)event->reason : 0U);
        if (s_reconnect_task != NULL) {
            xTaskNotify(s_reconnect_task,
                        CONNECTIVITY_EVENT_DISCONNECTED, eSetBits);
        }
    }
}

static void on_ip_event(
    void *argument, esp_event_base_t event_base, int32_t event_id,
    void *event_data)
{
    (void)argument;
    if (event_base == IP_EVENT && event_id == IP_EVENT_STA_GOT_IP) {
        const ip_event_got_ip_t *event =
            (const ip_event_got_ip_t *)event_data;
        set_connectivity_state(MOONLAMP_CONNECTIVITY_ONLINE);
        if (event != NULL) {
            ESP_LOGI(TAG, "Station acquired IPv4 address: " IPSTR,
                     IP2STR(&event->ip_info.ip));
        } else {
            ESP_LOGI(TAG, "Station acquired IPv4 address");
        }
        if (s_reconnect_task != NULL) {
            xTaskNotify(s_reconnect_task, CONNECTIVITY_EVENT_GOT_IP, eSetBits);
        }
    } else if (event_base == IP_EVENT && event_id == IP_EVENT_STA_LOST_IP) {
        /*
         * LOST_IP is delayed by the netif lost-IP timer. The station may
         * already have reacquired an address by the time this event is
         * dispatched, so reject a stale notification using the live netif.
         * IP events are dispatched serially by the default event loop.
         */
        esp_netif_ip_info_t ip_info = {0};
        if (s_sta_netif != NULL &&
            esp_netif_get_ip_info(s_sta_netif, &ip_info) == ESP_OK &&
            ip_info.ip.addr != 0U) {
            ESP_LOGD(TAG, "Ignoring stale lost-IP event; IPv4 is present");
            return;
        }

        set_connectivity_state(MOONLAMP_CONNECTIVITY_RECONNECTING);
        ESP_LOGW(TAG, "Station lost its IPv4 address");
        if (s_reconnect_task != NULL) {
            xTaskNotify(s_reconnect_task, CONNECTIVITY_EVENT_IP_LOST, eSetBits);
        }
    }
}

static void reconnect_task(void *argument)
{
    (void)argument;
    uint32_t retry_delay_ms = RECONNECT_INITIAL_DELAY_MS;

    for (;;) {
        uint32_t events = 0U;
        const BaseType_t notified = xTaskNotifyWait(
            0U, UINT32_MAX, &events,
            pdMS_TO_TICKS(CONNECT_ATTEMPT_TIMEOUT_MS));

        if (notified != pdTRUE &&
            get_connectivity_state() != MOONLAMP_CONNECTIVITY_ONLINE) {
            /*
             * A successful esp_wifi_connect() only confirms that the request
             * was accepted. Association and DHCP may still be pending. Bound
             * that entire attempt so a silent/missing DHCP response cannot
             * leave the lifecycle waiting forever.
             *
             * Check the netif as well as the event-driven state: the IPv4
             * event may be queued while the address is already installed.
             */
            esp_netif_ip_info_t ip_info = {0};
            if (s_sta_netif != NULL &&
                esp_netif_get_ip_info(s_sta_netif, &ip_info) == ESP_OK &&
                ip_info.ip.addr != 0U) {
                set_connectivity_state(MOONLAMP_CONNECTIVITY_ONLINE);
                retry_delay_ms = RECONNECT_INITIAL_DELAY_MS;
                continue;
            }

            if (get_connectivity_state() == MOONLAMP_CONNECTIVITY_ONLINE) {
                retry_delay_ms = RECONNECT_INITIAL_DELAY_MS;
                continue;
            }

            ESP_LOGW(TAG,
                     "No IPv4 address within %" PRIu32
                     " ms; restarting station attempt",
                     (uint32_t)CONNECT_ATTEMPT_TIMEOUT_MS);
            set_connectivity_state(MOONLAMP_CONNECTIVITY_RECONNECTING);
            const esp_err_t disconnect_result = esp_wifi_disconnect();
            if (disconnect_result != ESP_OK) {
                ESP_LOGW(TAG, "Timed-out station disconnect request: %s",
                         esp_err_to_name(disconnect_result));
            }

            /*
             * Wake the owner even if the driver does not emit a disconnect
             * event (for example, when the attempt never associated). A later
             * driver event coalesces into the same notification bit.
             */
            xTaskNotify(s_reconnect_task,
                        CONNECTIVITY_EVENT_DISCONNECTED, eSetBits);
            continue;
        }

        /*
         * LOST_IP is a delayed indication, not a reconnect command. The
         * callback has already moved public status out of ONLINE. Do not
         * disconnect here: a GOT_IP event may be arriving concurrently after
         * the lost-IP notification was queued. Return to the bounded wait;
         * its timeout checks the live netif before restarting the station.
         * If GOT_IP was coalesced into this notification, it wins.
         */
        if ((events & CONNECTIVITY_EVENT_GOT_IP) != 0U) {
            esp_netif_ip_info_t ip_info = {0};
            if (s_sta_netif != NULL &&
                esp_netif_get_ip_info(s_sta_netif, &ip_info) == ESP_OK &&
                ip_info.ip.addr != 0U) {
                set_connectivity_state(MOONLAMP_CONNECTIVITY_ONLINE);
                retry_delay_ms = RECONNECT_INITIAL_DELAY_MS;
                continue;
            }
        }
        if ((events & CONNECTIVITY_EVENT_IP_LOST) != 0U &&
            (events & CONNECTIVITY_EVENT_DISCONNECTED) == 0U) {
            continue;
        }

        if ((events & CONNECTIVITY_EVENT_GOT_IP) != 0U) {
            retry_delay_ms = RECONNECT_INITIAL_DELAY_MS;
        }
        if ((events & CONNECTIVITY_EVENT_DISCONNECTED) == 0U) {
            continue;
        }

        while (get_connectivity_state() != MOONLAMP_CONNECTIVITY_ONLINE) {
            ESP_LOGI(TAG, "Reconnect scheduled in %" PRIu32 " ms",
                     retry_delay_ms);
            vTaskDelay(pdMS_TO_TICKS(retry_delay_ms));
            if (get_connectivity_state() == MOONLAMP_CONNECTIVITY_ONLINE) {
                break;
            }

            const esp_err_t result = esp_wifi_connect();
            retry_delay_ms = retry_delay_ms >= RECONNECT_MAX_DELAY_MS / 2U
                                 ? RECONNECT_MAX_DELAY_MS
                                 : retry_delay_ms * 2U;
            if (result == ESP_OK) {
                break; /* The bounded attempt wait handles association + DHCP. */
            }
            ESP_LOGW(TAG, "Reconnect request failed: %s",
                     esp_err_to_name(result));
        }
        if (get_connectivity_state() == MOONLAMP_CONNECTIVITY_ONLINE) {
            retry_delay_ms = RECONNECT_INITIAL_DELAY_MS;
        }
    }
}

esp_err_t moonlamp_connectivity_start(
    const moonlamp_wifi_credentials_t *credentials)
{
    esp_err_t result;
    wifi_config_t wifi_config = {0};

    if (credentials == NULL || credentials->ssid_length == 0U ||
        credentials->ssid_length > MOONLAMP_WIFI_SSID_MAX_BYTES ||
        credentials->password_length > MOONLAMP_WIFI_PASSWORD_MAX_BYTES) {
        return ESP_ERR_INVALID_ARG;
    }
    if (s_started) {
        return ESP_ERR_INVALID_STATE;
    }

    result = esp_netif_init();
    if (result != ESP_OK) {
        return result;
    }
    result = esp_event_loop_create_default();
    if (result != ESP_OK) {
        return result;
    }
    s_sta_netif = esp_netif_create_default_wifi_sta();
    if (s_sta_netif == NULL) {
        return ESP_FAIL;
    }

    const wifi_init_config_t init_config = WIFI_INIT_CONFIG_DEFAULT();
    result = esp_wifi_init(&init_config);
    if (result != ESP_OK) {
        return result;
    }
    result = esp_event_handler_register(
        WIFI_EVENT, ESP_EVENT_ANY_ID, &on_wifi_event, NULL);
    if (result != ESP_OK) {
        return result;
    }
    /*
     * The handler processes both GOT_IP and LOST_IP. Register for the IP
     * event base rather than only GOT_IP, otherwise lease-loss recovery is
     * silently unreachable.
     */
    result = esp_event_handler_register(
        IP_EVENT, ESP_EVENT_ANY_ID, &on_ip_event, NULL);
    if (result != ESP_OK) {
        return result;
    }
    result = esp_wifi_set_storage(WIFI_STORAGE_RAM);
    if (result != ESP_OK) {
        return result;
    }
    result = esp_wifi_set_mode(WIFI_MODE_STA);
    if (result != ESP_OK) {
        return result;
    }

    memcpy(wifi_config.sta.ssid, credentials->ssid,
           credentials->ssid_length);
    memcpy(wifi_config.sta.password, credentials->password,
           credentials->password_length);
    wifi_config.sta.threshold.authmode = WIFI_AUTH_OPEN;
    result = esp_wifi_set_config(WIFI_IF_STA, &wifi_config);
    clear_bytes(&wifi_config, sizeof(wifi_config));
    if (result != ESP_OK) {
        return result;
    }

    set_connectivity_state(MOONLAMP_CONNECTIVITY_CONNECTING);

    if (xTaskCreate(reconnect_task, "moon_reconnect",
                    RECONNECT_TASK_STACK_BYTES, NULL,
                    RECONNECT_TASK_PRIORITY, &s_reconnect_task) != pdPASS) {
        s_reconnect_task = NULL;
        set_connectivity_state(MOONLAMP_CONNECTIVITY_STOPPED);
        return ESP_ERR_NO_MEM;
    }

    result = esp_wifi_start();
    if (result != ESP_OK) {
        vTaskDelete(s_reconnect_task);
        s_reconnect_task = NULL;
        set_connectivity_state(MOONLAMP_CONNECTIVITY_STOPPED);
        return result;
    }
    s_started = true;

    result = esp_wifi_connect();
    if (result != ESP_OK) {
        set_connectivity_state(MOONLAMP_CONNECTIVITY_RECONNECTING);
        ESP_LOGW(TAG, "Initial connect request failed: %s",
                 esp_err_to_name(result));
        xTaskNotify(s_reconnect_task, CONNECTIVITY_EVENT_DISCONNECTED, eSetBits);
    }
    ESP_LOGI(TAG, "Station-only connectivity started");
    return ESP_OK;
}

esp_err_t moonlamp_connectivity_get_status(
    moonlamp_connectivity_status_t *status)
{
    if (status == NULL) {
        return ESP_ERR_INVALID_ARG;
    }
    status->state = get_connectivity_state();
    return ESP_OK;
}
