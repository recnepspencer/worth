//! Seal applied ordinary writer custody before ownership adds private patches.
use super::*;
use worth_execution::ExecutionMemoryReservation;
use coupled_authored::output_partition::{CanonicalEditOutputPartition, EditWriteOwner, EditWriter, contains};
use worth_relational_branch::internal_port::history::data::canonical_commit_envelope::required_output_origin::{CanonicalCoupledAuthoredSources, CanonicalRequiredOutputOrigin};
use worth_relational_mutation::internal_port::mvcc::transaction::normalized_plan::{reserve_copy, slots};

pub(super) struct AppliedEditWriters {
    writes: Vec<EditWriteOwner>,
    funding: Option<ExecutionMemoryReservation>,
}

impl AppliedEditWriters {
    pub(super) fn capture(
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        sources: &CanonicalCoupledAuthoredSources,
        group: &RelationalCoupledAuthoredPublication,
        context: &mut MapKernelContext<'_, '_>,
    ) -> Result<Option<Self>, TransactionCommitError> {
        if !matches!(sources, CanonicalCoupledAuthoredSources::Edit { .. })
            || group
                .parts
                .iter()
                .any(|part| part.publication.owned().is_none())
            || u32::try_from(group.parts.len()).is_err()
        {
            return Ok(None);
        }
        let count = group
            .parts
            .iter()
            .fold(group.authored_records.len(), |count, part| {
                count.saturating_add(part.records.len())
            });
        context.checkpoint(count as u64).map_err(origin_request)?;
        let funding = reserve_copy(execution, slots::<EditWriteOwner>(count))?;
        let mut writes = Vec::with_capacity(count);
        writes.extend(
            group
                .authored_records
                .iter()
                .cloned()
                .map(|record| (record, EditWriter::Authored)),
        );
        Ok(Some(Self { writes, funding }))
    }

    pub(super) fn record(
        &mut self,
        ordinal: usize,
        records: Vec<RecordRef>,
        origin: &CanonicalRequiredOutputOrigin,
        prior: Option<&CanonicalRequiredOutputOrigin>,
        context: &mut MapKernelContext<'_, '_>,
    ) -> Result<bool, TransactionCommitError> {
        use worth_relational_branch::internal_port::history::data::canonical_commit_envelope::required_output_origin::installation::relation_failure::relation_stop;
        for record in records {
            let owned = contains(origin, &record, context).map_err(relation_stop)?;
            let writer = match (&record, owned, prior) {
                (_, true, _) => EditWriter::Output(ordinal as u32),
                (RecordRef::Entity(_), false, _) => EditWriter::UnclaimedCreation(ordinal as u32),
                (RecordRef::Relation(_), false, Some(prior))
                    if contains(prior, &record, context).map_err(relation_stop)? =>
                {
                    EditWriter::Output(ordinal as u32)
                }
                _ => return Ok(false),
            };
            self.writes.push((record, writer));
        }
        Ok(true)
    }

    pub(super) fn finish(
        self,
        participants: &[CanonicalCoupledParticipant],
        patch: &[contracts::publication::patch::data::authoritative_patch_envelope::PublishedAuthoritativeRecordPatch],
        context: &mut MapKernelContext<'_, '_>,
    ) -> Result<Option<CanonicalEditOutputPartition>, TransactionCommitError> {
        CanonicalEditOutputPartition::from_applied_writes(self.writes, self.funding, participants, patch, context)
            .map_err(worth_relational_branch::internal_port::history::data::canonical_commit_envelope::required_output_origin::installation::relation_failure::relation_stop)
    }
}
