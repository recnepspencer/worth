//! Why a merge was refused before it decided anything.
use super::conflict::WorthQueryMergedEntity;
use super::policies::WorthQueryCustomPolicyIdentity;
use crate::domain_computation::primary_graph::home_branch_catalog::WorthQueryBranchCatalogDenial;
use crate::domain_computation::primary_graph::workflow::merge::WorkflowMergeDenial;
use worth_execution::report::{Disposition, RetryHint};
use worth_query_execution_contracts::facade::WorthQueryAdvancementDenial;
use worth_relational::facade::transactions::RelationalExecutionDenialCause;
use worth_runtime_world::facade::{
    CompositeMergeBaseDenial, DirectedPatchDenial, NoEffectCause, ProductBranchMergeDenial,
    RuntimeWorldReferenceDenial, RuntimeWorldServiceDenial,
};

#[derive(Debug)]
pub enum WorthQueryBranchMergeDenial {
    /// The resolution would leave an owned child without its selected parent.
    OwnedParentMissing,
    /// The required canonical naming history could not be read.
    NamingHistoryUnavailable,
    /// The naming index will reach this basis once its publication settles.
    SettlementInFlight {
        basis: worth_relational::facade::history::CommitId,
    },
    /// A commit of either side derived records of the application beside what its
    /// author wrote. Derived output is recomputed, never merged.
    DerivedOutputMergeNotYetAdmitted,
    /// A commit of either side derived output of a family with a producer that does
    /// not declare fresh evaluation, so deriving it again may give something else.
    DerivedOutputDependsOnHistory {
        family: String,
    },
    /// A record either side's producers derived was also written by an author.
    DerivedOutputAuthored,
    /// A commit of either side touched a kind of record no part of the platform
    /// says it owns, so nothing decides how it merges.
    RecordKindUnowned {
        kind: u32,
    },
    /// The source holds a workflow instance whose operation is still with its
    /// owner. It settles on the source, and the instance can be merged after.
    WorkflowOperationUnsettled {
        workflow: String,
        subject: Option<WorthQueryMergedEntity>,
    },
    /// The source holds a workflow instance with an approval whose operation has not
    /// run. An approval opens its operation only where it was given, so the
    /// operation is run there, or the instance is cancelled, before it is merged.
    WorkflowApprovalUnperformed {
        workflow: String,
        subject: Option<WorthQueryMergedEntity>,
    },
    /// The change would take back what a workflow recorded, which is immutable.
    WorkflowHistoryCannotRewind {
        workflow: String,
        /// Absent where the change is of the workflow's definitions.
        subject: Option<WorthQueryMergedEntity>,
    },
    /// The change would transfer or rewind branch-local emergency authority.
    EmergencyElevationCannotPersist,
    /// The two branches run different programs, or different revisions of one.
    /// The source adopts the target's program before it is merged.
    ProgramVersionMismatch,
    /// A participating branch still owns Query work that must settle there.
    ObligationUnsettled,
    /// The source has an inbound-capable dispatch still awaiting its completion.
    /// It settles on the source, and the branch can be merged after.
    ExternalDispatchUnsettled,
    AftermathUnsettled,
    AftermathCustodyUnavailable,
    AftermathCannotRewind,
    WorkspaceGestureUnsettled,
    WorkspaceGestureCustodyUnavailable,
    /// The commit to revert sent an external effect, which no commit takes back.
    /// A forward compensating action answers it.
    ExternalEffectCannotRewind,
    /// A policy names a column the installed schema does not have.
    PolicyColumnNotInstalled {
        entity: String,
        field: String,
    },
    PolicyRelationNotInstalled {
        relation: String,
    },
    CounterColumnNotInteger {
        entity: String,
        field: String,
    },
    PolicyDeclaredTwice {
        /// The record that has the column. Absent of a relation.
        entity: Option<String>,
        name: String,
    },
    /// A comparator declared symmetric answered differently with the sides
    /// exchanged.
    AsymmetricComparator {
        policy: WorthQueryCustomPolicyIdentity,
    },
    /// One side removed a member of a set that only grows.
    SetRemovalForbidden {
        relation: String,
    },
    /// A revert would give back an add to a set that only grows.
    RevertDisallowedByPolicy {
        relation: String,
    },
    /// The branch does not hold the change to revert.
    PatchNotApplied,
    /// The branch holds the change to revert, and has reverted it already.
    AlreadyCompensated,
    /// The branch has undone part of the change, so it can be neither applied nor
    /// reverted whole.
    PartlyCompensated,
    /// The commit to revert changed nothing.
    EmptyPatch,
    /// The commit has no parent, so it changed nothing.
    RootCommit,
    /// The commit is a merge, and neither of its parents was named.
    ParentNotNamed,
    /// The commit has no parent of this index.
    NoSuchParent {
        index: u8,
    },
    /// The source's history cannot be carried to another Home.
    ReviewSourceNotPortable(super::WorthQueryUnportableSource),
    /// This Home does not retain the exact history the archive stands on.
    ReviewArchiveFrontierMissing,
    /// This Home holds a commit of the archive already, under its own name.
    ReviewArchiveHeld,
    /// The archive's review or commits are not what their authoring Home sealed.
    ReviewArchiveForged,
    /// A commit of the archive breaks a rule of this Home.
    ReviewArchiveViolatesRule,
    /// What was asked for is more than the principal may be shown. Nothing was
    /// read to decide it.
    DisclosureInsufficient,
    /// A disclosure scope names what the installed schema does not have.
    ScopeNotInstalled {
        name: String,
    },
    /// The exact merged counter lies outside its column's type.
    CounterOverflow {
        field: String,
    },
    /// The branches' common history, or a change since it, is no longer retained.
    HistoryUnavailable,
    WalkBudgetExhausted,
    /// The branches share no history.
    EmptyIntersection,
    Ancestry(RuntimeWorldServiceDenial<CompositeMergeBaseDenial>),
    Merge(ProductBranchMergeDenial),
    Catalog(WorthQueryBranchCatalogDenial),
    /// The target moved while the merge was prepared.
    Moved,
    Protected(worth_runtime_world::facade::BranchProtectionDenial),
    /// A record the merge reads could not be read.
    Read(RelationalExecutionDenialCause),
    Content(worth_relational::facade::content::RelationalContentDenial),
    RecordUnreadable,
    TrustedTime(crate::domain_computation::runtime_time::WorthQueryRuntimeTimeDenial),
    /// The installed schema cannot hold the merged records.
    NotAdmissible,
    /// Live managed publication custody could not be reserved.
    ManagedPublicationUnavailable(&'static str),
    /// The publication had no effect.
    NoEffect(NoEffectCause),
    /// The publication began and its end is not known. Reopen the Home to
    /// settle it.
    Unsettled,
    Advancement(WorthQueryAdvancementDenial),
}

impl From<worth_query_execution_contracts::facade::WorthQueryLiveAdmissionDenial>
    for WorthQueryBranchMergeDenial
{
    fn from(cause: worth_query_execution_contracts::facade::WorthQueryLiveAdmissionDenial) -> Self {
        use worth_query_execution_contracts::facade::WorthQueryLiveAdmissionDenial;
        match cause {
            WorthQueryLiveAdmissionDenial::Execution(cause) => Self::Read(cause),
            WorthQueryLiveAdmissionDenial::Unavailable(detail) => {
                Self::ManagedPublicationUnavailable(detail)
            }
        }
    }
}

impl From<RuntimeWorldServiceDenial<CompositeMergeBaseDenial>> for WorthQueryBranchMergeDenial {
    fn from(cause: RuntimeWorldServiceDenial<CompositeMergeBaseDenial>) -> Self {
        use CompositeMergeBaseDenial as Base;
        match cause {
            RuntimeWorldServiceDenial::Denied(Base::HistoryUnavailable) => Self::HistoryUnavailable,
            RuntimeWorldServiceDenial::Denied(Base::WalkBudgetExhausted) => {
                Self::WalkBudgetExhausted
            }
            RuntimeWorldServiceDenial::Denied(Base::EmptyIntersection) => Self::EmptyIntersection,
            cause => Self::Ancestry(cause),
        }
    }
}

impl From<RuntimeWorldServiceDenial<DirectedPatchDenial>> for WorthQueryBranchMergeDenial {
    fn from(cause: RuntimeWorldServiceDenial<DirectedPatchDenial>) -> Self {
        use DirectedPatchDenial as Patch;
        match cause {
            RuntimeWorldServiceDenial::Denied(Patch::RootCommit) => Self::RootCommit,
            RuntimeWorldServiceDenial::Denied(Patch::ParentNotNamed) => Self::ParentNotNamed,
            RuntimeWorldServiceDenial::Denied(Patch::NoSuchParent { index }) => {
                Self::NoSuchParent { index }
            }
            RuntimeWorldServiceDenial::Denied(Patch::Ancestry(cause)) => {
                RuntimeWorldServiceDenial::Denied(cause).into()
            }
            RuntimeWorldServiceDenial::OwnerUnavailable(cause) => {
                Self::Ancestry(RuntimeWorldServiceDenial::OwnerUnavailable(cause))
            }
        }
    }
}

impl From<WorkflowMergeDenial> for WorthQueryBranchMergeDenial {
    fn from(cause: WorkflowMergeDenial) -> Self {
        match cause {
            WorkflowMergeDenial::HistoryUnavailable => Self::HistoryUnavailable,
            WorkflowMergeDenial::RecordUnreadable => Self::RecordUnreadable,
        }
    }
}

impl From<RelationalExecutionDenialCause> for WorthQueryBranchMergeDenial {
    fn from(cause: RelationalExecutionDenialCause) -> Self {
        Self::Read(cause)
    }
}

impl From<WorthQueryBranchCatalogDenial> for WorthQueryBranchMergeDenial {
    fn from(cause: WorthQueryBranchCatalogDenial) -> Self {
        match cause {
            WorthQueryBranchCatalogDenial::Reference(RuntimeWorldReferenceDenial::Protection(
                denial,
            )) => Self::Protected(denial),
            cause => Self::Catalog(cause),
        }
    }
}

impl From<WorthQueryAdvancementDenial> for WorthQueryBranchMergeDenial {
    fn from(cause: WorthQueryAdvancementDenial) -> Self {
        Self::Advancement(cause)
    }
}

impl From<NoEffectCause> for WorthQueryBranchMergeDenial {
    fn from(cause: NoEffectCause) -> Self {
        match cause {
            NoEffectCause::BranchProtection(denial) => Self::Protected(denial),
            NoEffectCause::StaleExpectedProductHead => Self::Moved,
            cause => Self::NoEffect(cause),
        }
    }
}

worth_query_admission::query_denial_report!(
    WorthQueryBranchMergeDenial, "query.execution.branch_merge", "The merge was refused.",
    match {
        Self::OwnedParentMissing => (code "query.merge.owned_parent_missing", Conflict),
        Self::NamingHistoryUnavailable => (code "query.execution.branch_merge.naming_history_unavailable", InvalidInput),
        Self::SettlementInFlight { .. } => (code "query.execution.branch_merge.settlement_in_flight", Unavailable, Disposition::Retry(RetryHint::AfterBackoff)),
        Self::DerivedOutputMergeNotYetAdmitted => (code "query.execution.branch_merge.derived_output_merge_not_yet_admitted", InvalidInput),
        Self::DerivedOutputDependsOnHistory { .. } => (code "query.execution.branch_merge.derived_output_depends_on_history", InvalidInput),
        Self::DerivedOutputAuthored => (code "query.execution.branch_merge.derived_output_authored", Conflict),
        Self::RecordKindUnowned { .. } => (code "query.execution.branch_merge.record_kind_unowned", Defect),
        Self::WorkflowOperationUnsettled { .. } => (code "query.execution.branch_merge.workflow_operation_unsettled", Conflict),
        Self::WorkflowApprovalUnperformed { .. } => (code "query.execution.branch_merge.workflow_approval_unperformed", Conflict),
        Self::WorkflowHistoryCannotRewind { .. } => (code "query.execution.branch_merge.workflow_history_cannot_rewind", InvalidInput),
        Self::EmergencyElevationCannotPersist => (code "query.execution.branch_merge.emergency_elevation_cannot_persist", Authorization),
        Self::ObligationUnsettled => (code "query.execution.branch_merge.obligation_unsettled", Conflict),
        Self::ProgramVersionMismatch => (code "query.execution.branch_merge.program_version_mismatch", InvalidInput),
        Self::AftermathUnsettled => (code "query.execution.branch_merge.aftermath_unsettled", Conflict),
        Self::AftermathCustodyUnavailable => (code "query.execution.branch_merge.aftermath_custody_unavailable", Conflict),
        Self::AftermathCannotRewind => (code "query.execution.branch_merge.aftermath_cannot_rewind", InvalidInput),
        Self::WorkspaceGestureUnsettled => (code "query.execution.branch_merge.workspace_gesture_unsettled", Conflict),
        Self::WorkspaceGestureCustodyUnavailable => (code "query.execution.branch_merge.workspace_gesture_custody_unavailable", Conflict),
        Self::ExternalDispatchUnsettled => (code "query.execution.branch_merge.external_dispatch_unsettled", Conflict),
        Self::ExternalEffectCannotRewind => (code "query.execution.branch_merge.external_effect_cannot_rewind", InvalidInput),
        Self::PolicyColumnNotInstalled { .. } => (code "query.execution.branch_merge.policy_column_not_installed", InvalidInput),
        Self::PolicyRelationNotInstalled { .. } => (code "query.execution.branch_merge.policy_relation_not_installed", InvalidInput),
        Self::CounterColumnNotInteger { .. } => (code "query.execution.branch_merge.counter_column_not_integer", InvalidInput),
        Self::PolicyDeclaredTwice { .. } => (code "query.execution.branch_merge.policy_declared_twice", InvalidInput),
        Self::AsymmetricComparator { .. } => (code "query.execution.branch_merge.asymmetric_comparator", InvalidInput),
        Self::SetRemovalForbidden { .. } => (code "query.execution.branch_merge.set_removal_forbidden", InvalidInput),
        Self::RevertDisallowedByPolicy { .. } => (code "query.execution.branch_merge.revert_disallowed_by_policy", InvalidInput),
        Self::PatchNotApplied => (code "query.execution.branch_merge.patch_not_applied", NotFound),
        Self::AlreadyCompensated => (code "query.execution.branch_merge.already_compensated", Conflict),
        Self::PartlyCompensated => (code "query.execution.branch_merge.partly_compensated", Conflict),
        Self::EmptyPatch => (code "query.execution.branch_merge.empty_patch", InvalidInput),
        Self::RootCommit => (code "query.execution.branch_merge.root_commit", InvalidInput),
        Self::ParentNotNamed => (code "query.execution.branch_merge.parent_not_named", InvalidInput),
        Self::NoSuchParent { .. } => (code "query.execution.branch_merge.no_such_parent", InvalidInput),
        Self::ReviewSourceNotPortable(_) => (code "query.execution.branch_merge.review_source_not_portable", InvalidInput),
        Self::ReviewArchiveFrontierMissing => (code "query.execution.branch_merge.review_archive_frontier_missing", NotFound),
        Self::ReviewArchiveHeld => (code "query.execution.branch_merge.review_archive_held", Conflict),
        Self::ReviewArchiveForged => (code "query.execution.branch_merge.review_archive_forged", InvalidInput),
        Self::ReviewArchiveViolatesRule => (code "query.execution.branch_merge.review_archive_violates_rule", InvalidInput),
        Self::DisclosureInsufficient => (code "query.execution.branch_merge.disclosure_insufficient", Authorization),
        Self::ScopeNotInstalled { .. } => (code "query.execution.branch_merge.scope_not_installed", InvalidInput),
        Self::CounterOverflow { .. } => (code "query.execution.branch_merge.counter_overflow", InvalidInput),
        Self::HistoryUnavailable => (code "query.execution.branch_merge.history_unavailable", NotFound),
        Self::WalkBudgetExhausted => (code "query.execution.branch_merge.walk_budget_exhausted", Exhausted),
        Self::EmptyIntersection => (code "query.execution.branch_merge.empty_intersection", NotFound),
        Self::Ancestry(cause) => (from cause),
        Self::Merge(cause) => (from cause),
        Self::Catalog(cause) => (from cause),
        Self::Moved => (code "query.execution.branch_merge.moved", Conflict, Disposition::Retry(RetryHint::AfterBasisAdvance)),
        // Each protection rule keeps its own code, which an audit records.
        Self::Protected(cause) => (forward cause),
        Self::TrustedTime(cause) => (from cause),
        Self::Read(_) => (code "query.execution.branch_merge.read_unavailable", Unavailable),
        Self::Content(cause) => (from cause),
        Self::RecordUnreadable => (code "query.execution.branch_merge.record_unreadable", Unavailable),
        Self::ManagedPublicationUnavailable(_) => (code "query.execution.branch_merge.managed_publication_unavailable", Unavailable, Disposition::Retry(RetryHint::AfterBackoff)),
        Self::NotAdmissible => (code "query.execution.branch_merge.not_admissible", InvalidInput),
        Self::NoEffect(_) => (code "query.execution.branch_merge.no_effect", Conflict, Disposition::Retry(RetryHint::AfterBasisAdvance)),
        Self::Unsettled => (code "query.execution.branch_merge.unsettled", Indeterminate, Disposition::Escalate),
        Self::Advancement(cause) => (from cause),
    }
);
