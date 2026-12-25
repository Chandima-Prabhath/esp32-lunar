#include <assert.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>

#include "boot_state.h"

static void refresh_crc(struct boot_state *s) {
    s->crc = boot_state_crc(s);
}

static struct boot_state valid_state(void) {
    struct boot_state s;
    memset(&s, 0, sizeof s);
    s.active = 1;
    s.state = BOOT_STATE_PENDING;
    s.pending_version = 42;
    boot_state_prepare_for_write(&s);
    return s;
}

int main(void) {
    struct boot_state s = valid_state();
    assert(sizeof s == 32);
    assert(s.seq == 1);
    assert(boot_state_valid(&s));

    s.state = BOOT_STATE_TRYING;
    s.seq++;
    refresh_crc(&s);
    assert(boot_state_valid(&s));

    s.state = BOOT_STATE_CONFIRMED;
    s.pending_version = 0;
    s.seq++;
    refresh_crc(&s);
    assert(boot_state_valid(&s));

    struct boot_state bad;
#define REJECT_MUTATION(statement) do { \
    bad = valid_state(); \
    statement; \
    refresh_crc(&bad); \
    assert(!boot_state_valid(&bad)); \
} while (0)

    REJECT_MUTATION(bad.magic ^= 1u);
    REJECT_MUTATION(bad.format_version++);
    REJECT_MUTATION(bad.record_size--);
    REJECT_MUTATION(bad.active = 2u);
    REJECT_MUTATION(bad.state = 3u);
    REJECT_MUTATION(bad.pending_version = 0u);
    REJECT_MUTATION(bad.reserved0[0] = 1u);
    REJECT_MUTATION(bad.reserved0[1] = 1u);
    REJECT_MUTATION(bad.reserved1 = 1u);

    bad = valid_state();
    bad.crc ^= 1u;
    assert(!boot_state_valid(&bad));

    s = valid_state();
    s.reserved0[0] = 0xAA;
    s.reserved1 = 0xBBBB;
    boot_state_prepare_for_write(&s);
    assert(s.seq == 2);
    assert(s.reserved0[0] == 0 && s.reserved0[1] == 0 && s.reserved1 == 0);
    assert(boot_state_valid(&s));

    puts("shared boot-state tests passed");
    return 0;
}
