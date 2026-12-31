idf_component_register(
    SRCS "main.c"
    INCLUDE_DIRS "."
    PRIV_REQUIRES
        app_update
        connectivity
        dashboard
        esp_app_format
        esp_hw_support
        esp_system
        heap
        log
        ota
        product_config
        spi_flash
)
