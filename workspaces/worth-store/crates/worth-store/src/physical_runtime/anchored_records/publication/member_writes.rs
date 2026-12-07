//! New members: planned into record batches before any effect, then written
//! as ordinary unanchored records, one durable root generation per batch.
//!
//! A batch never carries the anchored record: a value's table names its
//! members by persisted record identity, which a batch learns only once it
//! completes. Batches fill to the door's batch capacity in the caller's
//! order; equal keys are written once. Each batch has its own idempotency
//! material, derived from the value's content digest, the batch's position
//! and the runtime incarnation, so a retry of the same value in one
//! incarnation resolves to the batches already written.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use sha2::{Digest, Sha256};

use super::super::{
    AnchoredRecordMember, AnchoredRecordMemberLocator, AnchoredRecordMemberWriteFailure,
    AnchoredRecordName, AnchoredRecordPublicationFailure,
};
use super::admission::AdmittedMembers;
use super::batch_capacity::BatchCapacity;
use super::member_payload::MemberPayload;
use crate::physical_runtime::record_serving::{DurableRecordAppend, DurableRecordAppendFailure};
use crate::physical_runtime::{
    AdmittedRecordPlacementPolicy, PhysicalMutationDeadline, RecordAppendBatch,
};

type Failure = AnchoredRecordPublicationFailure;

/// Where each requested member's locator comes from, in the caller's order.
pub(super) struct MemberResolution {
    sources: Vec<MemberSource>,
}

enum MemberSource {
    Carried(AnchoredRecordMemberLocator),
    /// The index of the unique new content, in write order.
    Written(usize),
}

impl MemberResolution {
    /// Every member's locator in the caller's order, given the locators of
    /// the written contents in write order.
    pub(super) fn resolve(
        &self,
        written: &[AnchoredRecordMemberLocator],
    ) -> Vec<AnchoredRecordMemberLocator> {
        self.sources
            .iter()
            .map(|source| match source {
                MemberSource::Carried(locator) => *locator,
                MemberSource::Written(index) => written[*index],
            })
            .collect()
    }
}

/// Every member batch of one publication, built and ready to submit.
pub(super) struct MemberWritePlan {
    batches: VecDeque<PlannedMemberBatch>,
    name: AnchoredRecordName,
    generation: u64,
    content: [u8; 32],
    incarnation: u64,
}

struct PlannedMemberBatch {
    batch: RecordAppendBatch,
    isolated: bool,
    /// Key and length of each record, in batch order.
    contents: Vec<([u8; 32], u64)>,
}

type MemberContents = Vec<([u8; 32], MemberPayload)>;

/// Unique new contents, grouped into batches within the batch capacity.
#[derive(Default)]
struct BatchGrouping {
    closed: Vec<(MemberContents, bool)>,
    open: MemberContents,
    open_bytes: u64,
    open_extents: usize,
    open_wal_bytes: u64,
}

impl MemberWritePlan {
    /// Plans and builds every member batch. Refuses only before any effect.
    ///
    /// Cost: O(members); owned bytes move and shared bytes stay shared.
    pub(super) fn plan(
        members: AdmittedMembers,
        name: AnchoredRecordName,
        generation: u64,
        content: [u8; 32],
        incarnation: u64,
        capacity: BatchCapacity,
    ) -> Result<(Self, MemberResolution), Failure> {
        let mut written = BTreeMap::new();
        let mut grouping = BatchGrouping::default();
        let mut sources = Vec::with_capacity(members.len());
        let members = members.into_members();
        let isolated = members
            .iter()
            .filter_map(AnchoredRecordMember::written)
            .filter(|written| written.isolated)
            .map(|written| written.key)
            .collect::<BTreeSet<_>>();
        for member in members {
            let (key, bytes) = match member {
                AnchoredRecordMember::Carried { .. } | AnchoredRecordMember::Staged { .. } => {
                    sources.extend(member.kept().map(MemberSource::Carried));
                    continue;
                }
                AnchoredRecordMember::New { key, bytes }
                | AnchoredRecordMember::NewIsolated { key, bytes } => {
                    (key, MemberPayload::Owned(bytes))
                }
                AnchoredRecordMember::Shared { key, bytes }
                | AnchoredRecordMember::SharedIsolated { key, bytes } => {
                    (key, MemberPayload::shared(bytes))
                }
            };
            let next = written.len();
            let index = *written.entry(key).or_insert(next);
            sources.push(MemberSource::Written(index));
            if index == next {
                grouping.push(key, bytes, capacity, isolated.contains(&key))?;
            }
        }
        let batches = grouping
            .into_batches()
            .into_iter()
            .map(|(contents, isolated)| PlannedMemberBatch::build(contents, isolated))
            .collect::<Result<_, _>>()?;
        Ok((
            Self {
                batches,
                name,
                generation,
                content,
                incarnation,
            },
            MemberResolution { sources },
        ))
    }

