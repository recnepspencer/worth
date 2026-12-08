use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::Duration;

const WAIT_DEADLINE: Duration = Duration::from_secs(60);
static MARKER_TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);

fn publish_marker_atomically(path: &Path, label: &str) {
    let parent = path
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let pid = std::process::id();
    let (mut file, tmp) = loop {
        let seq = MARKER_TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let candidate = parent.join(format!(".worth-yieldpoint-{pid}-{seq}.tmp"));
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(file) => break (file, candidate),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => panic!("create recovery yieldpoint temp marker: {error}"),
        }
    };
    file.write_all(label.as_bytes())
        .unwrap_or_else(|error| panic!("write recovery yieldpoint temp marker: {error}"));
    drop(file);
    std::fs::rename(&tmp, path)
        .unwrap_or_else(|error| panic!("publish recovery yieldpoint marker: {error}"));
}

/// A named process boundary used by the fresh-process recovery proof.
///
/// The probe is inert unless the recovery entry point explicitly receives it.
/// It is descriptive test instrumentation, not a recovery authority or an
/// input decoded from the Store.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhysicalRecoveryYieldpointStage {
    ServingHandoff,
    WalStaged,
    OrphansRemoved,
    RootPublicationComplete,
    StagingMaterialization,
    StagingSynchronization,
    CandidateMaterialization,
    CandidateSynchronization,
    RootProtocolReplacement,
    RecordNamespaceSynchronization,
    FreshReopenCurrentSelector,
    FreshReopenRootManifest,
    FreshReopenExactBinding,
    CleanupFreshnessRead,
    CleanupRemoval,
    /// After recovery adjudicated the dead runtime's obligations and made the
    /// selected checkpoint's publication durable, before it discharges any.
    ObligationDischarge,
}

impl PhysicalRecoveryYieldpointStage {
    /// Phase boundaries reached by `PhysicalStore::open_or_recover` on an existing Store.
    pub const UNIFIED_OPEN: [Self; 4] = [
        Self::WalStaged,
        Self::OrphansRemoved,
        Self::RootPublicationComplete,
        Self::ServingHandoff,
    ];

    pub fn from_label(label: &str) -> Option<Self> {
        Some(match label {
            "serving-handoff" => Self::ServingHandoff,
            "wal-staged" => Self::WalStaged,
            "orphans-removed" => Self::OrphansRemoved,
            "root-publication-complete" => Self::RootPublicationComplete,
            "staging-materialization" => Self::StagingMaterialization,
            "staging-synchronization" => Self::StagingSynchronization,
            "candidate-materialization" => Self::CandidateMaterialization,
            "candidate-synchronization" => Self::CandidateSynchronization,
            "root-protocol-replacement" => Self::RootProtocolReplacement,
            "record-namespace-synchronization" => Self::RecordNamespaceSynchronization,
            "fresh-reopen-current-selector" => Self::FreshReopenCurrentSelector,
            "fresh-reopen-root-manifest" => Self::FreshReopenRootManifest,
            "fresh-reopen-exact-binding" => Self::FreshReopenExactBinding,
            "cleanup-freshness-read" => Self::CleanupFreshnessRead,
            "cleanup-removal" => Self::CleanupRemoval,
            "obligation-discharge" => Self::ObligationDischarge,
            _ => return None,
        })
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::ServingHandoff => "serving-handoff",
            Self::WalStaged => "wal-staged",
            Self::OrphansRemoved => "orphans-removed",
            Self::RootPublicationComplete => "root-publication-complete",
            Self::StagingMaterialization => "staging-materialization",
            Self::StagingSynchronization => "staging-synchronization",
            Self::CandidateMaterialization => "candidate-materialization",
            Self::CandidateSynchronization => "candidate-synchronization",
            Self::RootProtocolReplacement => "root-protocol-replacement",
            Self::RecordNamespaceSynchronization => "record-namespace-synchronization",
            Self::FreshReopenCurrentSelector => "fresh-reopen-current-selector",
            Self::FreshReopenRootManifest => "fresh-reopen-root-manifest",
            Self::FreshReopenExactBinding => "fresh-reopen-exact-binding",
            Self::CleanupFreshnessRead => "cleanup-freshness-read",
            Self::CleanupRemoval => "cleanup-removal",
            Self::ObligationDischarge => "obligation-discharge",
        }
    }
}

/// Explicitly armed recovery instrumentation for one child process.
///
/// The parent test waits for `reached`, then kills the child. A release file
/// is also supported so the same seam can be exercised without a kill.
#[derive(Debug, Clone)]
pub struct PhysicalRecoveryProcessYieldpoint {
    clock: worth_execution::MonotonicClock,
    stage: PhysicalRecoveryYieldpointStage,
    reached: PathBuf,
    release: PathBuf,
    cancel: PathBuf,
    wait_deadline: Duration,
}

#[must_use = "a cancelled or timed-out recovery yieldpoint must become a recovery outcome"]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhysicalRecoveryYieldpointWaitResult {
    NotArmed,
    Released,
    Cancelled { partial_effect_possible: bool },
    DeadlineExceeded { partial_effect_possible: bool },
}

impl PhysicalRecoveryYieldpointWaitResult {
    pub const fn is_interrupted(self) -> bool {
        matches!(self, Self::Cancelled { .. } | Self::DeadlineExceeded { .. })
    }

    pub const fn partial_effect_possible(self) -> bool {
        match self {
            Self::Cancelled {
                partial_effect_possible,
            }
            | Self::DeadlineExceeded {
                partial_effect_possible,
            } => partial_effect_possible,
            Self::NotArmed | Self::Released => false,
        }
    }
}

