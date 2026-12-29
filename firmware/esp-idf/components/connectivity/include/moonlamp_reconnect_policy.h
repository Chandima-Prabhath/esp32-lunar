#ifndef MOONLAMP_RECONNECT_POLICY_H
#define MOONLAMP_RECONNECT_POLICY_H

#include <stdbool.h>
#include <stdint.h>

#define MOONLAMP_RECONNECT_INITIAL_DELAY_MS 1000U
#define MOONLAMP_RECONNECT_MAX_DELAY_MS 30000U

#define MOONLAMP_RECONNECT_EVENT_DISCONNECTED (1UL << 0)
#define MOONLAMP_RECONNECT_EVENT_GOT_IP       (1UL << 1)
#define MOONLAMP_RECONNECT_EVENT_IP_LOST      (1UL << 2)

typedef enum {
    MOONLAMP_RECONNECT_ACTION_WAIT = 0,
    MOONLAMP_RECONNECT_ACTION_ONLINE,
    MOONLAMP_RECONNECT_ACTION_RECOVER_DISCONNECT,
    MOONLAMP_RECONNECT_ACTION_RESTART_TIMEOUT
} moonlamp_reconnect_action_t;

typedef struct {
    moonlamp_reconnect_action_t action;
    bool reset_backoff;
} moonlamp_reconnect_decision_t;

/*
 * Pure event-lifecycle decision. "online" is the event-driven state snapshot;
 * "has_ipv4" is a live netif check. A live address wins over delayed events.
 */
moonlamp_reconnect_decision_t moonlamp_reconnect_policy_decide(
    uint32_t events, bool timed_out, bool online, bool has_ipv4);

uint32_t moonlamp_reconnect_policy_next_delay_ms(uint32_t current_delay_ms);

#endif