    /// Takes exactly the next preplanned batch; no effects or reordering.
    pub(super) fn next_batch(
        &mut self,
        index: usize,
        placement: AdmittedRecordPlacementPolicy,
        deadline: PhysicalMutationDeadline,
    ) -> Option<(DurableRecordAppend, Vec<([u8; 32], u64)>)> {
        let planned = self.batches.pop_front()?;
        Some((
            DurableRecordAppend {
                batch: planned.batch,
                idempotency: material(
                    self.name,
                    self.generation,
                    self.content,
                    self.incarnation,
                    index,
                ),
                placement: if planned.isolated {
                    placement.for_isolated_member()
                } else {
                    placement
                },
                deadline,
            },
            planned.contents,
        ))
    }
}

impl BatchGrouping {
    /// Adds one content, closing the open batch first when it is full.
    fn push(
        &mut self,
        key: [u8; 32],
        bytes: MemberPayload,
        capacity: BatchCapacity,
        isolated: bool,
    ) -> Result<(), Failure> {
        let length = bytes.len() as u64;
        let is_extent = capacity.is_extent(length, isolated);
        let extent = usize::from(is_extent);
        if extent > capacity.extents {
            return Err(Failure::Batch(
                crate::physical_runtime::RecordAppendDenial::ArenaAllocationUnavailable(
                    crate::physical_runtime::ArenaAllocationDenial::RangeBudget {
                        required: extent,
                        maximum: capacity.extents,
                    },
                ),
            ));
        }
        if isolated {
            self.close_open();
            self.closed.push((vec![(key, bytes)], true));
            return Ok(());
        }
        let wal_bytes = capacity.wal.record_bytes(length, is_extent);
        let full = self.open.len() == capacity.records
            || self.open_bytes + length > capacity.bytes
            || self.open_extents + extent > capacity.extents
            || !capacity.wal.fits(self.open_wal_bytes, wal_bytes);
        if full {
            self.close_open();
        }
        self.open.push((key, bytes));
        self.open_bytes += length;
        self.open_extents += extent;
        self.open_wal_bytes += wal_bytes;
        Ok(())
    }

    fn close_open(&mut self) {
        if !self.open.is_empty() {
            self.closed.push((std::mem::take(&mut self.open), false));
            self.open_bytes = 0;
            self.open_extents = 0;
            self.open_wal_bytes = 0;
        }
    }

    fn into_batches(mut self) -> Vec<(MemberContents, bool)> {
        self.close_open();
        self.closed
    }
}

impl PlannedMemberBatch {
    fn build(contents: MemberContents, isolated: bool) -> Result<Self, Failure> {
        let mut builder = RecordAppendBatch::builder();
        let mut keys = Vec::with_capacity(contents.len());
        for (key, bytes) in contents {
            keys.push((key, bytes.len() as u64));
            builder = bytes.append_to(builder);
        }
        let mut batch = builder.build().map_err(Failure::Batch)?;
        batch.anchored_member_extent_budget = true;
        Ok(Self {
            batch,
            isolated,
            contents: keys,
        })
    }
}

