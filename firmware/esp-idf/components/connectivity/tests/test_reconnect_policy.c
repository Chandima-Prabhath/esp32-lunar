#include "moonlamp_reconnect_policy.h"

#include <assert.h>
#include <stdint.h>
#include <stdio.h>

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

static void test_boundaries(void)
{
    assert(moonlamp_reconnect_policy_next_delay_ms(1U) == 2U);
    assert(moonlamp_reconnect_policy_next_delay_ms(14999U) == 29998U);
    assert(moonlamp_reconnect_policy_next_delay_ms(15000U) == 30000U);
    assert(moonlamp_reconnect_policy_next_delay_ms(30000U) == 30000U);
    assert(moonlamp_reconnect_policy_next_delay_ms(UINT32_MAX) == 30000U);
}

int main(void)
{
    test_backoff_sequence();
    test_boundaries();
    puts("Reconnect backoff policy tests passed");
    return 0;
}
