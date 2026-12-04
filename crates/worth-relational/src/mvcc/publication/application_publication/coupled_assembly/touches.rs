//! Append-time semantic touches and exclusive-write-set chain overlays for
//! coupled candidates (PR C §1.4–§1.5).
use worth_relational_publication::internal_port::mvcc::publication::application_publication::coupled_owners::RelationalAuthoredCoupledOwnersFieldsPort as _;
use super::{continuation, part, touch_projection, RelationalAuthoredCoupledCandidate};
use crate::identity::data::EntityId;
use crate::publication::data::CoupledProvenancePostponement as Reason;
use crate::transactions::data::outcomes::transaction_commit_error::TransactionCommitError;
use worth_execution::ExecutionRequest;

pub use touch_projection::{
    RelationalCoupledAppendTouches, RelationalCoupledChainOverlay,
    RelationalCoupledOverlayEndpoints, RelationalCoupledOverlayRelation,
};

impl RelationalAuthoredCoupledCandidate<'_> {
    /// The same exact touch graph publication would seal for the currently
    /// applied candidate. Before an append, this describes the authored prefix.
    pub fn applied_descriptive_touches(
        &self,
        execution: &ExecutionRequest<'_, '_>,
    ) -> Result<crate::history::data::RelationalDescriptiveTouchGraph, TransactionCommitError> {
        let selected =
            crate::branch::root_selection::SelectedRelationalBranchState::from_admitted_basis(
                self.binding.owners.before(),
            );
        let effect = &self.mutation.outcome.effect;
        worth_relational_publication::internal_port::authority::commit::pipeline::artifact_execution::descriptive_touches::prepare(
            self.runtime.commit_work_budget.as_ref(),
            &self.runtime.index_definitions.capture_catalog(),
            &selected,
            &self.mutation.state,
            &effect.publication.canonical_deltas,
            &effect.adjacency.deltas,
            execution,
        )
    }

    /// Certified touches of producer part `index`'s latest applied round.
    pub fn part_append_touches(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        index: usize,
    ) -> Result<RelationalCoupledAppendTouches, TransactionCommitError> {
        let Some(part) = self.parts.get(index) else {
            return Err(part::reject(
                crate::publication::data::AuthoredRetirementRefusal::MissingCoupledOwner,
                self.authored_source(),
            ));
        };
        // A successor round also reports what superseding its predecessor
        // changed: that round's exact touches and their kind inverses (H-Q).
        touch_projection::append_touches(
            execution,
            &self.mutation.state,
            part.commands.plan(),
            &part.records,
            &part.chain.last_superseded,
        )
    }

    /// Certified touches of later authored stage `stage` (0-based after prefix).
    pub fn authored_stage_append_touches(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        stage: usize,
    ) -> Result<RelationalCoupledAppendTouches, TransactionCommitError> {
        let Some(part) = self.stages.get(stage) else {
            return Err(part::reject(
                crate::publication::data::AuthoredRetirementRefusal::UnadmittedAuthoredStage,
                self.authored_source(),
            ));
        };
        touch_projection::append_touches(
            execution,
            &self.mutation.state,
            part.commands.plan(),
            &part.records,
            &[],
        )
    }

    /// Verify non-intervention on chain `index`'s touched set and return its
    /// exact applied pin with that chain's writes retracted. The live assembly
    /// is left in place. Stops with `#119 IntervenedOutput`
    /// if a later live member changed a record the chain touched.
    pub fn pin_chain(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        index: usize,
    ) -> Result<
        super::RelationalPinnedRead<super::RelationalAppliedCandidateReadIdentity>,
        TransactionCommitError,
    > {
        let Some(part) = self.parts.get(index) else {
            return Err(part::reject(
                crate::publication::data::AuthoredRetirementRefusal::MissingCoupledOwner,
                self.authored_source(),
            ));
        };
        touch_projection::pin_chain_overlay(
            execution,
            part,
            &self.indexes,
            super::succession::indexes::MemberId::Part(index),
            || self.pin_source(execution),
            || self.capture_chain_read(execution, index),
        )
    }

    /// The #119 `PriorEffectRead` stop for chain `index`'s next round: Query,
    /// which owns the round's read facts, found one of them outside the
    /// chain's own-output view intersecting a key an earlier round wrote.
    /// The refusal names `record` when the read had one, else the route source.
    pub fn prior_effect_read(
        &self,
        index: usize,
        record: Option<EntityId>,
    ) -> TransactionCommitError {
        let source = self
            .parts
            .get(index)
            .and_then(|part| part.publication.producing_meaning())
            .map_or_else(|| self.authored_source(), |meaning| meaning.source_scope);
        continuation::postponed(Reason::PriorEffectRead, record.unwrap_or(source))
    }
}
