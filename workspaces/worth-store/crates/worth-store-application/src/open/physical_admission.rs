//! Admit one physical Store owner for a Directory Home.

mod media_admission;
mod profile;
mod recovery_refusal;
mod serving_open_refusal;

pub use serving_open_refusal::{
    ApplicationHomeServingOpenCause, ApplicationHomeServingOpenRefusal,
};

pub(crate) use profile::placement;
#[cfg(feature = "certification-test-authority")]
pub use profile::ApplicationHomeCertificationProfile;

// The output catalog encodes its member layout with the default chunk size.
pub(crate) const BUDGET: StorageBudgetEnvelope = StorageBudgetEnvelope::DEFAULT;

use std::path::Path;

use worth_proof::TransitionOutcome;
#[cfg(feature = "certification-test-authority")]
use worth_store::physical_runtime::PhysicalRecoveryProcessYieldpoint;
use worth_store::physical_runtime::{
    FilesystemAccessPosture, FilesystemMediaAdmission, MediaOwnedPhysicalRuntime, PhysicalOpenMode,
    PhysicalOpenOutcome, PhysicalRecordInitialization, PhysicalStore, RecoveryFailureReport,
    RecoveryOutcomeKind, RecoveryReportEnvelope, ServingPhysicalRuntime, StorageBudgetEnvelope,
    StoreCommitDurability,
};

/// Which physical step refused, so a caller can tell an unusable location
/// from a Store that recovery would not admit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ApplicationHomePhysicalStage {
    RuntimeAdmission,
    MediaAdmission,
    DurabilityAdmission,
    Initialization,
    RecoveryAdmission,
    Recovery,
    ServingOpen,
}

/// A physical Store step that refused, with the Store's own description.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApplicationHomePhysicalRefusal {
    stage: ApplicationHomePhysicalStage,
    detail: String,
    kind: ApplicationHomePhysicalRefusalKind,
    recovery_effects: Option<u64>,
    recovery_failure: Option<Box<RecoveryFailureReport>>,
}

impl ApplicationHomePhysicalRefusal {
    fn new(stage: ApplicationHomePhysicalStage, detail: impl Into<String>) -> Self {
        Self {
            stage,
            detail: detail.into(),
            kind: ApplicationHomePhysicalRefusalKind::PhysicalStep,
            recovery_effects: None,
            recovery_failure: None,
        }
    }

    /// The separate serving-open phase was replaced by unified physical recovery.
    pub fn serving_open(&self) -> Option<&ApplicationHomeServingOpenRefusal> {
        None
    }

    /// The typed Store refusal and progress from the unified recovery call.
    pub fn recovery_failure(&self) -> Option<&RecoveryFailureReport> {
        self.recovery_failure.as_deref()
    }

    /// Recovery effects already performed when the physical refusal was decided.
    pub fn recovery_effects(&self) -> Option<u64> {
        self.recovery_effects
    }

    pub fn kind(&self) -> ApplicationHomePhysicalRefusalKind {
        self.kind
    }

    pub fn stage(&self) -> ApplicationHomePhysicalStage {
        self.stage
    }

