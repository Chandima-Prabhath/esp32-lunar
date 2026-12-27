//! Shared, allocation-free boot health milestones.
//!
//! Milestones are monotonic during one boot. External Wi-Fi association and
//! DHCP are deliberately not required: router availability is not firmware
//! integrity. The radio, network runner, reconnect supervisor, local listener
//! and lamp output loop must all have started before OTA confirmation.

use core::sync::atomic::{AtomicU32, Ordering};
use lunar_core::health::{StartupHealth, StartupMilestone};

static BOOT_HEALTH: AtomicU32 = AtomicU32::new(0);

pub fn mark(milestone: StartupMilestone) {
    BOOT_HEALTH.fetch_or(milestone as u32, Ordering::Release);
}

pub fn snapshot() -> StartupHealth {
    StartupHealth::from_bits(BOOT_HEALTH.load(Ordering::Acquire))
}

pub fn is_ready() -> bool {
    snapshot().is_ready()
}
