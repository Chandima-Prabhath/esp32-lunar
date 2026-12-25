#pragma once

#include <stdint.h>
#include "image_descriptor.h"

enum boot_platform_log_event {
    BOOT_LOG_STATE_WRITE_ERROR = 1,
    BOOT_LOG_ROLLBACK = 2,
    BOOT_LOG_SLOT_START = 3,
    BOOT_LOG_SLOT_INVALID = 4,
    BOOT_LOG_NO_VALID_IMAGE = 5
};

// Hardware boundary implemented once per MCU family. Shared boot policy must
// not contain ROM addresses, eFuse layouts, register addresses or RAM maps.
void boot_platform_init(void);
int boot_platform_flash_read(uint32_t address, uint32_t *destination, uint32_t length);
int boot_platform_flash_write(uint32_t address, const uint32_t *source, uint32_t length);
int boot_platform_flash_erase(uint32_t address);
void boot_platform_get_image_identity(struct boot_image_identity *identity);
int boot_platform_segment_valid(uint32_t address, uint32_t length);
int boot_platform_entry_valid(uint32_t address);
void boot_platform_copy_to_ram(uint32_t address, const uint32_t *source, uint32_t length);
void boot_platform_log(enum boot_platform_log_event event, uint32_t value);
void boot_platform_uart_flush(void);
void boot_platform_jump(uint32_t entry) __attribute__((noreturn));
