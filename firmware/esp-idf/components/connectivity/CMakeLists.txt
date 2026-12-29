idf_component_register(
    SRCS "moonlamp_connectivity.c"
    INCLUDE_DIRS "include"
    REQUIRES
        product_config
    PRIV_REQUIRES
        esp_event
        esp_netif
        esp_wifi
        freertos
        log
)
