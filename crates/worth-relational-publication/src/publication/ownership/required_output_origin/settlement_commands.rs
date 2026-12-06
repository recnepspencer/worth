//! Recover the authored settlement body from admitted participant custody.
use std::collections::BTreeSet;
use super::{CanonicalCommitEnvelopeBody, TransactionCommitError, origin_request};
use crate::mvcc::publication::application_publication::{
    RelationalCoupledAuthoredPublication, RelationalCoupledProducerPosture, RequiredOutputPublication,
};
use worth_relational_contracts::internal_port::identity::data::record_ids::RelationId;
use worth_execution::{ExecutionMemoryReservation, ExecutionRequest, MapKernelContext};
use worth_relational_branch::internal_port::history::data::canonical_commit_envelope::required_output_origin::{
    coupled_authored::CanonicalCoupledParticipant, settlement_body,
};
use worth_relational_contracts::internal_port::transactions::data::{
    outcomes::transaction_commit_error::origin_denial,
    primitives::RecordRef,
};
use worth_relational_mutation::internal_port::mvcc::transaction::normalized_plan::{
    reserve_copy, slots,
};

pub(super) struct SettlementCommandOwners {
    commands: std::vec::IntoIter<(RecordRef, bool)>,
    predecessor_relations: BTreeSet<RelationId>,
    _memory: Option<ExecutionMemoryReservation>,
}

impl SettlementCommandOwners {
    pub(super) fn capture(
        execution: &ExecutionRequest<'_, '_>,
        envelope: &CanonicalCommitEnvelopeBody,
        group: &RelationalCoupledAuthoredPublication,
        context: &mut MapKernelContext<'_, '_>,
    ) -> Result<Self, TransactionCommitError> {
        let canonical = &envelope.merged_plan.merged_intents;
        context
            .checkpoint(canonical.len() as u64)
            .map_err(origin_request)?;
        let count = canonical
            .iter()
            .filter_map(settlement_body::revalidation_target)
            .count();
        let memory = reserve_copy(execution, slots::<(RecordRef, bool)>(count))?;
        let mut commands = Vec::with_capacity(count);
        let writers = std::iter::once((false, &group.authored_commands.plan().merged_intents))
            .chain(
                group
                    .parts
                    .iter()
                    .map(|part| (true, &part.commands.plan().merged_intents)),
            );
        for (member, intents) in writers {
            context
                .checkpoint(intents.len() as u64)
                .map_err(origin_request)?;
            for target in intents
                .iter()
                .filter_map(settlement_body::revalidation_target)
            {
                if commands.len() == count {
                    return Err(revalidation_mismatch());
                }
                commands.push((target, member));
            }
        }
        let sort_work = count.saturating_mul((usize::BITS - count.leading_zeros()) as usize);
        context
            .checkpoint(sort_work as u64)
            .map_err(origin_request)?;
        // Canonical sorting preserves input order for equal commands. The
        // authored prefix precedes every member even when they read the same record.
        commands.sort_unstable();
        let mut predecessor_relations = BTreeSet::new();
        for part in &group.parts {
            if let RelationalCoupledProducerPosture::Publication(
                RequiredOutputPublication::Preserve { predecessor, .. },
            ) = &part.publication
            {
                let relations = &predecessor.origin.relations;
                context.checkpoint(relations.len() as u64 + 1).map_err(origin_request)?;
                predecessor_relations.extend(relations.iter().map(|edge| edge.id));
            }
        }
        Ok(Self {
            predecessor_relations,
            commands: commands.into_iter(),
            _memory: memory,
        })
    }

    pub(super) fn body_positions(
        mut self,
        envelope: &CanonicalCommitEnvelopeBody,
        participants: &[CanonicalCoupledParticipant],
        context: &mut MapKernelContext<'_, '_>,
    ) -> Result<Vec<u64>, TransactionCommitError> {
        let positions = settlement_body::authored_positions(
            envelope,
            participants,
            &self.predecessor_relations,
            |_, target| match self.commands.next() {
                Some((admitted, member)) if admitted == target => Ok(!member),
                _ => Err(revalidation_mismatch()),
            },
            context,
        )?;
        if self.commands.next().is_some() {
            return Err(revalidation_mismatch());
        }

        Ok(positions)
    }
}

fn revalidation_mismatch() -> TransactionCommitError {
    origin_denial("canonical settlement revalidation commands differ from the admitted writers")
}
