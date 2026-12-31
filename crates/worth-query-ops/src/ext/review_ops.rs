//! Operator extensions on [`Committed`], [`QueryPage`], and [`ConflictReview`].

use worth_id::CommitId;
use worth_query_decl::WorthProgram;
use worth_query_host::{
    ApprovalReadiness, Committed, Conflict, ConflictReview, Error, PreviewSnapshot, QueryPage,
};
use worth_query_runtime::{
    QueryPlan, RuntimeCommitted, RuntimeConflictReviewOps, RuntimeQueryPage, RuntimeReadiness,
};
use worth_relational::DerivedReport;

/// Operator commit metadata inspection on [`Committed`].
// v2-guard: law-trait
pub trait OpsCommittedExt {
    fn lsn(&self) -> u64;
    fn attempts(&self) -> u8;
    fn derived(&self) -> DerivedReport;
}

impl OpsCommittedExt for Committed {
    fn lsn(&self) -> u64 {
        self.runtime_lsn()
    }

    fn attempts(&self) -> u8 {
        self.runtime_attempts()
    }

    fn derived(&self) -> DerivedReport {
        self.runtime_derived()
    }
}

/// Operator query-plan inspection on [`QueryPage`].
// v2-guard: law-trait
pub trait OpsQueryPageExt {
    fn plan(&self) -> QueryPlan;
}

impl<E> OpsQueryPageExt for QueryPage<E> {
    fn plan(&self) -> QueryPlan {
        self.runtime_plan()
    }
}

/// Operator merge/revert inspection and choice-carrying extensions on [`ConflictReview`].
// v2-guard: law-trait
pub trait OpsConflictReviewExt<P: WorthProgram>: Sized {
    fn fast_forward(&self) -> bool;
    fn up_to_date(&self) -> bool;
    fn clone_merge(&self) -> Result<Self, Error>;
    fn carry_merge(&mut self, earlier: &Self) -> Result<Vec<Conflict>, Error>;
    fn revert_commits(&self) -> Result<(CommitId, CommitId, CommitId), Error>;
    fn inspect_revert_sides<R>(
        &self,
        read: impl FnOnce(
            &PreviewSnapshot<'_, P>,
            &PreviewSnapshot<'_, P>,
            &PreviewSnapshot<'_, P>,
        ) -> Result<R, Error>,
    ) -> Result<R, Error>;
}

impl<P: WorthProgram> OpsConflictReviewExt<P> for ConflictReview<P> {
    fn fast_forward(&self) -> bool {
        self.runtime_fast_forward()
    }

    fn up_to_date(&self) -> bool {
        self.runtime_up_to_date()
    }

    fn clone_merge(&self) -> Result<Self, Error> {
        self.runtime_clone_merge()
    }

    fn carry_merge(&mut self, earlier: &Self) -> Result<Vec<Conflict>, Error> {
        self.runtime_carry_merge(earlier)
    }

    fn revert_commits(&self) -> Result<(CommitId, CommitId, CommitId), Error> {
        self.runtime_revert_commits()
    }

    fn inspect_revert_sides<R>(
        &self,
        read: impl FnOnce(
            &PreviewSnapshot<'_, P>,
            &PreviewSnapshot<'_, P>,
            &PreviewSnapshot<'_, P>,
        ) -> Result<R, Error>,
    ) -> Result<R, Error> {
        self.runtime_inspect_revert_sides(read)
    }
}

/// Operator detailed gate and approval-progress inspection on [`ApprovalReadiness`].
// v2-guard: law-trait
pub trait OpsReadinessExt {
    fn details(&self) -> &worth_home::ApprovalReadiness;
}

impl OpsReadinessExt for ApprovalReadiness {
    fn details(&self) -> &worth_home::ApprovalReadiness {
        self.runtime_readiness_raw()
    }
}
