//! Sparse selection of commits that merged or applied another commit's change.
use worth_execution::{ExecutionArray, ExecutionRequest, ExecutionRequestArrayBuilder};

use super::mainline::entry;
use super::support::{lock_state, validate_owner};
use super::{
    CompositeHistoryCatalog, CompositeHistoryCatalogDenial, CompositeHistoryCatalogState,
    CompositeMergeBaseDenial as Denial,
};
use crate::history::PatchDirection;
use crate::identity::CompositeCommitIdentity;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RetainedProvenanceKind {
    Merge,
    Patch(PatchDirection),
}

/// Descriptive history fact from the admitted World parentage.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetainedCommitProvenance {
    pub revision: u64,
    pub commit: CompositeCommitIdentity,
    pub origin: CompositeCommitIdentity,
    pub kind: RetainedProvenanceKind,
}

impl CompositeHistoryCatalog {
    /// Newest first. Cost is proportional to the returned provenance rows,
    /// independent of the number of ordinary commits between them.
    pub(crate) fn provenance_since(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        head: &CompositeCommitIdentity,
        revision: u64,
        after: u64,
    ) -> Result<ExecutionArray<RetainedCommitProvenance>, Denial> {
        let state = lock_state(&self.state);
        validate_owner(&state, head.owner_identity())?;
        // An unacknowledged retirement fences history. A durable splice only
        // removes ordinary rows and preserves the sparse chain.
        if !state.retiring.is_empty() {
            return Err(Denial::HistoryUnavailable);
        }
        let history = Provenance {
            state: &state,
            head: head.ordinal(),
            revision,
            after,
        };
        let rows = history.visit(execution, |_| Ok(()))?;
        let mut result =
            ExecutionRequestArrayBuilder::allocate(*execution, rows).map_err(backing_denial)?;
        history.visit(execution, |row| result.push(row).map_err(backing_denial))?;
        result.seal().map_err(backing_denial)
    }
}

struct Provenance<'a> {
    state: &'a CompositeHistoryCatalogState,
    head: u64,
    revision: u64,
    after: u64,
}

impl Provenance<'_> {
    fn visit(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        mut row: impl FnMut(RetainedCommitProvenance) -> Result<(), Denial>,
    ) -> Result<usize, Denial> {
        let mut commit = entry(self.state, self.head).ok_or(Denial::HistoryUnavailable)?;
        let mut revision = self.revision;
        let mut rows = 0;
        while revision > self.after {
            execution
                .consult()
                .map_err(CompositeHistoryCatalogDenial::InspectionRequest)?;
            let current = commit.commit();
            let evidence = if let Some(source) = current.parent().merged_source() {
                Some((*source, RetainedProvenanceKind::Merge))
            } else {
                current
                    .patch()
                    .map(|patch| (patch.commit, RetainedProvenanceKind::Patch(patch.direction)))
            };
            if let Some((origin, kind)) = evidence {
                row(RetainedCommitProvenance {
                    revision,
                    commit: *commit.identity(),
                    origin,
                    kind,
                })?;
                rows += 1;
            }
            let Some(previous) = commit.mainline.previous_provenance else {
                break;
            };
            revision = revision.saturating_sub(commit.mainline.depth - previous.depth);
            if revision <= self.after {
                break;
            }
            commit = entry(self.state, previous.ordinal).ok_or(Denial::HistoryUnavailable)?;
        }
        Ok(rows)
    }
}

fn backing_denial(cause: worth_execution::ExecutionRequestArrayDenial) -> Denial {
    use worth_execution::ExecutionRequestArrayDenial::{Allocation, Request};
    match cause {
        Request(cause) => CompositeHistoryCatalogDenial::InspectionRequest(cause),
        Allocation(_) => CompositeHistoryCatalogDenial::InspectionBackingUnavailable,
    }
    .into()
}
