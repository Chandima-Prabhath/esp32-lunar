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
#include "freertos/event_groups.h"
#include "freertos/task.h"

#define RECONNECT_TASK_STACK_BYTES 3072U
#define RECONNECT_TASK_PRIORITY 4U
#define RECONNECT_INITIAL_DELAY_MS 1000U
#define RECONNECT_MAX_DELAY_MS 30000U

#define CONNECTIVITY_EVENT_DISCONNECTED (1UL << 0)
#define CONNECTIVITY_EVENT_GOT_IP       (1UL << 1)
#define CONNECTIVITY_STATE_MASK         (3UL << 0)
#define CONNECTIVITY_STATE_CONNECTING   (1UL << 0)
#define CONNECTIVITY_STATE_ONLINE       (2UL << 0)
#define CONNECTIVITY_STATE_RECONNECTING (3UL << 0)

static const char *TAG = "moon_connect";
static TaskHandle_t s_reconnect_task;
static EventGroupHandle_t s_state_events;
static bool s_started;

static void clear_bytes(void *buffer, size_t length)
{
    volatile uint8_t *bytes = (volatile uint8_t *)buffer;
    while (length > 0U) {
        *bytes++ = 0U;
        --length;
    }
}

static void set_connectivity_state(EventBits_t state)
{
    if (s_state_events != NULL) {
        xEventGroupClearBits(s_state_events, CONNECTIVITY_STATE_MASK);
        xEventGroupSetBits(s_state_events, state);
    }
}

static void on_wifi_event(
    void *argument, esp_event_base_t event_base, int32_t event_id,
    void *event_data)
{
    (void)argument;
    if (event_base == WIFI_EVENT && event_id == WIFI_EVENT_STA_DISCONNECTED) {
        const wifi_event_sta_disconnected_t *event =
            (const wifi_event_sta_disconnected_t *)event_data;
        set_connectivity_state(CONNECTIVITY_STATE_RECONNECTING);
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
        set_connectivity_state(CONNECTIVITY_STATE_ONLINE);
        if (event != NULL) {
            ESP_LOGI(TAG, "Station acquired IPv4 address: " IPSTR,
                     IP2STR(&event->ip_info.ip));
        } else {
            ESP_LOGI(TAG, "Station acquired IPv4 address");
        }
        if (s_reconnect_task != NULL) {
            xTaskNotify(s_reconnect_task, CONNECTIVITY_EVENT_GOT_IP, eSetBits);
        }
    }
}

static void reconnect_task(void *argument)
{
    (void)argument;
    uint32_t retry_delay_ms = RECONNECT_INITIAL_DELAY_MS;

    for (;;) {
        uint32_t events = 0U;
        (void)xTaskNotifyWait(0U, UINT32_MAX, &events, portMAX_DELAY);
        if ((events & CONNECTIVITY_EVENT_GOT_IP) != 0U) {
            retry_delay_ms = RECONNECT_INITIAL_DELAY_MS;
        }
        if ((events & CONNECTIVITY_EVENT_DISCONNECTED) == 0U) {
            continue;
        }

        while ((xEventGroupGetBits(s_state_events) &
                CONNECTIVITY_STATE_MASK) != CONNECTIVITY_STATE_ONLINE) {
            ESP_LOGI(TAG, "Reconnect scheduled in %" PRIu32 " ms",
                     retry_delay_ms);
            vTaskDelay(pdMS_TO_TICKS(retry_delay_ms));
            if ((xEventGroupGetBits(s_state_events) &
                 CONNECTIVITY_STATE_MASK) == CONNECTIVITY_STATE_ONLINE) {
                break;
            }

            const esp_err_t result = esp_wifi_connect();
            retry_delay_ms = retry_delay_ms >= RECONNECT_MAX_DELAY_MS / 2U
                                 ? RECONNECT_MAX_DELAY_MS
                                 : retry_delay_ms * 2U;
            if (result == ESP_OK) {
                break; /* Next driver disconnect advances the backoff. */
            }
            ESP_LOGW(TAG, "Reconnect request failed: %s",
                     esp_err_to_name(result));
        }
        if ((xEventGroupGetBits(s_state_events) &
             CONNECTIVITY_STATE_MASK) == CONNECTIVITY_STATE_ONLINE) {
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
    if (esp_netif_create_default_wifi_sta() == NULL) {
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
        IP_EVENT, IP_EVENT_STA_GOT_IP, &on_ip_event, NULL);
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

    s_state_events = xEventGroupCreate();
    if (s_state_events == NULL) {
        return ESP_ERR_NO_MEM;
    }
    set_connectivity_state(CONNECTIVITY_STATE_CONNECTING);

    if (xTaskCreate(reconnect_task, "moon_reconnect",
                    RECONNECT_TASK_STACK_BYTES, NULL,
                    RECONNECT_TASK_PRIORITY, &s_reconnect_task) != pdPASS) {
        s_reconnect_task = NULL;
        vEventGroupDelete(s_state_events);
        s_state_events = NULL;
        return ESP_ERR_NO_MEM;
    }

    result = esp_wifi_start();
    if (result != ESP_OK) {
        vTaskDelete(s_reconnect_task);
        s_reconnect_task = NULL;
        vEventGroupDelete(s_state_events);
        s_state_events = NULL;
        return result;
    }
    s_started = true;

    result = esp_wifi_connect();
    if (result != ESP_OK) {
        set_connectivity_state(CONNECTIVITY_STATE_RECONNECTING);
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
    if (s_state_events == NULL) {
        status->state = MOONLAMP_CONNECTIVITY_STOPPED;
        return ESP_OK;
    }

    const EventBits_t state =
        xEventGroupGetBits(s_state_events) & CONNECTIVITY_STATE_MASK;
    switch (state) {
    case CONNECTIVITY_STATE_CONNECTING:
        status->state = MOONLAMP_CONNECTIVITY_CONNECTING;
        break;
    case CONNECTIVITY_STATE_ONLINE:
        status->state = MOONLAMP_CONNECTIVITY_ONLINE;
        break;
    case CONNECTIVITY_STATE_RECONNECTING:
        status->state = MOONLAMP_CONNECTIVITY_RECONNECTING;
        break;
    default:
        status->state = MOONLAMP_CONNECTIVITY_STOPPED;
        break;
    }
    return ESP_OK;
}
