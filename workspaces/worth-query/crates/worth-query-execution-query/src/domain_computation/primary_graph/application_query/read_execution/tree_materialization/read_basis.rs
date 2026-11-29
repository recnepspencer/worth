//! Projection transport preserves the distinction between committed index
//! generations and an actual applied, unpublished candidate.
use worth_execution::ExecutionRequest;
use worth_relational::facade::{
    runtime::{
        QueryPlanDenial, RelationalAppliedCandidateReadIdentity, RelationalPinnedRead,
        RelationalQueryPlan, RelationalQueryPlanResult, RelationalRelatedQueryPlan,
        RelationalRelatedQueryResult, VisibilityProjectionView,
    },
    snapshots::SnapshotHandle,
};

enum PinnedTreeRead<'a> {
    Committed(&'a RelationalPinnedRead),
    Applied(&'a RelationalPinnedRead<RelationalAppliedCandidateReadIdentity>),
}

pub struct ResultTreeRead<'a> {
    pub projection: VisibilityProjectionView,
    pin: PinnedTreeRead<'a>,
}

impl<'a> ResultTreeRead<'a> {
    pub fn committed(read: &'a RelationalPinnedRead, snapshot: &SnapshotHandle) -> Option<Self> {
        Some(Self {
            projection: read.project_snapshot(snapshot)?,
            pin: PinnedTreeRead::Committed(read),
        })
    }

    pub fn applied(read: &'a RelationalPinnedRead<RelationalAppliedCandidateReadIdentity>) -> Self {
        Self {
            projection: read.project_candidate(),
            pin: PinnedTreeRead::Applied(read),
        }
    }

    pub fn committed_ordering(&self) -> Option<&RelationalPinnedRead> {
        match self.pin {
            PinnedTreeRead::Committed(read) => Some(read),
            PinnedTreeRead::Applied(_) => None,
        }
    }

    pub fn execute_collection(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        plan: RelationalQueryPlan<'_>,
    ) -> Result<RelationalQueryPlanResult, QueryPlanDenial> {
        match self.pin {
            PinnedTreeRead::Committed(read) => read.execute_query_plan(plan, execution),
            PinnedTreeRead::Applied(read) => read.execute_query_plan(plan, execution),
        }
    }
    pub fn execute_related_collection(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        plan: RelationalRelatedQueryPlan<'_>,
    ) -> Result<RelationalRelatedQueryResult, QueryPlanDenial> {
        match self.pin {
            PinnedTreeRead::Committed(read) => read.execute_query_plan(plan, execution),
            PinnedTreeRead::Applied(read) => read.execute_query_plan(plan, execution),
        }
    }
}
