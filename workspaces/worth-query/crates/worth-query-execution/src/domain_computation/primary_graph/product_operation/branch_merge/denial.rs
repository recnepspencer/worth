//! Why a merge was refused before it decided anything.
use super::conflict::WorthQueryMergedEntity;
use super::policies::WorthQueryCustomPolicyIdentity;
use crate::domain_computation::primary_graph::home_branch_catalog::WorthQueryBranchCatalogDenial;
use crate::domain_computation::primary_graph::workflow::merge::WorkflowMergeDenial;
use crate::domain_computation::primary_graph::WorthQueryAdvancementDenial;
use worth_execution::report::{Disposition, RetryHint};
use worth_relational::facade::transactions::RelationalExecutionDenialCause;
use worth_runtime_world::facade::{
    CompositeMergeBaseDenial, DirectedPatchDenial, NoEffectCause, ProductBranchMergeDenial,
    RuntimeWorldReferenceDenial, RuntimeWorldServiceDenial,
};

#[derive(Debug)]
pub enum WorthQueryBranchMergeDenial {
    /// The schema declares persistent names, whose lineage does not merge yet.
    NamingMergeNotYetAdmitted,
    /// A commit of either side derived records of the application. Derived output
    /// is recomputed, never merged.
    DerivedOutputMergeNotYetAdmitted,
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
    /// The two branches run different programs.
    ProgramMismatch,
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
    RecordUnreadable,
    /// The installed schema cannot hold the merged records.
    NotAdmissible,
    /// The publication had no effect.
    NoEffect(NoEffectCause),
    /// The publication began and its end is not known. Reopen the Home to
    /// settle it.
    Unsettled,
    Advancement(WorthQueryAdvancementDenial),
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
        Self::NamingMergeNotYetAdmitted
        | Self::DerivedOutputMergeNotYetAdmitted
        | Self::ProgramMismatch
        | Self::WorkflowHistoryCannotRewind { .. }
        | Self::SetRemovalForbidden { .. }
        | Self::RevertDisallowedByPolicy { .. }
        | Self::EmptyPatch
        | Self::RootCommit
        | Self::ParentNotNamed
        | Self::NoSuchParent { .. }
        | Self::ScopeNotInstalled { .. }
        | Self::CounterOverflow { .. }
        | Self::NotAdmissible => (InvalidInput),
        Self::PolicyColumnNotInstalled { .. }
        | Self::PolicyRelationNotInstalled { .. }
        | Self::CounterColumnNotInteger { .. }
        | Self::PolicyDeclaredTwice { .. }
        | Self::AsymmetricComparator { .. } => (InvalidInput),
        Self::HistoryUnavailable | Self::EmptyIntersection => (NotFound),
        Self::WalkBudgetExhausted => (Exhausted),
        Self::Ancestry(cause) => (from cause),
        Self::Merge(cause) => (from cause),
        Self::Catalog(cause) => (from cause),
        Self::PatchNotApplied => (NotFound),
        Self::AlreadyCompensated | Self::PartlyCompensated => (Conflict),
        Self::DisclosureInsufficient => (Authorization),
        Self::WorkflowOperationUnsettled { .. } | Self::WorkflowApprovalUnperformed { .. } => (Conflict),
        // The layout lowers every kind it is asked of, so this is the platform's fault.
        Self::RecordKindUnowned { .. } => (Defect),
        Self::Moved => (Conflict, Disposition::Retry(RetryHint::AfterBasisAdvance)),
        Self::Protected(cause) => (from cause),
        Self::Read(_) | Self::RecordUnreadable => (Unavailable),
        Self::NoEffect(_) => (Conflict, Disposition::Retry(RetryHint::AfterBasisAdvance)),
        Self::Unsettled => (Indeterminate, Disposition::Escalate),
        Self::Advancement(cause) => (from cause),
    }
);
