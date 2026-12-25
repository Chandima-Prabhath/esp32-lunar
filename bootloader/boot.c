// Second-stage bootloader for the Moon Lamp OTA v2 A/B layout.
// The candidate image is fully checked before any segment is copied to RAM.
#include <stdint.h>
#include "layout.h"

#if DEVICE_MCU_PLATFORM != 1u
#error "classic ESP32 bootloader cannot be built for another MCU platform"
#endif

#define ROM(ret, addr, ...) ((ret (*)(__VA_ARGS__))(addr))
#define rom_read ROM(int, 0x40062ed8, uint32_t, uint32_t *, int32_t)
#define rom_write ROM(int, 0x40062d50, uint32_t, const uint32_t *, int32_t)
#define rom_erase ROM(int, 0x40062ccc, uint32_t)
#define rom_printf ROM(int, 0x40007d54, const char *, ...)
#define rom_uart_flush ROM(void, 0x40009258, uint8_t)

#define REG(a) (*(volatile uint32_t *)(a))

static uint32_t chip_revision(void) {
    uint32_t word3 = REG(0x3FF5A00C);
    uint32_t word5 = REG(0x3FF5A014);
    uint32_t syscon_date = REG(0x3FF6607C);
    uint32_t rev_bits = (((syscon_date >> 31) & 1u) << 2) |
        (((word5 >> 20) & 1u) << 1) | ((word3 >> 15) & 1u);
    uint32_t major;
    switch (rev_bits) {
    case 0: major = 0; break;
    case 1: major = 1; break;
    case 3: major = 2; break;
    case 7: major = 3; break;
    default: return 0;
    }
    return major * 100u + ((word5 >> 24) & 3u);
}

static uint32_t chip_variant(void) {
    uint32_t package_id = (REG(0x3FF5A00C) >> 9) & 7u;
    return package_id == 1u ? 1u : 0u;
}

static void disable_watchdogs(void) {
    REG(0x3FF480A4) = 0x50D83AA1;
    REG(0x3FF4808C) = 0;
    REG(0x3FF5F064) = 0x50D83AA1;
    REG(0x3FF5F048) = 0;
}

static int in_range(uint32_t a, uint32_t n, uint32_t lo, uint32_t hi) {
    return a >= lo && a < hi && n <= hi - a;
}

static uint32_t read_le32(const uint8_t *p) {
    return (uint32_t)p[0] | ((uint32_t)p[1] << 8) |
        ((uint32_t)p[2] << 16) | ((uint32_t)p[3] << 24);
}

static uint16_t read_le16(const uint8_t *p) {
    return (uint16_t)p[0] | ((uint16_t)p[1] << 8);
}

static uint32_t crc32_ieee(const uint8_t *data, uint32_t len) {
    uint32_t crc = 0xFFFFFFFFu;
    for (uint32_t i = 0; i < len; i++) {
        crc ^= data[i];
        for (int bit = 0; bit < 8; bit++)
            crc = (crc >> 1) ^ (0xEDB88320u & (0u - (crc & 1u)));
    }
    return ~crc;
}

static int id_matches(const uint8_t *field, uint32_t width, const char *expected) {
    uint32_t i = 0;
    while (i < width && expected[i] != 0) {
        if (field[i] != (uint8_t)expected[i]) return 0;
        i++;
    }
    if (i == width) return expected[i] == 0;
    for (; i < width; i++) if (field[i] != 0) return 0;
    return 1;
}

