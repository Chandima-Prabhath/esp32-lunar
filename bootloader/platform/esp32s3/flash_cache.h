#ifndef LUNAR_ESP32S3_FLASH_CACHE_H
#define LUNAR_ESP32S3_FLASH_CACHE_H
#include <stdint.h>
struct s3_flash_cache_ops {
    uint32_t (*disable_icache)(void);
    uint32_t (*disable_dcache)(void);
    void (*enable_icache)(uint32_t autoload);
    void (*enable_dcache)(uint32_t autoload);
    int (*read_flash)(uint32_t address, uint32_t *destination, int32_t length);
};
static inline int s3_flash_read_with_cache(const struct s3_flash_cache_ops *ops,
                                           uint32_t address,
                                           uint32_t *destination,
                                           int32_t length)
{
    const uint32_t icache_autoload = ops->disable_icache();
    const uint32_t dcache_autoload = ops->disable_dcache();
    const int result = ops->read_flash(address, destination, length);
    ops->enable_icache(icache_autoload);
    ops->enable_dcache(dcache_autoload);
    return result;
}
#endif
