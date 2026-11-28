//! Issue the same retracted image a successor applies over, using the COW
//! working state without changing the live assembly or its identity ledger.
use super::super::*;
use worth_relational_mutation::internal_port::aggregate_identity::proposal::pin_read::RetractedAggregateRead;
use worth_relational_mutation::internal_port::authority::mutation::chain_retraction::{
    retract_chain_segment, RetractionBase,
};
use worth_relational_mutation::internal_port::authority::mutation::round_denial::MutationApplyDenial;
use worth_relational_publication::internal_port::visibility::materialization::read_records::reader::pinned_read::RelationalPinnedReadOwnerPort as _;

impl RelationalAuthoredCoupledCandidate<'_> {
    pub(in super::super) fn capture_chain_read(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        index: usize,
    ) -> Result<
        (
            RelationalPinnedRead<RelationalAppliedCandidateReadIdentity>,
            Option<RetractedAggregateRead>,
        ),
        TransactionCommitError,
    > {
        let chain = &self.parts[index].chain;
        let span = &chain.span;
        let effect = &self.mutation.outcome.effect;
        let records = &effect.publication.changed_records;
        let deltas = &effect.adjacency.deltas;
        self.charge(execution, records.len() + deltas.len())?;
        let mut state = self.mutation.state.clone();
        retract_chain_segment(
            execution,
            &mut state,
            &RetractionBase {
                image: chain.head_input.resident_basis().basis(),
                journal: &chain.head_journal,
            },
            &records[span.records.clone()],
            &deltas[span.adjacency.clone()],
            &self.retraction_neighbors(execution, index)?,
        )?;
        let records = without_span(records, &span.records);
        let deltas = without_span(deltas, &span.adjacency);
        let deletions = self
            .live_spans_except(Some(index))
            .iter()
            .any(|span| span.has_entity_deletions);
        let aggregate = crate::aggregate_identity::AggregateProposal::capture(
            &self.prepared.schema_authority,
            &self.prepared.selected_branch_state,
            self.identity,
            &records,
            &deltas,
            deletions,
            None,
        );
        let attachments = self.live_attachments_except(execution, Some(index))?;
        let content = self
            .content_at(execution, &attachments, &state, &records)
            .map_err(|stop| match stop {
                MutationApplyDenial::Commit(stop) => stop,
                MutationApplyDenial::Symbols(stop) => {
                    crate::transactions::data::outcomes::transaction_commit_error::origin_denial(
                        format!("retracted content symbol admission: {stop:?}"),
                    )
                }
            })?;
        let read = RelationalPinnedRead::capture_applied(
            execution,
            self.runtime,
            self.binding.owners.before(),
            self.identity,
            self.applied_parts() as u64,
            &state,
            &content,
            self.mutation.candidate_symbols(),
            &records,
            None,
            None,
        )?;
        Ok((
            read,
            aggregate.map(|proposal| RetractedAggregateRead::new(proposal, state)),
        ))
    }
}

fn without_span<T: Clone>(all: &[T], span: &std::ops::Range<usize>) -> Vec<T> {
    [&all[..span.start], &all[span.end..]].concat()
}
