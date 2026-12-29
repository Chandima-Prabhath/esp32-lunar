#ifndef MOONLAMP_RECONNECT_POLICY_H
#define MOONLAMP_RECONNECT_POLICY_H

#include <stdint.h>

#define MOONLAMP_RECONNECT_INITIAL_DELAY_MS 1000U
#define MOONLAMP_RECONNECT_MAX_DELAY_MS 30000U

/*
 * Return the next bounded exponential-backoff delay.
 *
 * A zero or out-of-range input is normalized safely. The function has no
 * ESP-IDF or FreeRTOS dependency and is suitable for deterministic host tests.
 */
uint32_t moonlamp_reconnect_policy_next_delay_ms(uint32_t current_delay_ms);

#endif
