idf_component_register(
    SRCS "moonlamp_dashboard.c"
    INCLUDE_DIRS "include"
    PRIV_REQUIRES
        connectivity
        esp_app_format
        esp_event
        esp_http_server
        esp_netif
        esp_system
        esp_timer
        log
        mdns
)
