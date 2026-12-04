//! Keep original evidence indexes while their live publication custody retires.
use super::*;
use crate::domain_computation::primary_graph::provider::home_retirement_denial::WorthQueryAttemptHomeRetirementDenial as Denial;
use crate::domain_computation::primary_graph::WorthQueryOperationHomeRetirementProgress as Progress;
use worth_execution::ExecutionRequest;
use worth_query_execution_lineage::facade::ports::CommittedProductPublicationInternalPort as _;
use worth_relational::facade::runtime::RelationalRuntime;
impl WorthQueryCompletedCommitEvidenceStore {
    pub fn preflight_home_retirement(
        &mut self,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<(), Denial> {
        // Durable receipt resolution no longer retains caller history in this
        // derived index. Retire actual publication custody below.
        for evidence in self.by_commit.values_mut() {
            request.consult().map_err(Denial::Execution)?;
            evidence
                .publication_for_home_retirement()
                .preflight_home_retirement(request)?;
        }
        Ok(())
    }
    pub fn advance_home_retirement(
        &mut self,
        request: &ExecutionRequest<'_, '_>,
        native: &RelationalRuntime,
    ) -> Result<Progress, Denial> {
        use std::ops::Bound::{Excluded, Unbounded};
        request.consult().map_err(Denial::Execution)?;
        // Dispose one recovered selector per admitted step before Native closes.
        // Its weak source is not durable custody; the index rebuilds on reopen.
        if self.recovered_dispatch.pop_first().is_some()
            || self.pending_recovered_dispatch.pop_first().is_some()
        {
            return Ok(Progress::Advanced);
        }
        let next = match self.home_retired_through {
            Some(after) => self
                .by_commit
                .range_mut((Excluded(after), Unbounded))
                .next(),
            None => self.by_commit.iter_mut().next(),
        };
        let Some((commit, evidence)) = next else {
            return Ok(Progress::Complete);
        };
        if evidence
            .publication_for_home_retirement()
            .advance_home_retirement(request, native)?
            == Progress::Complete
        {
            self.home_retired_through = Some(*commit);
        }
        Ok(Progress::Advanced)
    }
}
