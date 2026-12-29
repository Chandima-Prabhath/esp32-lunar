#include "moonlamp_reconnect_policy.h"

#include <assert.h>
#include <stdint.h>
#include <stdio.h>

static void expect_decision(uint32_t events, bool timed_out, bool online,
                            bool has_ipv4, moonlamp_reconnect_action_t action,
                            bool reset_backoff)
{
    const moonlamp_reconnect_decision_t actual =
        moonlamp_reconnect_policy_decide(events, timed_out, online, has_ipv4);
    assert(actual.action == action);
    assert(actual.reset_backoff == reset_backoff);
}

static void test_backoff_sequence(void)
{
    static const uint32_t expected[] = {
        1000U, 2000U, 4000U, 8000U, 16000U, 30000U, 30000U
    };
    uint32_t delay = 0U;

    for (size_t i = 0U; i < sizeof(expected) / sizeof(expected[0]); ++i) {
        delay = moonlamp_reconnect_policy_next_delay_ms(delay);
        assert(delay == expected[i]);
    }
}

static void test_backoff_boundaries(void)
{
    assert(moonlamp_reconnect_policy_next_delay_ms(1U) == 2U);
    assert(moonlamp_reconnect_policy_next_delay_ms(14999U) == 29998U);
    assert(moonlamp_reconnect_policy_next_delay_ms(15000U) == 30000U);
    assert(moonlamp_reconnect_policy_next_delay_ms(30000U) == 30000U);
    assert(moonlamp_reconnect_policy_next_delay_ms(UINT32_MAX) == 30000U);
}

static void test_event_decisions(void)
{
    const uint32_t disconnected = MOONLAMP_RECONNECT_EVENT_DISCONNECTED;
    const uint32_t got_ip = MOONLAMP_RECONNECT_EVENT_GOT_IP;
    const uint32_t lost_ip = MOONLAMP_RECONNECT_EVENT_IP_LOST;

    expect_decision(0U, false, false, false,
                    MOONLAMP_RECONNECT_ACTION_WAIT, false);
    expect_decision(disconnected, false, false, false,
                    MOONLAMP_RECONNECT_ACTION_RECOVER_DISCONNECT, false);
    expect_decision(lost_ip, false, false, false,
                    MOONLAMP_RECONNECT_ACTION_WAIT, false);
    expect_decision(lost_ip | got_ip, false, false, true,
                    MOONLAMP_RECONNECT_ACTION_ONLINE, true);
    expect_decision(lost_ip | disconnected, false, false, false,
                    MOONLAMP_RECONNECT_ACTION_RECOVER_DISCONNECT, false);
    expect_decision(got_ip, false, false, true,
                    MOONLAMP_RECONNECT_ACTION_ONLINE, true);
    expect_decision(got_ip, false, false, false,
                    MOONLAMP_RECONNECT_ACTION_WAIT, true);
    expect_decision(got_ip | disconnected, false, false, false,
                    MOONLAMP_RECONNECT_ACTION_RECOVER_DISCONNECT, true);
}

static void test_timeout_decisions(void)
{
    expect_decision(0U, true, false, false,
                    MOONLAMP_RECONNECT_ACTION_RESTART_TIMEOUT, false);
    expect_decision(0U, true, false, true,
                    MOONLAMP_RECONNECT_ACTION_ONLINE, true);
    expect_decision(0U, true, true, false,
                    MOONLAMP_RECONNECT_ACTION_ONLINE, true);
}

int main(void)
{
    test_backoff_sequence();
    test_backoff_boundaries();
    test_event_decisions();
    test_timeout_decisions();
    puts("Reconnect lifecycle policy tests passed");
    return 0;
}
