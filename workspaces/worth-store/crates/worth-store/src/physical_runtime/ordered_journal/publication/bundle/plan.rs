//! Framing bundles into one record batch, one bundle at a time.
//!
//! A bundle joins the batch only when every entry frames: a journal's first
//! entry against its durable head, a later entry against its in-batch
//! predecessor, whether that predecessor came from this bundle or from one
//! planned before it. Nothing is written while planning; a refused bundle
//! leaves the batch exactly as it was.
use super::super::successor::JournalSuccessor;
use super::*;
use crate::physical_runtime::record_serving::{AnchoredRecordAdvance, AnchoredRecordAppend};
use std::sync::Arc;
use worth_store_ordered_journal::facade::FramedHead;
use worth_store_ordered_journal::facade::JournalRecordHeader;
use worth_store_physical_format::{MAXIMUM_BATCH_RECORD_ANCHOR_ADVANCES, MAXIMUM_RECORD_ANCHORS};

type Failure = OrderedJournalBundleFailure;
type Entries = [(OrderedJournalName, OrderedJournalPublication)];

/// One entry's receipt material: its staging index, journal, position,
/// payload digest and payload bytes.
pub(in crate::physical_runtime::ordered_journal) type BundleReceipt =
    (usize, OrderedJournalName, u64, [u8; 32], u64);

/// A bundle planned under the held Home journal writer.
pub(in crate::physical_runtime::ordered_journal) enum PlannedBundle {
    /// Every entry is already durable; nothing is written.
    Durable(OrderedJournalBundlePublished),
    Append(PlannedAppend),
}

/// One record batch to append, with each entry's receipt material, the
/// framed bytes the batch carries and each journal's framed head.
pub(in crate::physical_runtime::ordered_journal) struct PlannedAppend {
    pub(in crate::physical_runtime::ordered_journal) append: AnchoredRecordAppend,
    pub(in crate::physical_runtime::ordered_journal) receipts: Vec<BundleReceipt>,
    pub(in crate::physical_runtime::ordered_journal) record_bytes: u64,
    pub(in crate::physical_runtime::ordered_journal) heads: Vec<FramedHead>,
}

/// The selected generation and framed head of one journal in the batch.
struct JournalChain {
    name: OrderedJournalName,
    expected_generation: u64,
    next_generation: u64,
    header: JournalRecordHeader,
    record_index: usize,
}

/// What one bundle did to the batch.
pub(in crate::physical_runtime::ordered_journal) enum BundleAddition {
    /// Its entries ride in the batch.
    Appended,
    /// Every entry was already durable; nothing joined the batch.
    Durable(OrderedJournalBundlePublished),
}

/// Why a bundle did not join the batch. Neither has any effect.
pub(in crate::physical_runtime::ordered_journal) enum BundleAdditionRefusal {
    /// The bundle depends on, or would overfill, the bundles planned before
    /// it in this batch; planned alone against durable state it may succeed.
    BatchInteraction(Failure),
    /// The bundle's own refusal, independent of the batch.
    Refused(Failure),
}

/// One record batch under construction.
pub(in crate::physical_runtime::ordered_journal) struct BatchPlanner<'runtime> {
    runtime: &'runtime ServingPhysicalRuntime,
    records: Vec<Vec<u8>>,
    receipts: Vec<BundleReceipt>,
    keys: Vec<(OrderedJournalName, u64, [u8; 32])>,
    chains: Vec<JournalChain>,
    selected_anchors: usize,
    record_bytes: u64,
}

impl OrderedJournalBundle<'_> {
    /// Frames every entry against the durable heads. Refusals have no effect.
    pub(in crate::physical_runtime::ordered_journal) fn plan(
        &self,
        deadline: PhysicalMutationDeadline,
    ) -> Result<PlannedBundle, Failure> {
        let mut planner = BatchPlanner::new(self.runtime);
        match planner.add_bundle(&self.entries, 0) {
            Ok(BundleAddition::Durable(published)) => Ok(PlannedBundle::Durable(published)),
            Ok(BundleAddition::Appended) => Ok(PlannedBundle::Append(
                planner.finish(self.entries[0].1.placement, deadline),
            )),
            Err(
                BundleAdditionRefusal::BatchInteraction(failure)
                | BundleAdditionRefusal::Refused(failure),
            ) => Err(failure),
        }
    }
}

impl<'runtime> BatchPlanner<'runtime> {
    pub(in crate::physical_runtime::ordered_journal) const fn new(
        runtime: &'runtime ServingPhysicalRuntime,
    ) -> Self {
        Self {
            runtime,
            records: Vec::new(),
            receipts: Vec::new(),
            keys: Vec::new(),
            chains: Vec::new(),
            selected_anchors: 0,
            record_bytes: 0,
        }
    }

