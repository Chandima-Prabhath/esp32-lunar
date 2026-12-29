idf_component_register(
    SRCS
        "moonlamp_wifi_credential_record.c"
        "moonlamp_product_config_storage.c"
    INCLUDE_DIRS "include"
    PRIV_REQUIRES nvs_flash
)
