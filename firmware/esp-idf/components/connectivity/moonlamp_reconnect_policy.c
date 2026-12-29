#include "moonlamp_reconnect_policy.h"

uint32_t moonlamp_reconnect_policy_next_delay_ms(uint32_t current_delay_ms)
{
    if (current_delay_ms == 0U) {
        return MOONLAMP_RECONNECT_INITIAL_DELAY_MS;
    }
    if (current_delay_ms >= MOONLAMP_RECONNECT_MAX_DELAY_MS / 2U) {
        return MOONLAMP_RECONNECT_MAX_DELAY_MS;
    }
    return current_delay_ms * 2U;
}
