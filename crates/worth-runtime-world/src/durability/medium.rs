use super::{WorldDurableArtifact, WorldDurableFrameDenial};
use std::fmt::Debug;
use worth_execution::{ExecutionRequest, WorkCeilingDenial};
use worth_foundational::facade::{
    DurableWorldOwnerIdentity, HomeIncarnation, HomeIncarnationDomain, WorldDurableJournal,
};
mod completion;
mod follower;
pub use completion::WorldPublicationCompletion;
pub use follower::{
    WorldOccurrenceFollower, WorldOccurrenceFollowerFate, WorldRelationalCommitEvidence,
};

#[derive(Clone, Debug)]
pub struct WorldDurableHomeBinding {
    owner: DurableWorldOwnerIdentity,
    incarnation: HomeIncarnation,
    domain: Option<HomeIncarnationDomain>,
    program_revision: [u8; 32],
    transition: Option<worth_proof::HomeProgramTransitionAuthority>,
    program_source: Option<worth_proof::InstalledBranchProgramSourceAuthority>,
    transition_attempt_frontier: Option<u64>,
    pub(in crate::durability) lineage: Option<std::sync::Arc<super::WorldHomeProgramLineage>>,
}
impl WorldDurableHomeBinding {
    /// Data provided by the trusted admitted adapter contract, not physical
    /// authentication. Only the restricted Home composition attaches it.
    pub fn from_admitted_adapter(
        owner: DurableWorldOwnerIdentity,
        incarnation: HomeIncarnation,
        program_revision: [u8; 32],
    ) -> Self {
        Self {
            owner,
            incarnation,
            domain: None,
            program_revision,
            transition: None,
            program_source: None,
            transition_attempt_frontier: None,
            lineage: None,
        }
    }
    /// Installed by the actual Home program-source owner, never a per-request verifier.
    pub fn with_branch_program_source_authority(
        mut self,
        authority: worth_proof::InstalledBranchProgramSourceAuthority,
    ) -> Self {
        self.program_source = Some(authority);
        self
    }
    pub(crate) fn branch_program_source_authority(
        &self,
    ) -> Option<&worth_proof::InstalledBranchProgramSourceAuthority> {
        self.program_source.as_ref()
    }
    pub const fn owner(&self) -> DurableWorldOwnerIdentity {
        self.owner
    }
    /// The durable domain the Home recorded when it was created.
    pub fn with_incarnation_domain(mut self, domain: HomeIncarnationDomain) -> Self {
        self.domain = Some(domain);
        self
    }
    /// What separates this Home's identities from its forks'. Absent when the
    /// adapter recorded none.
    pub const fn incarnation_domain(&self) -> Option<HomeIncarnationDomain> {
        self.domain
    }
    pub const fn incarnation(&self) -> HomeIncarnation {
        self.incarnation
    }
    pub const fn program_revision(&self) -> [u8; 32] {
        self.program_revision
    }

