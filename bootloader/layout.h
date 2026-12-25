// Boot-state format is shared across MCU platform backends.
#pragma once

#include <stdint.h>
#ifndef BOOTLOADER_BOARD_PROFILE_HEADER
#define BOOTLOADER_BOARD_PROFILE_HEADER "platform/esp32/board_profile.h"
#endif
#include BOOTLOADER_BOARD_PROFILE_HEADER
#include "core/boot_state.h"
#include "core/image_descriptor.h"

#if STATE_MAGIC != BOOT_STATE_MAGIC || \
    STATE_FORMAT_VERSION != BOOT_STATE_FORMAT_VERSION || \
    STATE_RECORD_SIZE != BOOT_STATE_RECORD_SIZE || \
    STATE_CONFIRMED != BOOT_STATE_CONFIRMED || \
    STATE_PENDING != BOOT_STATE_PENDING || \
    STATE_TRYING != BOOT_STATE_TRYING
#error "generated board profile and shared boot-state contract disagree"
#endif

#if OTA_IMAGE_DESCRIPTOR_SIZE != BOOT_IMAGE_DESCRIPTOR_SIZE || \
    OTA_IMAGE_PREFIX_SIZE != BOOT_IMAGE_DESCRIPTOR_PREFIX_SIZE
#error "generated board profile and shared image descriptor contract disagree"
#endif
