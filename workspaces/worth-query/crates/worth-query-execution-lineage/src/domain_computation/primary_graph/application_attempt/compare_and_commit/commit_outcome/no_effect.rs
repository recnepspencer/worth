//! An application commit that wrote nothing, and the owner's reason for it.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryApplicationNoEffectCause {
    StaleIncarnation,
    DurableOpenRequired,
    ExecutionRequest(worth_execution::WorkCeilingDenial),
    OwnerDeniedBeforeEffect,
    /// The durable medium proved it did not take the commit. The report's
    /// cause chain carries the medium's own evidence.
    DurablePublicationRefused(worth_relational::facade::durability::RelationalDurableMediumStop),
    /// The current control input failed its pre-effect condition; the write
    /// target did not become stale merely because this input changed.
    CurrentReadDependency(worth_runtime_world::facade::CurrentProductReadDependencyDenial),
    CorrespondenceRebindRequired,
    CorrespondenceAdmissionDenied(
        worth_runtime_bridge::facade::RuntimeWorldCorrespondenceAdmissionDenial,
    ),
    ReferenceGenerationExhausted,
    CapacityExhausted,
    OwnerUnavailable,
    RelationalDeferred(worth_relational::facade::mvcc::RelationalPublicationDeferred),
    /// The branch's protection refused the publication.
    BranchProtection(worth_runtime_world::facade::BranchProtectionDenial),
    /// The commit to merge was refused.
    MergeParents(worth_runtime_world_history_dag::facade::MergeParentsDenial),
    PreEffectFailure,
    DryRun,
}

pub struct WorthQueryApplicationNoEffect(NoEffectEvidence);

enum NoEffectEvidence {
    World {
        terminal: worth_runtime_world::facade::NoEffectCompositePublication,
        cause: WorthQueryApplicationNoEffectCause,
    },
    DryRun(worth_relational::facade::mvcc::DiscardedRelationalCommitCandidate),
}

impl std::fmt::Debug for WorthQueryApplicationNoEffect {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut report = formatter.debug_struct("WorthQueryApplicationNoEffect");
        report.field("cause", &self.cause());
        if let NoEffectEvidence::World { terminal, .. } = &self.0 {
            report.field("world_cause", &terminal.cause());
        }
        report.finish_non_exhaustive()
    }
}

impl WorthQueryApplicationNoEffect {
    pub fn from_world(
        terminal: worth_runtime_world::facade::NoEffectCompositePublication,
        cause: WorthQueryApplicationNoEffectCause,
    ) -> Self {
        Self(NoEffectEvidence::World { terminal, cause })
    }

    pub fn from_dry_run(
        discarded: worth_relational::facade::mvcc::DiscardedRelationalCommitCandidate,
    ) -> Self {
        Self(NoEffectEvidence::DryRun(discarded))
    }

    pub fn cause(&self) -> WorthQueryApplicationNoEffectCause {
        match &self.0 {
            NoEffectEvidence::World { cause, .. } => *cause,
            NoEffectEvidence::DryRun(_) => WorthQueryApplicationNoEffectCause::DryRun,
        }
    }

    pub fn into_dry_run(
        self,
    ) -> Result<worth_relational::facade::mvcc::DiscardedRelationalCommitCandidate, Self> {
        match self.0 {
            NoEffectEvidence::DryRun(discarded) => Ok(discarded),
            world @ NoEffectEvidence::World { .. } => Err(Self(world)),
        }
    }
}

worth_query_admission::query_denial_report!(
    WorthQueryApplicationNoEffect, "query.commit.no_effect", "The application commit wrote nothing.",
    match {
        Self(NoEffectEvidence::World { terminal, .. }) => (from terminal),
        Self(NoEffectEvidence::DryRun(_)) => (Conflict),
    }
);
