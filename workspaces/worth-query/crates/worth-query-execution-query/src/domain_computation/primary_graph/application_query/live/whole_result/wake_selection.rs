//! Publication-side custody of the acknowledged whole-result footprint.
use std::sync::{Arc, Mutex, PoisonError};

use worth_execution::ExecutionRequest;
use worth_query_execution_attempt::facade::primary_graph::live_delivery::WorthQueryLiveCommitBatchCell;
use worth_query_execution_lineage::facade::ports::CommittedProductPublicationInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductObservationLeaseInternalPort as _;
use worth_relational::facade::history::BranchId;
use worth_runtime_world::facade::ProductBranchReferenceGeneration;
use worth_signal::facade::{runtime::ObservationTrigger, ObservationPolicy};

use super::recipe::{FootprintStop, PublicationTouchKeys, WholeResultInvalidationRecipe};
use crate::domain_computation::primary_graph::source_facts::SourceFactsAllocation;

pub(super) struct WholeResultWakeSelection {
    branch: BranchId,
    state: Mutex<SelectionState>,
    _allocation: Arc<SourceFactsAllocation>,
}

#[derive(Default)]
struct SelectionState {
    keys: Option<Arc<PublicationTouchKeys>>,
    pending_through: Option<ProductBranchReferenceGeneration>,
}

impl WholeResultWakeSelection {
    pub(super) fn open(
        execution: &ExecutionRequest<'_, '_>,
        observation: ObservationPolicy,
        public_authority: bool,
        branch: &BranchId,
    ) -> Result<Option<Arc<Self>>, FootprintStop> {
        // Authorization with additional decisions must wake even when the
        // result footprint has no physical address for a policy dependency.
        if !public_authority || observation.trigger() == ObservationTrigger::Visited {
            return Ok(None);
        }
        let allocation =
            SourceFactsAllocation::open(execution).map_err(FootprintStop::Execution)?;
        allocation
            .claim_arc::<Self>(execution)
            .and_then(|()| allocation.claim_slice::<usize>(execution, 2))
            .map_err(FootprintStop::Execution)?;
        Ok(Some(Arc::new(Self {
            branch: branch.clone(),
            state: Mutex::new(SelectionState::default()),
            _allocation: allocation,
        })))
    }

    pub(super) fn publication_filter(
        self: &Arc<Self>,
    ) -> Box<dyn Fn(&WorthQueryLiveCommitBatchCell) -> bool + Send + Sync> {
        let selection = Arc::clone(self);
        Box::new(move |event| selection.selects(event))
    }

    pub(super) fn install(&self, footprint: &WholeResultInvalidationRecipe) {
        let previous = std::mem::replace(
            &mut self
                .state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .keys,
            footprint.publication_keys(),
        );
        drop(previous);
    }

    pub(super) fn acknowledge(&self, generation: ProductBranchReferenceGeneration) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if state
            .pending_through
            .is_some_and(|pending| pending <= generation)
        {
            state.pending_through = None;
        }
    }

    fn selects(&self, cell: &WorthQueryLiveCommitBatchCell) -> bool {
        let batch = cell.batch();
        let generation = batch.product().observation().reference_generation();
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        // After a possible invalidation, the next result can observe new
        // fields. Keep the ordered backlog until those publications have been
        // verified and acknowledged against the appropriate footprints.
        if state.pending_through.is_none()
            && let Some(keys) = &state.keys
            && let Some(commit) = batch
                .publication()
                .and_then(|publication| publication.original_movement())
                .and_then(|movement| movement.component_results().relational_commit_result())
            && commit.envelope().commit.branch_id == self.branch
            && !keys.may_touch(commit)
        {
            return false;
        }
        state.pending_through = state.pending_through.max(Some(generation));
        true
    }
}