    pub(in crate::physical_runtime::ordered_journal) fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    /// Frames `entries`, whose staging indices start at `base`, after every
    /// bundle already in the batch. On refusal the batch is unchanged.
    pub(in crate::physical_runtime::ordered_journal) fn add_bundle(
        &mut self,
        entries: &Entries,
        base: usize,
    ) -> Result<BundleAddition, BundleAdditionRefusal> {
        use BundleAdditionRefusal::{BatchInteraction, Refused};
        let mut order: Vec<_> = (0..entries.len()).collect();
        order.sort_unstable_by_key(|&idx| (entries[idx].0, entries[idx].1.position));
        // Chains this bundle starts or extends: `Some(i)` replaces chain `i`.
        let mut touched: Vec<(Option<usize>, JournalChain)> = Vec::new();
        let (mut records, mut receipts, mut keys, mut already) =
            (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for &idx in &order {
            let (name, publication) = &entries[idx];
            let journal = OrderedJournal::new(self.runtime, *name);
            let (payload_bytes, digest) = publication.payload_identity();
            let refused = |failure| Failure::Journal {
                journal: *name,
                failure,
            };
            keys.push((*name, publication.position, digest));
            let receipt = (
                base + idx,
                *name,
                publication.position,
                digest,
                payload_bytes,
            );
            let record_index = self.records.len() + records.len();
            let local = touched.iter().position(|(_, chain)| chain.name == *name);
            let batch = self.chains.iter().position(|chain| chain.name == *name);
            let predecessor = match (local, batch) {
                (Some(local), _) => Some(&touched[local].1),
                (None, Some(batch)) => Some(&self.chains[batch]),
                (None, None) => None,
            };
            if let Some(chain) = predecessor {
                // A later entry of a journal already appending in this batch.
                if chain.next_generation.checked_add(1) != Some(publication.position) {
                    let denial = OrderedJournalBundleDenial::NonConsecutivePosition {
                        staged: chain.next_generation,
                        requested: publication.position,
                    };
                    return Err(BatchInteraction(Failure::Staging(denial)));
                }
                let (header, record) = journal
                    .frame_in_batch_successor(
                        &chain.header,
                        chain.record_index as u64 + 1,
                        &publication.payload,
                        publication.chunked,
                    )
                    .map_err(|failure| Refused(refused(failure)))?;
                let next = JournalChain {
                    name: *name,
                    expected_generation: chain.expected_generation,
                    next_generation: publication.position,
                    header,
                    record_index,
                };
                match local {
                    Some(local) => touched[local].1 = next,
                    None => touched.push((batch, next)),
                }
                records.push(record);
                receipts.push(receipt);
                continue;
            }
            let plan = journal
                .plan_successor(
                    publication.position,
                    &publication.payload,
                    digest,
                    publication.chunked,
                )
                .map_err(|failure| Refused(refused(failure)))?;
            self.selected_anchors = plan.selected_anchors;
            match plan.successor {
                JournalSuccessor::AlreadyCommitted(entry) => {
                    already.push((base + idx, *name, entry))
                }
                JournalSuccessor::Next {
                    record,
                    expected_generation,
                    header,
                } => {
                    records.push(record);
                    receipts.push(receipt);
                    touched.push((
                        None,
                        JournalChain {
                            name: *name,
                            expected_generation,
                            next_generation: publication.position,
                            header,
                            record_index,
                        },
                    ));
                }
            }
        }
        if records.is_empty() {
            already.sort_unstable_by_key(|(staging_idx, _, _)| *staging_idx);
            return Ok(BundleAddition::Durable(OrderedJournalBundlePublished {
                entries: already
                    .into_iter()
                    .map(|(_, name, entry)| {
                        (name, OrderedJournalPublished::AlreadyCommitted(entry))
                    })
                    .collect(),
                achieved: None,
            }));
        }
        if let Some((_, journal, _)) = already.first() {
            return Err(Refused(Failure::PartiallyCommitted { journal: *journal }));
        }
        self.check_bounds(&records, &touched, entries)?;
        self.record_bytes += records
            .iter()
            .map(|record| record.len() as u64)
            .sum::<u64>();
        self.records.extend(records);
        self.receipts.extend(receipts);
        self.keys.extend(keys);
        for (replaces, chain) in touched {
            match replaces {
                Some(index) => self.chains[index] = chain,
                None => self.chains.push(chain),
            }
        }
        Ok(BundleAddition::Appended)
    }

    /// One record batch's bounds over the batch grown by this bundle. The
    /// first bundle keeps the bounds a lone bundle has always had: staging
    /// bounds its entries and journals, and the physical append its bytes.
    fn check_bounds(
        &self,
        records: &[Vec<u8>],
        touched: &[(Option<usize>, JournalChain)],
        entries: &Entries,
    ) -> Result<(), BundleAdditionRefusal> {
        use BundleAdditionRefusal::{BatchInteraction, Refused};
        let first = self.records.is_empty();
        let started = touched.iter().filter(|(replaces, _)| replaces.is_none());
        let new_anchors = self
            .chains
            .iter()
            .chain(started.clone().map(|(_, chain)| chain))
            .filter(|chain| chain.expected_generation == 0)
            .count();
        if self.selected_anchors + new_anchors > MAXIMUM_RECORD_ANCHORS {
            let journal = started
                .map(|(_, chain)| chain)
                .find(|chain| chain.expected_generation == 0)
                .map_or(entries[0].0, |chain| chain.name);
            let failure = Failure::Journal {
                journal,
                failure: OrderedJournalPublicationFailure::AnchorTableFull,
            };
            return Err(if first {
                Refused(failure)
            } else {
                BatchInteraction(failure)
            });
        }
        if first {
            return Ok(());
        }
        let entries_after = self.records.len() + records.len();
        let journals_after =
            self.chains.len() + touched.iter().filter(|(r, _)| r.is_none()).count();
        let bytes_after = self.record_bytes
            + records
                .iter()
                .map(|record| record.len() as u64)
                .sum::<u64>();
        let limit = self.runtime.ordered_journal_batch_bytes();
        let overfilled = if entries_after > MAXIMUM_BUNDLE_ENTRIES {
            Failure::Staging(OrderedJournalBundleDenial::TooManyEntries {
                maximum: MAXIMUM_BUNDLE_ENTRIES,
            })
        } else if journals_after > MAXIMUM_BATCH_RECORD_ANCHOR_ADVANCES {
            Failure::Staging(OrderedJournalBundleDenial::TooManyJournals {
                maximum: MAXIMUM_BATCH_RECORD_ANCHOR_ADVANCES,
            })
        } else if bytes_after > limit {
            Failure::Batch(
                crate::physical_runtime::RecordAppendDenial::BatchByteLimitExceeded {
                    required_bytes: bytes_after,
                    maximum_bytes: limit,
                },
            )
        } else {
            return Ok(());
        };
        Err(BatchInteraction(overfilled))
    }

    /// The batch as one anchored append: one advance per journal, in journal
    /// order, each from its durable generation past its last batch entry.
    pub(in crate::physical_runtime::ordered_journal) fn finish(
        mut self,
        placement: AdmittedRecordPlacementPolicy,
        deadline: PhysicalMutationDeadline,
    ) -> PlannedAppend {
        self.chains.sort_unstable_by_key(|chain| chain.name);
        let mut heads = Vec::with_capacity(self.chains.len());
        let advances = self
            .chains
            .into_iter()
            .map(|chain| {
                let advance = AnchoredRecordAdvance {
                    anchor: chain.name.anchor(),
                    expected_generation: chain.expected_generation,
                    next_generation: chain.next_generation,
                    record_index: chain.record_index,
                    released: Arc::from(Vec::new()),
                };
                heads.push(FramedHead {
                    journal: chain.name,
                    record_index: chain.record_index,
                    header: chain.header,
                });
                advance
            })
            .collect();
        PlannedAppend {
            append: AnchoredRecordAppend {
                records: self.records,
                advances,
                idempotency: bundle_material(&self.keys),
                placement,
                deadline,
            },
            receipts: self.receipts,
            record_bytes: self.record_bytes,
            heads,
        }
    }
}

impl BatchPlanner<'_> {
    /// The position a tail append to `journal` takes in this batch: the
    /// successor of the batch's last entry of `journal`, otherwise of the
    /// durable head. Read under the held Home journal writer, so no other
    /// publication can advance the head before this batch is appended.
    #[expect(
        clippy::result_large_err,
        reason = "Uses the journal's typed read failure"
    )]
    pub(in crate::physical_runtime::ordered_journal) fn tail_position(
        &self,
        journal: OrderedJournalName,
    ) -> Result<u64, OrderedJournalReadFailure> {
        let last = match self.chains.iter().find(|chain| chain.name == journal) {
            Some(chain) => chain.next_generation,
            None => {
                let source = OrderedJournal::new(self.runtime, journal);
                let reader = source.reader()?;
                source
                    .head_anchor(&reader)
                    .map_or(0, worth_store_physical_format::RecordAnchor::generation)
            }
        };
        last.checked_add(1)
            .ok_or(OrderedJournalReadFailure::Damaged)
    }
}
