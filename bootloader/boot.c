// Second stage bootloader for TinyGo A/B OTA on the classic ESP32.
//
// The mask ROM loads this from flash offset 0x1000. It picks a firmware slot
// using the boot state, copies that image's RAM segments into place and jumps
// to it. TinyGo's own startup code then maps the flash-resident parts.
#include <stdint.h>
#include "layout.h"

#define ROM(ret, addr, ...) ((ret (*)(__VA_ARGS__))(addr))
#define rom_read ROM(int, 0x40062ed8, uint32_t, uint32_t *, int32_t)
#define rom_write ROM(int, 0x40062d50, uint32_t, const uint32_t *, int32_t)
#define rom_erase ROM(int, 0x40062ccc, uint32_t)
#define rom_printf ROM(int, 0x40007d54, const char *, ...)
#define rom_uart_flush ROM(void, 0x40009258, uint8_t)
#define rom_reset ROM(void, 0x4000824c, void)

#define REG(a) (*(volatile uint32_t *)(a))

static void disable_watchdogs(void) {
    REG(0x3FF480A4) = 0x50D83AA1; // RTC WDT unlock
    REG(0x3FF4808C) = 0;
    REG(0x3FF5F064) = 0x50D83AA1; // TIMG0 WDT unlock
    REG(0x3FF5F048) = 0;
}

static int in_range(uint32_t a, uint32_t n, uint32_t lo, uint32_t hi) {
    return a >= lo && a < hi && n <= hi - a;
}

// Loads the image at base. Returns its entry point, or 0 if it is not valid.
static uint32_t load_image(uint32_t base) {
    static uint32_t buf[256];
    uint32_t hdr[6];
    if (rom_read(base, hdr, sizeof hdr) != 0) return 0;
    uint32_t count = (hdr[0] >> 8) & 0xff;
    if ((hdr[0] & 0xff) != 0xE9 || count == 0 || count > 16) return 0;
    uint32_t entry = hdr[1];
    uint32_t off = base + 24;
    uint8_t sum = 0xEF;
    for (uint32_t i = 0; i < count; i++) {
        uint32_t seg[2];
        if (rom_read(off, seg, sizeof seg) != 0) return 0;
        off += 8;
        uint32_t addr = seg[0], len = seg[1];
        if ((addr & 3) || (len & 3) || len > SLOT_SIZE) return 0;
        // Only the regions TinyGo uses; none of them overlaps this loader.
        if (!in_range(addr, len, 0x40080000, 0x400A0000) &&
            !in_range(addr, len, 0x3FFB0000, 0x3FFE0000)) return 0;
        volatile uint32_t *dst = (volatile uint32_t *)addr;
        while (len) {
            uint32_t n = len > sizeof buf ? sizeof buf : len;
            if (rom_read(off, buf, n) != 0) return 0;
            for (uint32_t w = 0; w < n / 4; w++) {
                uint32_t v = buf[w];
                *dst++ = v; // IRAM only accepts 32-bit writes
                sum ^= v ^ (v >> 8) ^ (v >> 16) ^ (v >> 24);
            }
            off += n;
            len -= n;
        }
    }
    // The checksum is the last byte of the 16-byte block after the segments.
    uint32_t end = (off - base + 16) & ~15u;
    uint32_t tail;
    if (rom_read(base + end - 4, &tail, 4) != 0) return 0;
    if ((tail >> 24) != sum) return 0;
    return entry;
}

static int read_state(struct boot_state *best) {
    int found = -1;
    for (int i = 0; i < 2; i++) {
        struct boot_state s;
        if (rom_read(STATE_ADDR + i * SECTOR, (uint32_t *)&s, sizeof s) != 0) continue;
        if (s.magic != STATE_MAGIC || s.crc != state_crc(&s)) continue;
        if (found < 0 || s.seq > best->seq) {
            *best = s;
            found = i;
        }
    }
    return found;
}

// Writes to the other sector so a power cut always leaves one valid record.
static void write_state(struct boot_state *s, int *sector) {
    int next = *sector == 0 ? 1 : 0;
    s->magic = STATE_MAGIC;
    s->seq++;
    s->crc = state_crc(s);
    if (rom_erase((STATE_ADDR + next * SECTOR) / SECTOR) != 0 ||
        rom_write(STATE_ADDR + next * SECTOR, (uint32_t *)s, sizeof *s) != 0) {
        rom_printf("ota-boot: cannot save boot state\n");
        return;
    }
    *sector = next;
}

void __attribute__((noreturn)) boot_main(void) {
    disable_watchdogs();
    // The ROM refuses to read past g_rom_flashchip.chip_size.
    REG(0x3ffae274) = 0x400000;

    struct boot_state s = {0};
    int sector = read_state(&s);
    if (sector < 0) s = (struct boot_state){0};
    s.active &= 1;

    if (s.state == STATE_PENDING) {
        // First boot of a new image: it has this one boot to confirm itself.
        s.state = STATE_TRYING;
        write_state(&s, &sector);
    } else if (s.state == STATE_TRYING) {
        rom_printf("ota-boot: update %u was not confirmed, rolling back\n", s.pending_version);
        s.active ^= 1;
        s.state = STATE_CONFIRMED;
        s.rejected_version = s.pending_version;
        write_state(&s, &sector);
    }

    for (int i = 0; i < 2; i++) {
        uint32_t slot = s.active ^ i;
        uint32_t entry = load_image(slot ? SLOT_B : SLOT_A);
        if (entry) {
            rom_printf("ota-boot: starting slot %c\n", slot ? 'B' : 'A');
            rom_uart_flush(0);
            ((void (*)(void))entry)();
        }
        rom_printf("ota-boot: slot %c has no valid image\n", slot ? 'B' : 'A');
    }
    rom_printf("ota-boot: nothing to boot, flash over USB\n");
    for (;;) {}
}
