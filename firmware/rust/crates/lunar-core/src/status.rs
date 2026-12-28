//! Allocation-free device and OTA status model shared by presentation layers.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OtaPhase { Checking, Downloading, Verifying, Installing, Restarting, CheckingCandidate, Complete }

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OtaError {
    NetworkUnavailable, HttpFailure, InvalidMetadata, SignatureRejected,
    IncompatibleFirmware, ImageDigestMismatch, FlashFailure, CandidateRejected,
    InternalFailure,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct OtaProgress {
    pub phase: OtaPhase,
    pub downloaded_bytes: u32,
    /// Zero means the transport did not provide a trustworthy total length.
    pub total_bytes: u32,
}

impl OtaProgress {
    /// A percentage is exposed only when a trustworthy non-zero total is known.
    pub const fn percentage(self) -> Option<u8> {
        if self.total_bytes == 0 { None }
        else { Some(((self.downloaded_bytes as u64 * 100) / self.total_bytes as u64) as u8) }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeviceStatus {
    Booting, WifiConnecting, WifiConnected, Ready,
    Updating(OtaProgress), UpdateFailed(OtaError),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StatusTransitionError {
    UpdateAlreadyActive, UpdateNotActive, InvalidPhaseTransition,
    InvalidDownloadLength, DownloadProgressRegressed, DownloadExceedsTotal,
    CandidateNotChecked,
}

/// Small copyable source of truth for all user-facing status consumers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StatusModel { status: DeviceStatus }

impl StatusModel {
    pub const fn new() -> Self { Self { status: DeviceStatus::Booting } }
    pub const fn snapshot(&self) -> DeviceStatus { self.status }

    pub fn wifi_connecting(&mut self) {
        if !matches!(self.status, DeviceStatus::Updating(_)) { self.status = DeviceStatus::WifiConnecting; }
    }
    pub fn wifi_connected(&mut self) {
        if !matches!(self.status, DeviceStatus::Updating(_)) { self.status = DeviceStatus::WifiConnected; }
    }
    pub fn ready(&mut self) {
        if !matches!(self.status, DeviceStatus::Updating(progress) if progress.phase != OtaPhase::Complete) {
            self.status = DeviceStatus::Ready;
        }
    }

    pub fn begin_update(&mut self) -> Result<(), StatusTransitionError> {
        if matches!(self.status, DeviceStatus::Updating(_)) { return Err(StatusTransitionError::UpdateAlreadyActive); }
        self.status = DeviceStatus::Updating(OtaProgress {
            phase: OtaPhase::Checking, downloaded_bytes: 0, total_bytes: 0,
        });
        Ok(())
    }

    pub fn begin_download(&mut self, total_bytes: Option<u32>) -> Result<(), StatusTransitionError> {
        if total_bytes == Some(0) { return Err(StatusTransitionError::InvalidDownloadLength); }
        self.transition(OtaPhase::Downloading)?;
        self.set_progress(0, total_bytes.unwrap_or(0))
    }

    pub fn record_downloaded(&mut self, downloaded_bytes: u32) -> Result<(), StatusTransitionError> {
        let current = self.current_ota()?;
        if current.phase != OtaPhase::Downloading { return Err(StatusTransitionError::InvalidPhaseTransition); }
        if downloaded_bytes < current.downloaded_bytes { return Err(StatusTransitionError::DownloadProgressRegressed); }
        if current.total_bytes != 0 && downloaded_bytes > current.total_bytes {
            return Err(StatusTransitionError::DownloadExceedsTotal);
        }
        self.set_progress(downloaded_bytes, current.total_bytes)
    }

    pub fn transition(&mut self, next: OtaPhase) -> Result<(), StatusTransitionError> {
        let current = self.current_ota()?;
        let allowed = matches!((current.phase, next),
            (OtaPhase::Checking, OtaPhase::Downloading)
            | (OtaPhase::Checking, OtaPhase::Verifying)
            | (OtaPhase::Downloading, OtaPhase::Verifying)
            | (OtaPhase::Verifying, OtaPhase::Installing)
            | (OtaPhase::Installing, OtaPhase::Restarting)
            | (OtaPhase::Restarting, OtaPhase::CheckingCandidate)
            | (OtaPhase::CheckingCandidate, OtaPhase::Complete)
        );
        if !allowed { return Err(StatusTransitionError::InvalidPhaseTransition); }
        self.status = DeviceStatus::Updating(OtaProgress {
            phase: next, downloaded_bytes: current.downloaded_bytes, total_bytes: current.total_bytes,
        });
        Ok(())
    }

    pub fn fail_update(&mut self, error: OtaError) -> Result<(), StatusTransitionError> {
        self.current_ota()?;
        self.status = DeviceStatus::UpdateFailed(error);
        Ok(())
    }

    /// Marks success after the candidate image has passed startup health and
    /// persistent confirmation. The Complete state remains observable until
    /// the presentation layer deliberately returns to Ready.
    pub fn confirm_update(&mut self) -> Result<(), StatusTransitionError> {
        let current = self.current_ota()?;
        if current.phase != OtaPhase::CheckingCandidate { return Err(StatusTransitionError::CandidateNotChecked); }
        self.transition(OtaPhase::Complete)
    }

    fn current_ota(&self) -> Result<OtaProgress, StatusTransitionError> {
        match self.status {
            DeviceStatus::Updating(progress) => Ok(progress),
            _ => Err(StatusTransitionError::UpdateNotActive),
        }
    }
    fn set_progress(&mut self, downloaded_bytes: u32, total_bytes: u32) -> Result<(), StatusTransitionError> {
        let current = self.current_ota()?;
        self.status = DeviceStatus::Updating(OtaProgress {
            phase: current.phase, downloaded_bytes, total_bytes,
        });
        Ok(())
    }
}

impl Default for StatusModel {
    fn default() -> Self { Self::new() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentage_requires_trusted_total_and_uses_actual_bytes() {
        assert_eq!(OtaProgress { phase: OtaPhase::Downloading, downloaded_bytes: 640, total_bytes: 1000 }.percentage(), Some(64));
        assert_eq!(OtaProgress { phase: OtaPhase::Downloading, downloaded_bytes: 640, total_bytes: 0 }.percentage(), None);
    }

    #[test]
    fn update_lifecycle_requires_ordered_phases_and_candidate_confirmation() {
        let mut status = StatusModel::new();
        status.begin_update().unwrap();
        assert_eq!(status.transition(OtaPhase::Installing), Err(StatusTransitionError::InvalidPhaseTransition));
        status.begin_download(Some(1000)).unwrap();
        status.record_downloaded(640).unwrap();
        status.transition(OtaPhase::Verifying).unwrap();
        status.transition(OtaPhase::Installing).unwrap();
        status.transition(OtaPhase::Restarting).unwrap();
        status.transition(OtaPhase::CheckingCandidate).unwrap();
        status.confirm_update().unwrap();
        assert!(matches!(status.snapshot(), DeviceStatus::Updating(OtaProgress { phase: OtaPhase::Complete, .. })));
        status.ready();
        assert_eq!(status.snapshot(), DeviceStatus::Ready);
    }

    #[test]
    fn download_progress_rejects_regression_and_overrun() {
        let mut status = StatusModel::new();
        status.begin_update().unwrap();
        status.begin_download(Some(100)).unwrap();
        status.record_downloaded(50).unwrap();
        assert_eq!(status.record_downloaded(49), Err(StatusTransitionError::DownloadProgressRegressed));
        assert_eq!(status.record_downloaded(101), Err(StatusTransitionError::DownloadExceedsTotal));
    }

    #[test]
    fn unknown_content_length_never_fabricates_percentage() {
        let mut status = StatusModel::new();
        status.begin_update().unwrap();
        status.begin_download(None).unwrap();
        status.record_downloaded(4096).unwrap();
        let DeviceStatus::Updating(progress) = status.snapshot() else { panic!("expected update status") };
        assert_eq!(progress.downloaded_bytes, 4096);
        assert_eq!(progress.percentage(), None);
    }

    #[test]
    fn wifi_events_cannot_overwrite_an_active_update() {
        let mut status = StatusModel::new();
        status.begin_update().unwrap();
        status.wifi_connected();
        assert!(matches!(status.snapshot(), DeviceStatus::Updating(_)));
    }

    #[test]
    fn failed_update_is_explicit_and_retryable() {
        let mut status = StatusModel::new();
        status.begin_update().unwrap();
        status.fail_update(OtaError::SignatureRejected).unwrap();
        assert_eq!(status.snapshot(), DeviceStatus::UpdateFailed(OtaError::SignatureRejected));
        status.begin_update().unwrap();
        assert!(matches!(status.snapshot(), DeviceStatus::Updating(_)));
    }

    #[test]
    fn zero_length_and_duplicate_updates_are_rejected() {
        let mut status = StatusModel::new();
        status.begin_update().unwrap();
        assert_eq!(status.begin_update(), Err(StatusTransitionError::UpdateAlreadyActive));
        assert_eq!(status.begin_download(Some(0)), Err(StatusTransitionError::InvalidDownloadLength));
    }
}
