//! Explicit, hardware-independent startup health contract used before
//! confirming a bootloader-managed OTA candidate.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum StartupMilestone {
    ConfigurationLoaded = 1 << 0,
    WifiRadioInitialized = 1 << 1,
    NetworkRunnerStarted = 1 << 2,
    ConnectionSupervisorStarted = 1 << 3,
    NetworkMonitorStarted = 1 << 4,
    ControlListenerReady = 1 << 5,
    LampOutputTicked = 1 << 6,
}

pub const REQUIRED_STARTUP_HEALTH: u32 = (1 << 7) - 1;

/// Snapshot of monotonic startup milestones. This is a readiness contract,
/// not a claim that the customer's router or Internet connection is available.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct StartupHealth(u32);

impl StartupHealth {
    pub const fn from_bits(bits: u32) -> Self {
        Self(bits)
    }

    pub const fn bits(self) -> u32 {
        self.0
    }

    pub const fn with(self, milestone: StartupMilestone) -> Self {
        Self(self.0 | milestone as u32)
    }

    pub const fn is_ready(self) -> bool {
        self.0 & REQUIRED_STARTUP_HEALTH == REQUIRED_STARTUP_HEALTH
    }

    pub const fn missing(self) -> u32 {
        REQUIRED_STARTUP_HEALTH & !self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_is_not_ready_until_every_required_service_reaches_its_milestone() {
        let mut health = StartupHealth::default();
        assert!(!health.is_ready());
        assert_eq!(health.missing(), REQUIRED_STARTUP_HEALTH);

        let milestones = [
            StartupMilestone::ConfigurationLoaded,
            StartupMilestone::WifiRadioInitialized,
            StartupMilestone::NetworkRunnerStarted,
            StartupMilestone::ConnectionSupervisorStarted,
            StartupMilestone::NetworkMonitorStarted,
            StartupMilestone::ControlListenerReady,
            StartupMilestone::LampOutputTicked,
        ];
        for milestone in milestones {
            health = health.with(milestone);
            assert_eq!(health.is_ready(), health.missing() == 0);
        }
        assert!(health.is_ready());
        assert_eq!(health.missing(), 0);
    }

    #[test]
    fn readiness_ignores_unrecognized_future_bits() {
        let health = StartupHealth::from_bits(REQUIRED_STARTUP_HEALTH | (1 << 31));
        assert!(health.is_ready());
        assert_eq!(health.missing(), 0);
    }
}
