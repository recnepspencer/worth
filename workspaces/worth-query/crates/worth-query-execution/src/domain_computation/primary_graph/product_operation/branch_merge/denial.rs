//! Why a merge was refused before it decided anything.
use super::policies::WorthQueryCustomPolicyIdentity;
use crate::domain_computation::primary_graph::home_branch_catalog::WorthQueryBranchCatalogDenial;
use crate::domain_computation::primary_graph::WorthQueryAdvancementDenial;
use worth_execution::report::{Disposition, RetryHint};
use worth_relational::facade::transactions::RelationalExecutionDenialCause;
use worth_runtime_world::facade::{
    CompositeMergeBaseDenial, NoEffectCause, ProductBranchMergeDenial, RuntimeWorldServiceDenial,
};

#[derive(Debug)]
pub enum WorthQueryBranchMergeDenial {
    /// The schema declares persistent names, whose lineage does not merge yet.
    NamingMergeNotYetAdmitted,
    /// A commit of either side published output a producer derived. Derived
    /// output is recomputed, never merged.
    DerivedOutputMergeNotYetAdmitted,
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

impl From<RelationalExecutionDenialCause> for WorthQueryBranchMergeDenial {
    fn from(cause: RelationalExecutionDenialCause) -> Self {
        Self::Read(cause)
    }
}

impl From<WorthQueryBranchCatalogDenial> for WorthQueryBranchMergeDenial {
    fn from(cause: WorthQueryBranchCatalogDenial) -> Self {
        Self::Catalog(cause)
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
        | Self::SetRemovalForbidden { .. }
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
        Self::Moved => (Conflict, Disposition::Retry(RetryHint::AfterBasisAdvance)),
        Self::Protected(cause) => (from cause),
        Self::Read(_) | Self::RecordUnreadable => (Unavailable),
        Self::NoEffect(_) => (Conflict, Disposition::Retry(RetryHint::AfterBasisAdvance)),
        Self::Unsettled => (Indeterminate, Disposition::Escalate),
        Self::Advancement(cause) => (from cause),
    }
);
