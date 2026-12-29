#include "moonlamp_connectivity.h"
#include "moonlamp_reconnect_policy.h"

#include <inttypes.h>
#include <stdbool.h>
#include <stdint.h>
#include <string.h>

#include "esp_event.h"
#include "esp_log.h"
#include "esp_netif.h"
#include "esp_wifi.h"
#include "nvs_flash.h"
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"

#define RECONNECT_TASK_STACK_BYTES 3072U
#define RECONNECT_TASK_PRIORITY 4U
#define CONNECT_ATTEMPT_TIMEOUT_MS 30000U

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

static bool station_has_ipv4(void)
{
    esp_netif_ip_info_t ip_info = {0};
    return s_sta_netif != NULL &&
           esp_netif_get_ip_info(s_sta_netif, &ip_info) == ESP_OK &&
           ip_info.ip.addr != 0U;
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
                        MOONLAMP_RECONNECT_EVENT_DISCONNECTED, eSetBits);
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
            xTaskNotify(s_reconnect_task,
                        MOONLAMP_RECONNECT_EVENT_GOT_IP, eSetBits);
        }
    } else if (event_base == IP_EVENT && event_id == IP_EVENT_STA_LOST_IP) {
        /*
         * LOST_IP is delayed by the netif lost-IP timer. The station may
         * already have reacquired an address by the time this event is
         * dispatched, so reject a stale notification using the live netif.
         */
        if (station_has_ipv4()) {
            ESP_LOGD(TAG, "Ignoring stale lost-IP event; IPv4 is present");
            return;
        }

        set_connectivity_state(MOONLAMP_CONNECTIVITY_RECONNECTING);
        ESP_LOGW(TAG, "Station lost its IPv4 address");
        if (s_reconnect_task != NULL) {
            xTaskNotify(s_reconnect_task,
                        MOONLAMP_RECONNECT_EVENT_IP_LOST, eSetBits);
        }
    }
}

static void reconnect_task(void *argument)
{
    (void)argument;
    uint32_t retry_delay_ms = MOONLAMP_RECONNECT_INITIAL_DELAY_MS;

    for (;;) {
        uint32_t events = 0U;
        const BaseType_t notified = xTaskNotifyWait(
            0U, UINT32_MAX, &events,
            pdMS_TO_TICKS(CONNECT_ATTEMPT_TIMEOUT_MS));
        const bool timed_out = notified != pdTRUE;
        const moonlamp_reconnect_decision_t decision =
            moonlamp_reconnect_policy_decide(
                events, timed_out,
                get_connectivity_state() == MOONLAMP_CONNECTIVITY_ONLINE,
                station_has_ipv4());

        if (decision.action == MOONLAMP_RECONNECT_ACTION_ONLINE) {
            set_connectivity_state(MOONLAMP_CONNECTIVITY_ONLINE);
            if (decision.reset_backoff) {
                retry_delay_ms = MOONLAMP_RECONNECT_INITIAL_DELAY_MS;
            }
            continue;
        }

        if (decision.action == MOONLAMP_RECONNECT_ACTION_WAIT) {
            continue;
        }

        if (decision.action == MOONLAMP_RECONNECT_ACTION_RESTART_TIMEOUT) {
            /*
             * Close the window between the policy snapshot above and the
             * driver call: GOT_IP may have been dispatched in that interval.
             * This narrows, but cannot make atomic, the race with Wi-Fi events.
             */
            if (get_connectivity_state() == MOONLAMP_CONNECTIVITY_ONLINE ||
                station_has_ipv4()) {
                set_connectivity_state(MOONLAMP_CONNECTIVITY_ONLINE);
                retry_delay_ms = MOONLAMP_RECONNECT_INITIAL_DELAY_MS;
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
             * Wake the owner even if the driver emits no disconnect event.
             * Any later driver event safely coalesces into this notification.
             */
            xTaskNotify(s_reconnect_task,
                        MOONLAMP_RECONNECT_EVENT_DISCONNECTED, eSetBits);
            continue;
        }

        if (decision.reset_backoff) {
            retry_delay_ms = MOONLAMP_RECONNECT_INITIAL_DELAY_MS;
        }

        while (get_connectivity_state() != MOONLAMP_CONNECTIVITY_ONLINE) {
            ESP_LOGI(TAG, "Reconnect scheduled in %" PRIu32 " ms",
                     retry_delay_ms);
            vTaskDelay(pdMS_TO_TICKS(retry_delay_ms));
            if (get_connectivity_state() == MOONLAMP_CONNECTIVITY_ONLINE) {
                break;
            }

            const esp_err_t result = esp_wifi_connect();
            retry_delay_ms =
                moonlamp_reconnect_policy_next_delay_ms(retry_delay_ms);
            if (result == ESP_OK) {
                break; /* Bounded wait covers association and DHCP. */
            }
            ESP_LOGW(TAG, "Reconnect request failed: %s",
                     esp_err_to_name(result));
        }
        if (get_connectivity_state() == MOONLAMP_CONNECTIVITY_ONLINE) {
            retry_delay_ms = MOONLAMP_RECONNECT_INITIAL_DELAY_MS;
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

    /*
     * ESP-IDF's Wi-Fi driver uses the default system NVS partition during
     * initialization, even though product credentials are supplied directly
     * and Wi-Fi configuration storage is switched to RAM below. Initialize
     * the system partition without erasing or repairing it automatically.
     */
    result = nvs_flash_init();
    if (result != ESP_OK) {
        ESP_LOGE(TAG, "System NVS initialization failed: %s",
                 esp_err_to_name(result));
        return result;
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
        xTaskNotify(s_reconnect_task,
                    MOONLAMP_RECONNECT_EVENT_DISCONNECTED, eSetBits);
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
