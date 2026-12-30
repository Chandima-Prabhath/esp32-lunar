#include <inttypes.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#include "esp_app_desc.h"
#include "esp_chip_info.h"
#include "esp_err.h"
#include "esp_flash.h"
#include "esp_heap_caps.h"
#include "esp_log.h"
#include "esp_system.h"
#include "moonlamp_connectivity.h"
#include "moonlamp_dashboard.h"
#include "moonlamp_product_config_storage.h"

static const char *TAG = "moon_lamp";

static void clear_credentials(moonlamp_wifi_credentials_t *credentials)
{
    volatile uint8_t *bytes = (volatile uint8_t *)credentials;
    for (size_t i = 0; i < sizeof(*credentials); ++i) {
        bytes[i] = 0U;
    }
}

void app_main(void)
{
    const esp_app_desc_t *app = esp_app_get_description();
    esp_chip_info_t chip = {0};
    uint32_t flash_bytes = 0;

    esp_chip_info(&chip);

    ESP_LOGI(TAG, "Moon Lamp firmware starting");
    ESP_LOGI(TAG, "Application: %s %s", app->project_name, app->version);
    ESP_LOGI(TAG, "ESP-IDF: %s", app->idf_ver);
    ESP_LOGI(TAG, "Chip: cores=%d revision=%d features=0x%08" PRIx32,
             chip.cores, chip.revision, chip.features);
    ESP_LOGI(TAG, "Reset reason: %d", (int)esp_reset_reason());

    const esp_err_t flash_result = esp_flash_get_physical_size(NULL, &flash_bytes);
    if (flash_result == ESP_OK) {
        ESP_LOGI(TAG, "Physical flash: %" PRIu32 " bytes", flash_bytes);
    } else {
        ESP_LOGE(TAG, "Physical flash detection failed: %s",
                 esp_err_to_name(flash_result));
    }

    ESP_LOGI(TAG, "Heap at app start: free=%u bytes minimum_free=%u bytes",
             (unsigned)esp_get_free_heap_size(),
             (unsigned)esp_get_minimum_free_heap_size());

    const esp_err_t init_result = moonlamp_product_config_storage_init();
    if (init_result != ESP_OK) {
        ESP_LOGE(TAG,
                 "Product NVS unavailable; flash preserved without erase: %s",
                 esp_err_to_name(init_result));
    } else {
        moonlamp_wifi_credentials_t credentials = {0};
        bool has_credentials = false;
        const esp_err_t load_result =
            moonlamp_product_config_load_wifi_credentials(
                &credentials, &has_credentials);

        if (load_result != ESP_OK) {
            ESP_LOGE(TAG,
                     "Product configuration read failed; stored data preserved: %s",
                     esp_err_to_name(load_result));
        } else if (!has_credentials) {
            ESP_LOGI(TAG,
                     "No saved Wi-Fi credentials; station networking remains stopped");
        } else {
            const esp_err_t connectivity_result =
                moonlamp_connectivity_start(&credentials);
            if (connectivity_result != ESP_OK) {
                ESP_LOGE(TAG, "Station startup failed: %s",
                         esp_err_to_name(connectivity_result));
            }
        }

        clear_credentials(&credentials);
    }

    const esp_err_t dashboard_result = moonlamp_dashboard_init();
    if (dashboard_result != ESP_OK) {
        ESP_LOGE(TAG, "Local dashboard initialization failed: %s",
                 esp_err_to_name(dashboard_result));
    }

    ESP_LOGI(TAG, "Firmware startup complete; lamp output remains disabled");
}
