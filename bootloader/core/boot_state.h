#pragma once

#include <stdint.h>

#define BOOT_STATE_MAGIC 0x3254534Cu
#define BOOT_STATE_FORMAT_VERSION 2u
#define BOOT_STATE_RECORD_SIZE 32u

#define BOOT_STATE_CONFIRMED 0u
#define BOOT_STATE_PENDING 1u
#define BOOT_STATE_TRYING 2u

// Platform-independent durable A/B boot state. This exact record is shared by
// every MCU backend; hardware code is responsible only for reading/writing it.
struct boot_state {
    uint32_t magic;
    uint16_t format_version;
    uint16_t record_size;
    uint32_t seq;
    uint8_t active; // 0 = A, 1 = B
    uint8_t state;
    uint8_t reserved0[2];
    uint32_t pending_version;
    uint32_t rejected_version;
    uint32_t reserved1;
    uint32_t crc; // CRC-32/IEEE over the first 28 bytes
};

typedef char boot_state_size_must_be_32[
    (sizeof(struct boot_state) == BOOT_STATE_RECORD_SIZE) ? 1 : -1
];

static inline uint32_t boot_state_crc(const struct boot_state *s) {
    const uint8_t *p = (const uint8_t *)s;
    uint32_t c = 0xFFFFFFFFu;
    for (unsigned i = 0; i < sizeof *s - 4; i++) {
        c ^= p[i];
        for (int k = 0; k < 8; k++)
            c = (c >> 1) ^ (0xEDB88320u & -(c & 1u));
    }
    return ~c;
}

static inline int boot_state_valid(const struct boot_state *s) {
    if (s->magic != BOOT_STATE_MAGIC ||
        s->format_version != BOOT_STATE_FORMAT_VERSION ||
        s->record_size != BOOT_STATE_RECORD_SIZE ||
        s->active > 1u ||
        s->state > BOOT_STATE_TRYING ||
        s->reserved0[0] != 0u || s->reserved0[1] != 0u ||
        s->reserved1 != 0u ||
        (s->state != BOOT_STATE_CONFIRMED && s->pending_version == 0u) ||
        s->crc != boot_state_crc(s))
        return 0;
    return 1;
}

// Prepare a new record for the redundant-sector write transaction.
static inline void boot_state_prepare_for_write(struct boot_state *s) {
    s->magic = BOOT_STATE_MAGIC;
    s->format_version = BOOT_STATE_FORMAT_VERSION;
    s->record_size = BOOT_STATE_RECORD_SIZE;
    s->reserved0[0] = 0;
    s->reserved0[1] = 0;
    s->reserved1 = 0;
    s->seq++;
    s->crc = boot_state_crc(s);
}
