idf_component_register(
    SRCS
        "moonlamp_connectivity.c"
        "moonlamp_reconnect_policy.c"
    INCLUDE_DIRS "include"
    REQUIRES
        product_config
    PRIV_REQUIRES
        esp_event
        esp_netif
        nvs_flash
        esp_wifi
        freertos
        log
)
