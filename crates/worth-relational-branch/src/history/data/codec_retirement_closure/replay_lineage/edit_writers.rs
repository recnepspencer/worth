//! Authenticate retired edit writes against the predecessor of their own route.
use super::*;
use crate::history::data::canonical_commit_envelope::{
    required_output_origin::coupled_authored::output_partition::contains,
    CanonicalRequiredOutputOrigin,
};
use crate::transactions::data::primitives::RecordRef;
use worth_execution::{ExecutionMemoryReservation, ExecutionResourceLease};

pub(super) struct EditWriterRecords<'a> {
    records: Vec<(usize, &'a RecordRef)>,
    authored_relations: Vec<&'a RecordRef>,
    _funding: Option<ExecutionMemoryReservation>,
}

impl<'a> EditWriterRecords<'a> {
    pub(super) fn open(
        body: &'a CanonicalCommitEnvelopeBody,
        lease: Option<&ExecutionResourceLease<'_>>,
        context: &mut MapKernelContext<'_, '_>,
    ) -> Result<Self, Stop> {
        let Some(partition) = body
            .coupled_authored_publication
            .as_ref()
            .and_then(|group| group.edit_output_partition())
        else {
            return Ok(Self {
                records: Vec::new(),
                authored_relations: Vec::new(),
                _funding: None,
            });
        };
        charge(context, partition.write_count().saturating_mul(4))?;
        let count = partition.producer_writes().count();
        let authored_count = partition.authored_relation_writes().count();
        charge(context, count.saturating_mul(search_work(count)))?;
        let bytes = count
            .checked_mul(std::mem::size_of::<(usize, &RecordRef)>())
            .and_then(|bytes| {
                bytes.checked_add(authored_count.checked_mul(std::mem::size_of::<&RecordRef>())?)
            })
            .ok_or_else(super::super::memory_overflow)?;
        let funding = super::super::reserve(lease, bytes)?;
        let mut records = Vec::with_capacity(count);
        records.extend(
            partition
                .producer_writes()
                .map(|(record, writer)| (writer, record)),
        );
        records.sort_unstable_by_key(|&(writer, _)| writer);
        let mut authored_relations = Vec::with_capacity(authored_count);
        authored_relations.extend(partition.authored_relation_writes());
        Ok(Self {
            records,
            authored_relations,
            _funding: Some(funding),
        })
    }

    pub(super) fn check_predecessor(
        &self,
        writer: usize,
        origin: &CanonicalRequiredOutputOrigin,
        prior: &CanonicalRequiredOutputOrigin,
        context: &mut MapKernelContext<'_, '_>,
    ) -> Result<(), Stop> {
        // A retired link no longer appears in the successor's output roster.
        charge(context, self.authored_relations.len())?;
        for record in &self.authored_relations {
            if contains(prior, record, context)? {
                return Err(
                    "coupled edit authored write targets a predecessor output relation".into(),
                );
            }
        }
        if self.records.is_empty() {
            return Ok(());
        }
        charge(context, search_work(self.records.len()) * 2)?;
        let start = self.records.partition_point(|&(owner, _)| owner < writer);
        let end = self.records.partition_point(|&(owner, _)| owner <= writer);
        for &(_, record) in &self.records[start..end] {
            if !contains(origin, record, context)? && !contains(prior, record, context)? {
                return Err(
                    "coupled edit producer write is outside its recovered publication".into(),
                );
            }
        }
        Ok(())
    }
}

fn search_work(len: usize) -> usize {
    (usize::BITS - len.leading_zeros()) as usize + 1
}