/// This door's name for a member batch failure.
pub(super) fn member_failure(
    failure: DurableRecordAppendFailure,
) -> AnchoredRecordMemberWriteFailure {
    type Member = AnchoredRecordMemberWriteFailure;
    match failure {
        DurableRecordAppendFailure::Batch(denial) => Member::Batch(denial),
        DurableRecordAppendFailure::Idempotency(denial) => Member::Idempotency(denial),
        DurableRecordAppendFailure::Preparation(outcome) => Member::Preparation(outcome),
        DurableRecordAppendFailure::ProvenNoEffect(fate) => Member::ProvenNoEffect(fate),
        DurableRecordAppendFailure::Indeterminate(fate) => Member::Indeterminate(fate),
        DurableRecordAppendFailure::CompletedWithoutRecords => Member::CompletedWithoutRecords,
    }
}

/// Idempotency material of one member batch, domain-separated from the
/// anchored record's: equal for the same value's same batch in one runtime
/// incarnation. A reopened runtime writes its members afresh: an earlier
/// incarnation's batch is referenced by no anchor, and its binding's fate may
/// still read as unresolved after recovery.
fn material(
    name: AnchoredRecordName,
    generation: u64,
    content: [u8; 32],
    incarnation: u64,
    batch: usize,
) -> [u8; 32] {
    let mut sha = Sha256::new();
    sha.update(b"worth.store.anchored-record.members.v1");
    sha.update(incarnation.to_le_bytes());
    sha.update([name.as_str().len() as u8]);
    sha.update(name.as_str().as_bytes());
    sha.update(generation.to_le_bytes());
    sha.update(content);
    sha.update((batch as u64).to_le_bytes());
    sha.finalize().into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::physical_runtime::anchored_records::publication::wal_bytes::MemberWalBudget;

    #[test]
    fn batch_grouping_splits_on_framed_bytes_with_a_reusable_tail() {
        // The model admits one inline row and one two-chunk extent exactly.
        let capacity = BatchCapacity {
            records: 10,
            bytes: u64::MAX,
            extents: 10,
            extent_threshold: 4096,
            wal: MemberWalBudget::new(39313 + 16853 + 17221, 16384, 1),
        };
        let mut grouped = BatchGrouping::default();
        for (key, length) in [(1, 97), (2, 16273), (3, 97)] {
            grouped
                .push(
                    [key; 32],
                    MemberPayload::Owned(vec![key; length]),
                    capacity,
                    false,
                )
                .unwrap();
        }
        let batches = grouped.into_batches();
        assert_eq!(
            batches
                .iter()
                .map(|(rows, _)| rows.len())
                .collect::<Vec<_>>(),
            [2, 1],
        );
    }

    #[test]
    fn batch_grouping_prices_isolation_and_resets_the_open_wal_budget() {
        let capacity = BatchCapacity {
            records: 10,
            bytes: u64::MAX,
            extents: 10,
            extent_threshold: 4096,
            wal: MemberWalBudget::new(39313 + 16853 + 17221, 16384, 1),
        };
        let isolated_capacity = BatchCapacity {
            wal: MemberWalBudget::new(39313 + 715, 16384, 1),
            ..capacity
        };
        let bytes = vec![2; 97];
        let key = Sha256::digest(&bytes).into();
        assert!(AdmittedMembers::admit(
            vec![AnchoredRecordMember::NewIsolated { key, bytes }],
            isolated_capacity,
        )
        .is_ok());

        let mut grouped = BatchGrouping::default();
        for (key, isolated) in [(1, false), (2, true), (3, false), (4, false)] {
            grouped
                .push(
                    [key; 32],
                    MemberPayload::Owned(vec![key; 97]),
                    capacity,
                    isolated,
                )
                .unwrap();
        }
        assert_eq!(
            grouped
                .into_batches()
                .into_iter()
                .map(|(rows, isolated)| (rows.len(), isolated))
                .collect::<Vec<_>>(),
            [(1, false), (1, true), (2, false)],
        );
    }
}