static int validate_image_descriptor(uint32_t base, uint32_t expected_version, uint32_t rejected_version, uint32_t *image_size_out) {
    uint32_t d_words[OTA_IMAGE_DESCRIPTOR_SIZE / 4];
    uint8_t *d = (uint8_t *)d_words;
    static const uint8_t magic[8] = {'L','U','N','A','R','I','M','G'};
    if (rom_read(base + OTA_IMAGE_DESCRIPTOR_OFFSET, (uint32_t *)d, OTA_IMAGE_DESCRIPTOR_SIZE) != 0) return 0;
    for (uint32_t i = 0; i < 8; i++) if (d[i] != magic[i]) return 0;
    if (read_le16(d + 8) != 1u || read_le16(d + 10) != OTA_IMAGE_DESCRIPTOR_SIZE) return 0;
    if (read_le32(d + OTA_IMAGE_DESCRIPTOR_CRC_OFFSET) != crc32_ieee(d, OTA_IMAGE_DESCRIPTOR_CRC_OFFSET)) return 0;
    for (uint32_t i = 0; i < OTA_IMAGE_DESCRIPTOR_RESERVED_SIZE; i++) {
        if (d[OTA_IMAGE_DESCRIPTOR_RESERVED_OFFSET + i] != 0) return 0;
    }

    uint32_t firmware_version = read_le32(d + 12);
    uint16_t hw_min = read_le16(d + 16);
    uint16_t hw_max = read_le16(d + 18);
    uint16_t boot_abi = read_le16(d + 20);
    uint8_t mcu_family = d[22];
    uint16_t mcu_variant = read_le16(d + 23);
    uint16_t mcu_rev_min = read_le16(d + 25);
    uint16_t mcu_rev_max = read_le16(d + 27);
    uint8_t channel = d[29];
    uint32_t minimum_flash = read_le32(d + 110);
    uint32_t image_size = read_le32(d + 114);
    uint32_t actual_mcu_revision = chip_revision();
    uint32_t actual_mcu_variant = chip_variant();

    if (firmware_version == 0 ||
        (expected_version != 0 && firmware_version != expected_version) ||
        (rejected_version != 0 && firmware_version == rejected_version) ||
        hw_max < hw_min ||
        hw_min < DEVICE_HARDWARE_REVISION_MIN || hw_max > DEVICE_HARDWARE_REVISION_MAX ||
        DEVICE_HARDWARE_REVISION < hw_min || DEVICE_HARDWARE_REVISION > hw_max ||
        boot_abi != DEVICE_BOOTLOADER_ABI ||
        mcu_family != DEVICE_MCU_FAMILY || mcu_variant != DEVICE_MCU_VARIANT ||
        actual_mcu_variant != DEVICE_MCU_VARIANT ||
        mcu_rev_max < mcu_rev_min ||
        mcu_rev_min < DEVICE_MCU_REVISION_MIN || mcu_rev_max > DEVICE_MCU_REVISION_MAX ||
        actual_mcu_revision < mcu_rev_min || actual_mcu_revision > mcu_rev_max ||
        channel != DEVICE_RELEASE_CHANNEL ||
        minimum_flash == 0 || minimum_flash > DEVICE_FLASH_CAPACITY_BYTES ||
        image_size < OTA_IMAGE_PREFIX_SIZE || image_size > SLOT_SIZE ||
        !id_matches(d + 30, 24, DEVICE_PRODUCT_ID) ||
        !id_matches(d + 54, 32, DEVICE_BOARD_ID) ||
        !id_matches(d + 86, 24, DEVICE_FLASH_LAYOUT_ID)) {
        return 0;
    }
    *image_size_out = image_size;
    return 1;
}