    pub(crate) fn prepare_program_history(
        mut self,
        steps: impl ExactSizeIterator<
            Item = worth_foundational::facade::HomeProgramTransitionProgramStep,
        >,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<Self, super::WorldReadmissionDenial> {
        let lineage = self
            .lineage
            .take()
            .ok_or(super::WorldReadmissionDenial::ProgramRevisionMismatch)?;
        self.lineage = Some(lineage.with_program_steps(steps, request)?);
        Ok(self)
    }

    pub(crate) fn successor(
        &self,
        program_revision: [u8; 32],
        through: worth_foundational::facade::DurableCompositePublicationAttemptIdentity,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<Self, super::WorldReadmissionDenial> {
        if through.owner() != self.owner {
            return Err(super::WorldReadmissionDenial::ForeignOwner);
        }
        let boundary = worth_foundational::facade::HomeProgramRevisionBoundary::from_recorded(
            worth_foundational_identities::facade::CanonicalDigestId::new(self.program_revision),
            worth_foundational_identities::facade::CanonicalDigestId::new(program_revision),
            through,
        );
        let lineage =
            super::WorldHomeProgramLineage::extend(self.lineage.as_deref(), boundary, request)?;
        let mut successor = self.clone();
        successor.program_revision = program_revision;
        successor.lineage = Some(lineage);
        Ok(successor)
    }

    /// Source DATA from the protected Home intent chain. This grants neither
    /// a World writer nor permission to fabricate an original publication.
    pub fn with_recorded_program_lineage(
        mut self,
        lineage: std::sync::Arc<super::WorldHomeProgramLineage>,
    ) -> Result<Self, super::WorldReadmissionDenial> {
        if lineage.owner() != self.owner || lineage.current().bytes() != &self.program_revision {
            return Err(super::WorldReadmissionDenial::ProgramRevisionMismatch);
        }
        self.lineage = Some(lineage);
        Ok(self)
    }

    pub(crate) fn admits_checkpoint_revision(
        &self,
        revision: [u8; 32],
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<bool, super::WorldReadmissionDenial> {
        match &self.lineage {
            None => Ok(revision == self.program_revision),
            Some(lineage) => lineage.admits_checkpoint(revision, request),
        }
    }

    pub(crate) fn admits_root_revision(&self, revision: [u8; 32]) -> bool {
        self.lineage
            .as_ref()
            .map_or(self.program_revision == revision, |lineage| {
                lineage.initial().bytes() == &revision
            })
    }

    /// The actual Home composition attaches this verifier once. An individual
    /// transition caller cannot substitute its own admission authority.
    pub fn with_home_transition_authority(
        mut self,
        transition: worth_proof::HomeProgramTransitionAuthority,
    ) -> Self {
        self.transition = Some(transition);
        self
    }

    /// Supplemental original reservations admitted from the actual Home intent journal.
    /// This does not replace or rewrite checkpoint/source frontier facts.
    pub fn with_home_transition_attempt_frontier(mut self, frontier: Option<u64>) -> Self {
        self.transition_attempt_frontier = frontier;
        self
    }
    pub(crate) fn transition_attempt_frontier(&self) -> Option<u64> {
        self.transition_attempt_frontier
    }

    pub(crate) fn transition_authority(
        &self,
    ) -> Option<&worth_proof::HomeProgramTransitionAuthority> {
        self.transition.as_ref()
    }
}
#[derive(Debug)]
pub enum WorldDurableMediumDenial {
    NameAllocation,
    OccurrenceReopenRequired,
    Allocation(worth_execution::ExecutionAllocationDenial),
    Backing(worth_execution::ExecutionRequestArrayDenial),
    Ordered(worth_execution::ExecutionOrderedMapDenial),
    Request(WorkCeilingDenial),
    Frame(WorldDurableFrameDenial),
    NativeDescription(Box<worth_relational::facade::branch::RelationalRecordedComponentRefusal>),
    Unavailable,
    PublicationBusy,
    PublicationUnresolved,
    StaleCheckpoint,
    CheckpointSelectionRequired,
    CheckpointOriginRetention,
    /// Adapter-supplied detail. Display and operator reports withhold it.
    /// The adapter supplies text here, so there is no original Error to borrow.
    Storage(String),
}
impl From<WorldDurableFrameDenial> for WorldDurableMediumDenial {
    fn from(cause: WorldDurableFrameDenial) -> Self {
        Self::Frame(cause)
    }
}
#[derive(Debug)]
pub enum WorldPublicationObservation {
    Pending,
    /// The medium staged the subject to ride in the Home's next WAL member.
    /// Nothing about it is durable yet; observing the same subject again
    /// answers its real fate, publishing what is staged if it must.
    Staged,
    /// Selection is known, but the actual owner-issued committed carrier has
    /// not been readmitted. This does not describe an unknown physical fate.
    EvidenceRequired,
    Finished(WorldPublicationCompletion),
}
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum WorldPublicationTaskPosture {
    Busy,
    Unsettled,
    Terminal,
}
/// Trusted owner port implemented by Store Application's private adapter.
/// An arbitrary implementation does not authenticate filesystem ownership.
pub trait RuntimeWorldDurableMedium: Debug + Send + Sync {
    fn binding(&self) -> &WorldDurableHomeBinding;
    /// Blind an occurrence coordinate using the attached Home's secret.
    /// This produces disclosure data without granting any history access.
    fn blind_history_occurrence(
        &self,
        _request: &ExecutionRequest<'_, '_>,
        _commit: worth_foundational::facade::DurableCompositeCommitIdentity,
    ) -> Result<[u8; 32], WorldDurableMediumDenial> {
        Err(WorldDurableMediumDenial::Unavailable)
    }
    /// A no-I/O snapshot of the actual retained task slots. Terminal includes
    /// terminal indeterminate custody: it permits teardown, never serving or
    /// a NoEffect conclusion. Home retains those tasks through physical close.
    fn publication_task_posture(&self) -> WorldPublicationTaskPosture;
    /// Retire this exact adapter's physical serving share without waiting or
    /// destroying its original allocation. The Home's Native/physical keepers
    /// remain borrowed throughout; a stopped request preserves active custody.
    fn retire_for_home(
        &self,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<(), WorldDurableMediumDenial>;

    /// Acquire one actual protected physical W root without payload I/O.
    /// Called only while the actual durable publication reservation is held.
    /// The same original request funds metadata and nonwaiting admission.
    fn capture_checkpoint_source(
        &self,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<Box<dyn super::checkpoint::WorldCheckpointReadSource>, WorldDurableMediumDenial>;
    /// Query/advance the actual retained publication for this original subject.
    /// Implementations must never pair a caller-supplied fate with another receipt.
    fn advance_publication(
        &self,
        subject: &WorldDurableArtifact,
        execution: &ExecutionRequest<'_, '_>,
    ) -> WorldPublicationObservation;
    /// Stage `subject` to ride in the Home's next WAL member, observing
    /// `Staged`, or answer exactly as `advance_publication` would.
    fn stage_publication(
        &self,
        subject: &WorldDurableArtifact,
        execution: &ExecutionRequest<'_, '_>,
    ) -> WorldPublicationObservation {
        self.advance_publication(subject, execution)
    }
    /// Remove a staged `subject` before any publication. `false` when it is
    /// not staged, or when a later staged entry already follows it.
    fn withdraw_staged_publication(&self, _subject: &WorldDurableArtifact) -> bool {
        false
    }
    /// Offers World's occurrence to one canonical commit during the returned
    /// scope. An unsupported medium declines the offer.
    fn scope_occurrence_follower(
        &self,
        _follower: std::sync::Arc<dyn WorldOccurrenceFollower>,
    ) -> Option<WorldOccurrenceFollowerScope> {
        None
    }

    /// The current owner call requires its occurrence and its retention
    /// acquisition to share the canonical Relational commit's WAL member.
    fn requires_occurrence_follower(&self) -> bool {
        false
    }

    /// Offers an admitted head move's entry as a mandatory follower of the
    /// next World record this thread publishes on `journal`. The lead must
    /// refuse rather than publish without it. `None` refuses the head move.
    fn scope_head_move_follower(
        &self,
        _journal: WorldDurableJournal,
        _follower: std::sync::Arc<dyn crate::head_move::WorldHeadMoveFollower>,
    ) -> Option<crate::head_move::HeadMoveFollowerScope> {
        None
    }
}

/// Holds the medium's synchronous occurrence offer until the Relational leg
/// returns or unwinds.
#[must_use]
pub struct WorldOccurrenceFollowerScope(Option<Box<dyn FnOnce()>>);

impl WorldOccurrenceFollowerScope {
    pub fn new(withdraw: impl FnOnce() + 'static) -> Self {
        Self(Some(Box::new(withdraw)))
    }
}

impl Drop for WorldOccurrenceFollowerScope {
    fn drop(&mut self) {
        if let Some(withdraw) = self.0.take() {
            withdraw();
        }
    }
}

use worth_execution::report::Disposition::{CorrectInput, Escalate, Final, Retry};
use worth_execution::report::RetryHint::{AfterBackoff, WithFreshAuthority};

crate::denial_report::world_denial_report!(WorldDurableMediumDenial, "durable_medium", {
    Self::NameAllocation => (
        "name_allocation",
        "Durable World name backing could not be allocated.",
        (Exhausted, Final)
    ),
    Self::OccurrenceReopenRequired => (
        "occurrence_reopen_required",
        "Reopen the Home to reconcile the durable World occurrence.",
        (Indeterminate, Escalate)
    ),
    Self::Allocation(cause) => (
        "allocation",
        "Durable World backing could not be allocated.",
        (with crate::denial_report::allocation_posture(cause)); cause
    ),
    Self::Backing(cause) => (
        "backing",
        "The durable World request array was refused.",
        (with crate::denial_report::array_posture(cause)); crate::denial_report::array_source(cause)
    ),
    Self::Ordered(cause) => (
        "ordered",
        "The durable World ordered backing update was refused.",
        (with crate::denial_report::ordered_posture(cause)); crate::denial_report::ordered_source(cause)?
    ),
    Self::Request(cause) => ("request", "The execution request stopped durable World work.", (from cause)),
    Self::Frame(cause) => ("frame", "Durable World frame validation failed.", (from cause)),
    Self::NativeDescription(cause) => (
        "native_description",
        "Relational refused the recorded component description.",
        (via crate::denial_report::recorded_component(cause))
    ),
    Self::Unavailable => (
        "unavailable",
        "The required durable World medium data is unavailable.",
        (Unavailable, Final)
    ),
    Self::PublicationBusy => (
        "publication_busy",
        "A durable World publication is in progress.",
        (Conflict, Retry(AfterBackoff))
    ),
    Self::PublicationUnresolved => (
        "publication_unresolved",
        "Reopen the Home to resolve the submitted World publication.",
        (Indeterminate, Escalate)
    ),
    Self::StaleCheckpoint => (
        "stale_checkpoint",
        "The durable World checkpoint selection is stale.",
        (Conflict, Retry(WithFreshAuthority))
    ),
    Self::CheckpointSelectionRequired => (
        "checkpoint_selection_required",
        "Reclamation requires an admitted World checkpoint selection.",
        (InvalidInput, CorrectInput)
    ),
    Self::CheckpointOriginRetention => (
        "checkpoint_origin_retention",
        "The World checkpoint origin is still retained.",
        (Conflict, Retry(AfterBackoff))
    ),
    Self::Storage(_) => (
        "storage",
        "The storage owner refused durable World work.",
        (ExternalEffect, Escalate)
    ),
});
