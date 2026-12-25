// Boot-state format is shared across MCU platform backends.
#pragma once

#include <stdint.h>
#include "board_profile.h"
#include "core/boot_state.h"

#if STATE_MAGIC != BOOT_STATE_MAGIC || \
    STATE_FORMAT_VERSION != BOOT_STATE_FORMAT_VERSION || \
    STATE_RECORD_SIZE != BOOT_STATE_RECORD_SIZE || \
    STATE_CONFIRMED != BOOT_STATE_CONFIRMED || \
    STATE_PENDING != BOOT_STATE_PENDING || \
    STATE_TRYING != BOOT_STATE_TRYING
#error "generated board profile and shared boot-state contract disagree"
#endif
