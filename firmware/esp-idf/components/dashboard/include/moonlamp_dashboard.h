#ifndef MOONLAMP_DASHBOARD_H
#define MOONLAMP_DASHBOARD_H

#include "esp_err.h"

#ifdef __cplusplus
extern "C" {
#endif

/*
 * Start the local, read-only device dashboard lifecycle. The HTTP service is
 * exposed only while the station has an IPv4 address. No credentials or
 * mutating controls are exposed by this initial dashboard slice.
 */
esp_err_t moonlamp_dashboard_init(void);

#ifdef __cplusplus
}
#endif
#endif
