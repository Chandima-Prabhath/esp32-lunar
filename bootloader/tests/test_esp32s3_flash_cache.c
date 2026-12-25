#include <assert.h>
#include <stdint.h>
#include "../platform/esp32s3/flash_cache.h"
static unsigned sequence[5], sequence_length;
static int read_result;
static uint32_t restored_i, restored_d;
static void record(unsigned value) { sequence[sequence_length++] = value; }
static uint32_t disable_i(void) { record(1u); return 0x1357u; }
static uint32_t disable_d(void) { record(2u); return 0x2468u; }
static int read_flash(uint32_t address, uint32_t *destination, int32_t length) {
    record(3u); assert(address == 0x123400u); assert(destination != 0); assert(length == 16);
    return read_result;
}
static void enable_i(uint32_t state) { record(4u); restored_i = state; }
static void enable_d(uint32_t state) { record(5u); restored_d = state; }
static void run_case(int result) {
    static uint32_t destination[4];
    const struct s3_flash_cache_ops ops = {disable_i, disable_d, enable_i, enable_d, read_flash};
    sequence_length = 0; restored_i = 0; restored_d = 0; read_result = result;
    assert(s3_flash_read_with_cache(&ops, 0x123400u, destination, 16) == result);
    assert(sequence_length == 5u);
    for (unsigned i = 0; i < 5u; i++) assert(sequence[i] == i + 1u);
    assert(restored_i == 0x1357u && restored_d == 0x2468u);
}
int main(void) { run_case(0); run_case(-7); return 0; }