// First pass: validate descriptor, all segment ranges, entry point, and the
// ESP32 XOR checksum. This function does not copy a single segment to RAM.
static int validate_image(uint32_t base, uint32_t expected_version, uint32_t rejected_version) {
    uint32_t header[6];
    if (rom_read(base, header, sizeof header) != 0) return 0;
    uint8_t *h = (uint8_t *)header;
    uint32_t count = h[1];
    uint32_t entry = header[1];
    if (h[0] != 0xE9 || count == 0 || count > 16) return 0;

    uint32_t image_size = 0;
    if (!validate_image_descriptor(base, expected_version, rejected_version, &image_size)) return 0;

    uint32_t starts[16], ends[16];
    uint32_t off = base + OTA_IMAGE_PREFIX_SIZE;
    uint8_t sum = 0xEF;
    int entry_found = 0;
    static uint32_t buf[256];

    for (uint32_t i = 0; i < count; i++) {
        uint32_t seg[2];
        if (off < base || off - base > image_size ||
            image_size - (off - base) < sizeof seg ||
            rom_read(off, seg, sizeof seg) != 0) return 0;
        off += sizeof seg;
        uint32_t addr = seg[0], len = seg[1];
        if ((addr & 3u) || (len & 3u) || len == 0 || len > SLOT_SIZE ||
            off < base || off - base > image_size || len > image_size - (off - base)) return 0;

        int iram = in_range(addr, len, 0x40080000u, 0x400A0000u);
        int dram = in_range(addr, len, 0x3FFB0000u, 0x3FFE0000u);
        if (!iram && !dram) return 0;
        for (uint32_t j = 0; j < i; j++)
            if (addr < ends[j] && starts[j] < addr + len) return 0;
        starts[i] = addr;
        ends[i] = addr + len;
        if (iram && entry >= addr && entry - addr < len) entry_found = 1;

        uint32_t remaining = len;
        while (remaining) {
            uint32_t n = remaining > sizeof buf ? sizeof buf : remaining;
            if (rom_read(off, buf, n) != 0) return 0;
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
    if (rom_read(base + end - 4u, &tail, 4) != 0) return 0;
    if ((uint8_t)(tail >> 24) != sum) return 0;
    return 1;
}

// Second pass: only called after validate_image has accepted the entire image.
static uint32_t load_validated_image(uint32_t base) {
    static uint32_t buf[256];
    uint32_t header[6];
    if (rom_read(base, header, sizeof header) != 0) return 0;
    uint32_t count = ((uint8_t *)header)[1];
    uint32_t entry = header[1];
    uint32_t off = base + OTA_IMAGE_PREFIX_SIZE;
    for (uint32_t i = 0; i < count; i++) {
        uint32_t seg[2];
        if (rom_read(off, seg, sizeof seg) != 0) return 0;
        off += sizeof seg;
        volatile uint32_t *dst = (volatile uint32_t *)seg[0];
        uint32_t len = seg[1];
        while (len) {
            uint32_t n = len > sizeof buf ? sizeof buf : len;
            if (rom_read(off, buf, n) != 0) return 0;
            for (uint32_t w = 0; w < n / 4; w++) *dst++ = buf[w];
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
        if (rom_read(STATE_ADDR + (uint32_t)i * SECTOR, (uint32_t *)&s, sizeof s) != 0) continue;
        if (s.magic != STATE_MAGIC || s.format_version != STATE_FORMAT_VERSION ||
            s.record_size != STATE_RECORD_SIZE || s.active > 1 || s.state > STATE_TRYING ||
            s.reserved0[0] != 0 || s.reserved0[1] != 0 || s.reserved1 != 0 ||
            (s.state != STATE_CONFIRMED && s.pending_version == 0) ||
            s.crc != state_crc(&s)) continue;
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
    s->magic = STATE_MAGIC;
    s->format_version = STATE_FORMAT_VERSION;
    s->record_size = STATE_RECORD_SIZE;
    s->reserved0[0] = 0;
    s->reserved0[1] = 0;
    s->reserved1 = 0;
    s->seq++;
    s->crc = state_crc(s);
    if (rom_erase((STATE_ADDR + (uint32_t)next * SECTOR) / SECTOR) != 0 ||
        rom_write(STATE_ADDR + (uint32_t)next * SECTOR, (uint32_t *)s, sizeof *s) != 0) {
        rom_printf("ota-boot: cannot save boot state\n");
        return 0;
    }
    *sector = next;
    return 1;
}

void __attribute__((noreturn)) boot_main(void) {
    disable_watchdogs();
    // This is the capacity of the board profile; ROM flash reads are bounded.
    REG(0x3ffae274) = DEVICE_FLASH_CAPACITY_BYTES;

    struct boot_state s = {0};
    int sector = read_state(&s);
    if (sector < 0) {
        s.active = 0;
        s.state = STATE_CONFIRMED;
    }

    if (s.state == STATE_PENDING) {
        // Do not attempt a candidate unless the TRYING transition is durable.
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
        rom_printf("ota-boot: update %u was not confirmed, rolling back\n", s.pending_version);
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
            rom_printf("ota-boot: starting slot %c\n", slot ? 'B' : 'A');
            rom_uart_flush(0);
            ((void (*)(void))entry)();
        }
        rom_printf("ota-boot: slot %c has no valid image\n", slot ? 'B' : 'A');
    }
    rom_printf("ota-boot: nothing to boot, flash over USB\n");
    for (;;) {}
}