impl PhysicalRecoveryProcessYieldpoint {
    pub fn new(
        clock: worth_execution::MonotonicClock,
        stage: PhysicalRecoveryYieldpointStage,
        reached: PathBuf,
        release: PathBuf,
        cancel: PathBuf,
    ) -> Self {
        Self::new_with_wait_deadline(clock, stage, reached, release, cancel, WAIT_DEADLINE)
    }

    pub fn new_with_wait_deadline(
        clock: worth_execution::MonotonicClock,
        stage: PhysicalRecoveryYieldpointStage,
        reached: PathBuf,
        release: PathBuf,
        cancel: PathBuf,
        wait_deadline: Duration,
    ) -> Self {
        Self {
            clock,
            stage,
            reached,
            release,
            cancel,
            wait_deadline,
        }
    }

    pub const fn stage(&self) -> PhysicalRecoveryYieldpointStage {
        self.stage
    }

    pub fn pause_after(
        &self,
        stage: PhysicalRecoveryYieldpointStage,
    ) -> PhysicalRecoveryYieldpointWaitResult {
        self.pause_after_with_deadline(stage, self.wait_deadline)
    }

    fn pause_after_with_deadline(
        &self,
        stage: PhysicalRecoveryYieldpointStage,
        wait_deadline: Duration,
    ) -> PhysicalRecoveryYieldpointWaitResult {
        if self.stage != stage {
            return PhysicalRecoveryYieldpointWaitResult::NotArmed;
        }
        publish_marker_atomically(&self.reached, stage.label());
        let deadline = self.clock.now() + wait_deadline;
        while !self.release.exists() {
            if self.cancel.exists() {
                return PhysicalRecoveryYieldpointWaitResult::Cancelled {
                    partial_effect_possible: true,
                };
            }
            if self.clock.now() >= deadline {
                return PhysicalRecoveryYieldpointWaitResult::DeadlineExceeded {
                    partial_effect_possible: true,
                };
            }
            thread::sleep(Duration::from_millis(10));
        }
        PhysicalRecoveryYieldpointWaitResult::Released
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_paths(label: &str) -> (std::path::PathBuf, std::path::PathBuf, std::path::PathBuf) {
        let root = std::env::temp_dir().join(format!(
            "worth-store-yieldpoint-{label}-{}-{}",
            std::process::id(),
            getrandom::u64().expect("test scratch identity requires OS entropy")
        ));
        std::fs::create_dir_all(&root).expect("create yieldpoint test directory");
        (
            root.join("reached"),
            root.join("release"),
            root.join("cancel"),
        )
    }

    #[test]
    fn cancellation_is_reported_after_the_named_boundary() {
        let (reached, release, cancel) = test_paths("cancel");
        std::fs::write(&cancel, "cancel").expect("arm cancellation");
        let yieldpoint = PhysicalRecoveryProcessYieldpoint::new(
            worth_execution::MonotonicClock::system(),
            PhysicalRecoveryYieldpointStage::StagingMaterialization,
            reached.clone(),
            release,
            cancel,
        );

        assert_eq!(
            yieldpoint.pause_after(PhysicalRecoveryYieldpointStage::StagingMaterialization),
            PhysicalRecoveryYieldpointWaitResult::Cancelled {
                partial_effect_possible: true,
            }
        );
        assert_eq!(
            std::fs::read_to_string(reached).expect("read reached marker"),
            "staging-materialization"
        );
    }

    #[test]
    fn marker_publication_preserves_sibling_pending_cancel_marker() {
        let (reached_base, release, _) = test_paths("sibling-pending");
        let dir = reached_base.parent().unwrap();
        let reached = dir.join("stage.ready");
        let cancel = dir.join("stage.pending");
        std::fs::write(&cancel, "cancel").expect("arm cancel marker");
        let yieldpoint = PhysicalRecoveryProcessYieldpoint::new(
            worth_execution::MonotonicClock::system(),
            PhysicalRecoveryYieldpointStage::StagingMaterialization,
            reached.clone(),
            release,
            cancel.clone(),
        );
        assert_eq!(
            yieldpoint.pause_after(PhysicalRecoveryYieldpointStage::StagingMaterialization),
            PhysicalRecoveryYieldpointWaitResult::Cancelled {
                partial_effect_possible: true,
            }
        );
        assert_eq!(
            std::fs::read_to_string(&reached).unwrap(),
            "staging-materialization"
        );
        assert_eq!(std::fs::read_to_string(&cancel).unwrap(), "cancel");
    }

    #[test]
    fn expired_boundary_is_reported_as_partial_effect_possible() {
        let (reached, release, cancel) = test_paths("deadline");
        let yieldpoint = PhysicalRecoveryProcessYieldpoint::new(
            worth_execution::MonotonicClock::system(),
            PhysicalRecoveryYieldpointStage::StagingSynchronization,
            reached,
            release,
            cancel,
        );

        assert_eq!(
            yieldpoint.pause_after_with_deadline(
                PhysicalRecoveryYieldpointStage::StagingSynchronization,
                Duration::ZERO,
            ),
            PhysicalRecoveryYieldpointWaitResult::DeadlineExceeded {
                partial_effect_possible: true,
            }
        );
    }

    #[test]
    fn configured_process_deadline_is_distinct_from_cancellation() {
        let (reached, release, cancel) = test_paths("configured-deadline");
        let yieldpoint = PhysicalRecoveryProcessYieldpoint::new_with_wait_deadline(
            worth_execution::MonotonicClock::system(),
            PhysicalRecoveryYieldpointStage::CandidateMaterialization,
            reached,
            release,
            cancel,
            Duration::ZERO,
        );

        assert_eq!(
            yieldpoint.pause_after(PhysicalRecoveryYieldpointStage::CandidateMaterialization),
            PhysicalRecoveryYieldpointWaitResult::DeadlineExceeded {
                partial_effect_possible: true,
            }
        );
    }
}
