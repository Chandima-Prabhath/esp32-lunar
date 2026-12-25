#include <stddef.h>

/* The S3 bootloader is freestanding and does not link newlib. Keep the tiny
 * memory primitives local instead of borrowing classic-ESP32 ROM addresses.
 * Volatile destinations prevent the compiler from folding these loops back
 * into calls to the same routines.
 */
void *memcpy(void *destination, const void *source, size_t length) {
    volatile unsigned char *d = (volatile unsigned char *)destination;
    const unsigned char *s = (const unsigned char *)source;
    for (size_t i = 0; i < length; i++)
        d[i] = s[i];
    return destination;
}

void *memset(void *destination, int value, size_t length) {
    volatile unsigned char *d = (volatile unsigned char *)destination;
    for (size_t i = 0; i < length; i++)
        d[i] = (unsigned char)value;
    return destination;
}
