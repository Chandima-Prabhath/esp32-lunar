#ifndef MOONLAMP_RECONNECT_POLICY_H
#define MOONLAMP_RECONNECT_POLICY_H

#include <stdint.h>

#define MOONLAMP_RECONNECT_INITIAL_DELAY_MS 1000U
#define MOONLAMP_RECONNECT_MAX_DELAY_MS 30000U

/*
 * Return the next bounded exponential-backoff delay.
 *
 * A zero input returns the initial delay. Values at or above half the maximum
 * clamp to the maximum before doubling could overflow. The function has no
 * ESP-IDF or FreeRTOS dependency and is suitable for deterministic host tests.
 */
uint32_t moonlamp_reconnect_policy_next_delay_ms(uint32_t current_delay_ms);

#endif
