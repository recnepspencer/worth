//! Re-qualification of the same recovery root for a further recovery pass.
//!
//! Recovery replays a WAL-first chain one root step per pass. A pass releases
//! its media when it hands off, so the next pass qualifies the already-existing
//! root again with the same fault schedule, and must observe the same root
//! profile binding the first pass qualified.

use std::path::PathBuf;

use super::{NamespaceAdmissionOrigin, QualifiedRecoveryParts};
use crate::filesystem_media::qualification_basis::RootProfileBinding;
use crate::filesystem_media::MediaFaultSchedule;
use crate::recovery_media::RecoveryFilesystemQualificationError;

/// Everything a further pass needs to qualify the root a pass qualified.
#[derive(Clone)]
pub(crate) struct RecoveryQualificationContinuation {
    root: PathBuf,
    schedule: MediaFaultSchedule,
    binding: RootProfileBinding,
}

/// The parts of a qualification request a continuation repeats.
pub(super) struct ContinuationSeed {
    pub(super) root: PathBuf,
    pub(super) schedule: MediaFaultSchedule,
}

impl ContinuationSeed {
    pub(super) fn bind(self, binding: RootProfileBinding) -> RecoveryQualificationContinuation {
        RecoveryQualificationContinuation {
            root: self.root,
            schedule: self.schedule,
            binding,
        }
    }
}

impl RecoveryQualificationContinuation {
    /// Qualifies the same existing root again without creating missing
    /// namespace artifacts. A root whose profile binding changed since the
    /// first qualification is refused as `RootIdentityChanged`.
    pub(crate) fn requalify(
        &self,
    ) -> Result<QualifiedRecoveryParts, RecoveryFilesystemQualificationError> {
        super::qualify_recovery_with_schedule(
            &self.root,
            self.schedule.clone(),
            NamespaceAdmissionOrigin::Existing,
            Some(self.binding.clone()),
        )
    }
}
