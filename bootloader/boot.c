// Second-stage bootloader for the Moon Lamp OTA v2 A/B layout.
// The candidate image is fully checked before any segment is copied to RAM.
#include <stdint.h>
#include "layout.h"
#include "core/platform.h"

// First pass: validate descriptor, all segment ranges, entry point, and the
// ESP32 XOR checksum. This function does not copy a single segment to RAM.
static int validate_image(uint32_t base, uint32_t expected_version, uint32_t rejected_version) {
    uint32_t header[6];
    if (boot_platform_flash_read(base, header, sizeof header) != 0) return 0;
    uint8_t *h = (uint8_t *)header;
    uint32_t count = h[1];
    uint32_t entry = header[1];
    if (h[0] != 0xE9 || count == 0 || count > 16) return 0;

    uint32_t descriptor_words[BOOT_IMAGE_DESCRIPTOR_SIZE / 4];
    if (boot_platform_flash_read(base + OTA_IMAGE_DESCRIPTOR_OFFSET, descriptor_words, sizeof descriptor_words) != 0)
        return 0;
    struct boot_image_identity identity;
    boot_platform_get_image_identity(&identity);
    uint32_t image_size = 0;
    if (!boot_image_descriptor_validate((const uint8_t *)descriptor_words,
        &identity, expected_version, rejected_version, &image_size))
        return 0;

    uint32_t starts[16], ends[16];
    uint32_t off = base + OTA_IMAGE_PREFIX_SIZE;
    uint8_t sum = 0xEF;
    int entry_found = 0;
    static uint32_t buf[256];

    for (uint32_t i = 0; i < count; i++) {
        uint32_t seg[2];
        if (off < base || off - base > image_size ||
            image_size - (off - base) < sizeof seg ||
            boot_platform_flash_read(off, seg, sizeof seg) != 0) return 0;
        off += sizeof seg;
        uint32_t addr = seg[0], len = seg[1];
        if ((addr & 3u) || (len & 3u) || len == 0 || len > SLOT_SIZE ||
            off < base || off - base > image_size || len > image_size - (off - base)) return 0;

        if (!boot_platform_segment_valid(addr, len)) return 0;
        for (uint32_t j = 0; j < i; j++)
            if (addr < ends[j] && starts[j] < addr + len) return 0;
        starts[i] = addr;
        ends[i] = addr + len;
        if (boot_platform_entry_valid(entry) && entry >= addr && entry - addr < len) entry_found = 1;

        uint32_t remaining = len;
        while (remaining) {
            uint32_t n = remaining > sizeof buf ? sizeof buf : remaining;
            if (boot_platform_flash_read(off, buf, n) != 0) return 0;
            for (uint32_t w = 0; w < n / 4; w++) {
                uint32_t v = buf[w];
                sum ^= (uint8_t)v ^ (uint8_t)(v >> 8) ^
                    (uint8_t)(v >> 16) ^ (uint8_t)(v >> 24);
            }
            off += n;
            remaining -= n;
        }
    }
    if (!entry_found) return 0;

    uint32_t end = ((off - base + 16u) & ~15u);
    if (end < off - base || end > image_size || image_size - end < 32u) return 0;
    uint32_t tail;
    if (boot_platform_flash_read(base + end - 4u, &tail, 4) != 0) return 0;
    if ((uint8_t)(tail >> 24) != sum) return 0;
    return 1;
}

// Second pass: only called after validate_image has accepted the entire image.
static uint32_t load_validated_image(uint32_t base) {
    static uint32_t buf[256];
    uint32_t header[6];
    if (boot_platform_flash_read(base, header, sizeof header) != 0) return 0;
    uint32_t count = ((uint8_t *)header)[1];
    uint32_t entry = header[1];
    uint32_t off = base + OTA_IMAGE_PREFIX_SIZE;
    for (uint32_t i = 0; i < count; i++) {
        uint32_t seg[2];
        if (boot_platform_flash_read(off, seg, sizeof seg) != 0) return 0;
        off += sizeof seg;
        uint32_t len = seg[1];
        while (len) {
            uint32_t n = len > sizeof buf ? sizeof buf : len;
            if (boot_platform_flash_read(off, buf, n) != 0) return 0;
            boot_platform_copy_to_ram(seg[0] + (seg[1] - len), buf, n);
            off += n;
            len -= n;
        }
    }
    return entry;
}

static uint32_t load_image(uint32_t base, uint32_t expected_version, uint32_t rejected_version) {
    if (!validate_image(base, expected_version, rejected_version)) return 0;
    return load_validated_image(base);
}

static int read_state(struct boot_state *best) {
    int found = -1;
    for (int i = 0; i < 2; i++) {
        struct boot_state s;
        if (boot_platform_flash_read(STATE_ADDR + (uint32_t)i * SECTOR, (uint32_t *)&s, sizeof s) != 0) continue;
        if (!boot_state_valid(&s)) continue;
        if (found < 0 || s.seq > best->seq) {
            *best = s;
            found = i;
        }
    }
    return found;
}

// Writes to the other sector so a power cut always leaves one valid record.
static int write_state(struct boot_state *s, int *sector) {
    int next = *sector == 0 ? 1 : 0;
    boot_state_prepare_for_write(s);
    if (boot_platform_flash_erase((STATE_ADDR + (uint32_t)next * SECTOR) / SECTOR) != 0 ||
        boot_platform_flash_write(STATE_ADDR + (uint32_t)next * SECTOR, (uint32_t *)s, sizeof *s) != 0) {
        boot_platform_log(BOOT_LOG_STATE_WRITE_ERROR, 0);
        return 0;
    }
    *sector = next;
    return 1;
}

void __attribute__((noreturn)) boot_main(void) {
    boot_platform_init();

    struct boot_state s = {0};
    int sector = read_state(&s);
    if (sector < 0) {
        s.active = 0;
        s.state = STATE_CONFIRMED;
    }

    if (s.state == STATE_PENDING) {
        struct boot_state next = s;
        next.state = STATE_TRYING;
        if (write_state(&next, &sector)) {
            s = next;
        } else {
            s.active ^= 1;
            s.state = STATE_CONFIRMED;
            s.rejected_version = s.pending_version;
        }
    } else if (s.state == STATE_TRYING) {
        boot_platform_log(BOOT_LOG_ROLLBACK, s.pending_version);
        s.active ^= 1;
        s.state = STATE_CONFIRMED;
        s.rejected_version = s.pending_version;
        (void)write_state(&s, &sector);
    }

    for (int i = 0; i < 2; i++) {
        uint32_t slot = s.active ^ (uint32_t)i;
        uint32_t base = slot ? SLOT_B : SLOT_A;
        uint32_t expected_version = (s.state == STATE_TRYING && slot == s.active) ? s.pending_version : 0;
        uint32_t entry = load_image(base, expected_version, s.rejected_version);
        if (entry) {
            if (slot != s.active && s.state == STATE_CONFIRMED) {
                s.active = (uint8_t)slot;
                (void)write_state(&s, &sector);
            }
            boot_platform_log(BOOT_LOG_SLOT_START, slot);
            boot_platform_uart_flush();
            boot_platform_jump(entry);
        }
        boot_platform_log(BOOT_LOG_SLOT_INVALID, slot);
    }
    boot_platform_log(BOOT_LOG_NO_VALID_IMAGE, 0);
    for (;;) {}
}