    pub fn detail(&self) -> &str {
        &self.detail
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApplicationHomePhysicalRefusalKind {
    PhysicalStep,
    DiscardPending,
    MutationOwnerContended,
    RelocatedStoreRoot,
    UnsupportedRootSchema { observed: u32 },
}

type Refusal = ApplicationHomePhysicalRefusal;
type Stage = ApplicationHomePhysicalStage;

/// How a home reaches its Store: production media admission and the
/// production recovery entry. Certification may substitute a fault-scheduled
/// media admission or a recovery that parks at a process yieldpoint; every
/// other step is unchanged.
pub(crate) struct PhysicalOpening {
    media: FilesystemMediaAdmission,
    #[cfg(feature = "certification-test-authority")]
    recovery_yieldpoint: Option<PhysicalRecoveryProcessYieldpoint>,
    commit_durability: StoreCommitDurability,
    storage_budget: StorageBudgetEnvelope,
}

impl PhysicalOpening {
    pub(crate) fn production() -> Self {
        Self {
            media: FilesystemMediaAdmission::production(
                FilesystemAccessPosture::CoordinatedServiceAccount,
            ),
            #[cfg(feature = "certification-test-authority")]
            recovery_yieldpoint: None,
            commit_durability: Default::default(),
            storage_budget: Default::default(),
        }
    }

    /// The commit durability the opened Store declares.
    pub(crate) const fn with_commit_durability(
        mut self,
        durability: StoreCommitDurability,
    ) -> Self {
        self.commit_durability = durability;
        self
    }

    pub(crate) const fn with_storage_budget(mut self, budget: StorageBudgetEnvelope) -> Self {
        self.storage_budget = budget;
        self
    }

    #[cfg(feature = "certification-test-authority")]
    pub(crate) fn with_media(mut self, media: FilesystemMediaAdmission) -> Self {
        self.media = media;
        self
    }

    #[cfg(feature = "certification-test-authority")]
    pub(crate) fn with_recovery_yieldpoint(
        mut self,
        yieldpoint: PhysicalRecoveryProcessYieldpoint,
    ) -> Self {
        self.recovery_yieldpoint = Some(yieldpoint);
        self
    }
}

pub(crate) struct OpenedPhysicalHome {
    pub(crate) serving: ServingPhysicalRuntime,
    pub(crate) report: RecoveryReportEnvelope,
}

pub(crate) fn open(root: &Path, opening: PhysicalOpening) -> Result<OpenedPhysicalHome, Refusal> {
    let profile = profile::AdmittedHomePhysicalProfile::admit(opening.storage_budget)?;
    let media = media_admission::admit(root, opening.media, profile.budget)?;
    let request = record_request(&media, opening.commit_durability, profile)?;
    #[cfg(feature = "certification-test-authority")]
    let media = match opening.recovery_yieldpoint {
        Some(yieldpoint) => media.with_recovery_yieldpoint(yieldpoint),
        None => media,
    };
    let PhysicalOpenOutcome { runtime, report } =
        PhysicalStore::open_or_recover(media, request, PhysicalOpenMode::CreateIfMissing)
            .map_err(recovery_refusal::classify)?;
    if report.outcome != RecoveryOutcomeKind::CreatedFresh {
        release_abandoned_staging(&runtime);
    }
    Ok(OpenedPhysicalHome {
        serving: runtime,
        report,
    })
}

fn record_request(
    media: &MediaOwnedPhysicalRuntime,
    commit: StoreCommitDurability,
    profile: profile::AdmittedHomePhysicalProfile,
) -> Result<PhysicalRecordInitialization, Refusal> {
    let durability = admit_durability(
        media.physical_durability_admission_basis(),
        commit,
        profile.budget,
    )?;
    Ok(PhysicalRecordInitialization::new(
        profile::record_format(),
        profile::placement(),
        profile.access,
        durability,
    )
    .with_residency_policy(profile.residency)
    .with_journal_registry(crate::registry::registry()))
}

/// Releases chunks left staged by an interrupted application checkpoint.
/// A refused release leaves them for the next staging session.
fn release_abandoned_staging(serving: &ServingPhysicalRuntime) {
    let Ok(records) = serving.anchored_records() else {
        return;
    };
    let deadline =
        worth_store::physical_runtime::PhysicalMutationDeadline::after_milliseconds(120_000)
            .expect("fixed positive physical policy");
    let _ = records.reclaim_abandoned_staging(profile::placement(), deadline);
}

/// The name of a transition outcome that did not succeed, for refusal
/// details. The typed stage carries the meaning; this only renders it.
pub(crate) fn unfinished_outcome<S, D, Def, St, Reb, F>(
    outcome: &TransitionOutcome<S, D, Def, St, Reb, F>,
) -> &'static str {
    match outcome {
        TransitionOutcome::Success(_) => "succeeded",
        TransitionOutcome::Denied(_) => "denied",
        TransitionOutcome::Deferred(_) => "deferred",
        TransitionOutcome::Stale(_) => "stale",
        TransitionOutcome::RebindRequired(_) => "rebind required",
        TransitionOutcome::Failed(_) => "failed",
    }
}

fn admit_durability(
    basis: Result<
        worth_store::physical_runtime::PhysicalDurabilityAdmissionBasis,
        worth_store::physical_runtime::BackendCapabilityAdmissionDenial,
    >,
    commit: StoreCommitDurability,
    budget: StorageBudgetEnvelope,
) -> Result<worth_store::physical_runtime::AdmittedPhysicalDurabilityPolicy, Refusal> {
    let basis = basis.map_err(|_| {
        Refusal::new(
            Stage::DurabilityAdmission,
            "Store durability basis unavailable",
        )
    })?;
    match profile::durability(budget)
        .commit_durability(commit)
        .admit(basis)
        .into_raw()
    {
        TransitionOutcome::Success(policy) => Ok(policy),
        other => Err(Refusal::new(
            Stage::DurabilityAdmission,
            unfinished_outcome(&other),
        )),
    }
}

fn require_no_discard(root: &Path) -> Result<(), Refusal> {
    if crate::discard::pending(root)
        .map_err(|e| Refusal::new(Stage::MediaAdmission, e.to_string()))?
    {
        return Err(discard_pending());
    }
    Ok(())
}

fn discard_pending() -> Refusal {
    let mut refusal = Refusal::new(
        Stage::MediaAdmission,
        "explicit Home discard must finish before opening",
    );
    refusal.kind = ApplicationHomePhysicalRefusalKind::DiscardPending;
    refusal
}
