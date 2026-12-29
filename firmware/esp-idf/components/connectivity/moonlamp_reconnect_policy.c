#include "moonlamp_reconnect_policy.h"

moonlamp_reconnect_decision_t moonlamp_reconnect_policy_decide(
    uint32_t events, bool timed_out, bool online, bool has_ipv4)
{
    moonlamp_reconnect_decision_t decision = {
        .action = MOONLAMP_RECONNECT_ACTION_WAIT,
        .reset_backoff = false
    };

    if (timed_out) {
        if (online || has_ipv4) {
            decision.action = MOONLAMP_RECONNECT_ACTION_ONLINE;
            decision.reset_backoff = true;
        } else {
            decision.action = MOONLAMP_RECONNECT_ACTION_RESTART_TIMEOUT;
        }
        return decision;
    }

    if ((events & MOONLAMP_RECONNECT_EVENT_GOT_IP) != 0U && has_ipv4) {
        decision.action = MOONLAMP_RECONNECT_ACTION_ONLINE;
        decision.reset_backoff = true;
        return decision;
    }

    if ((events & MOONLAMP_RECONNECT_EVENT_IP_LOST) != 0U &&
        (events & MOONLAMP_RECONNECT_EVENT_DISCONNECTED) == 0U) {
        return decision;
    }

    if ((events & MOONLAMP_RECONNECT_EVENT_GOT_IP) != 0U) {
        decision.reset_backoff = true;
    }
    if ((events & MOONLAMP_RECONNECT_EVENT_DISCONNECTED) != 0U) {
        decision.action = MOONLAMP_RECONNECT_ACTION_RECOVER_DISCONNECT;
    }

    return decision;
}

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
