//! One synchronous bundle publication under the Home journal writer.
//!
//! The bundle holds the writer from admission through its terminal, so no
//! other journal publication interleaves between reading the staged journals'
//! heads and the WAL decision. Each anchor's expected generation is still
//! checked against the committed root before any WAL effect; a mismatch on
//! any one of them is a proven no-effect of the whole bundle.
use super::super::admission::{admit_home_writer, AdmissionReservation};
use super::super::successor::JournalSuccessor;
use super::*;
use crate::physical_runtime::ordered_journal::head_memo::FramedHead;
use crate::physical_runtime::record_serving::{
    AnchoredRecordAdvance, AnchoredRecordAppend, DurableRecordAppendFailure,
    PreparedDurableRecordAppend,
};
use crate::physical_runtime::{PhysicalMutationAdmissionDisposition, PhysicalMutationOutcome};
use std::sync::Arc;
use worth_store_physical_format::MAXIMUM_RECORD_ANCHORS;

type Failure = OrderedJournalBundleFailure;

/// One journal appending in this batch: its anchor's expected generation,
/// the position its last staged entry reaches, and that entry's frame.
struct JournalChain {
    name: OrderedJournalName,
    expected_generation: u64,
    next_generation: u64,
    header: super::super::super::frame::JournalRecordHeader,
    record_index: usize,
}

/// One entry's receipt material: its staging index, journal, position,
/// payload digest and payload bytes.
pub(in crate::physical_runtime::ordered_journal) type BundleReceipt =
    (usize, OrderedJournalName, u64, [u8; 32], u64);

/// A bundle planned under the held Home journal writer.
pub(in crate::physical_runtime::ordered_journal) enum PlannedBundle {
    /// Every entry is already durable; nothing is written.
    Durable(OrderedJournalBundlePublished),
    /// One record batch to append, with each entry's receipt material, the
    /// framed bytes the batch carries and each journal's framed head.
    Append {
        append: AnchoredRecordAppend,
        receipts: Vec<BundleReceipt>,
        record_bytes: u64,
        heads: Vec<FramedHead>,
    },
}

impl OrderedJournalBundle<'_> {
    /// Publishes every staged entry as one WAL member, waiting out a busy
    /// Home journal writer for at most the bundle's earliest deadline.
    pub fn publish_after_writer(self) -> Result<OrderedJournalBundlePublished, Failure> {
        self.publish(None)
    }

    /// `publish_after_writer` retaining the original request's controls.
    pub fn publish_after_writer_in(
        self,
        interruption: worth_execution::ExecutionInterruptionView,
    ) -> Result<OrderedJournalBundlePublished, Failure> {
        self.publish(Some(Arc::new(interruption)))
    }

    fn publish(
        self,
        interruption: Option<Arc<worth_execution::ExecutionInterruptionView>>,
    ) -> Result<OrderedJournalBundlePublished, Failure> {
        let deadline = self.deadline()?;
        let writer = self.admit_writer(deadline, interruption.as_deref())?;
        // Entries staged before this bundle stay ahead of it in WAL order;
        // when they were not published, neither is the bundle.
        if !self
            .runtime
            .flush_staged_held(&writer, interruption.clone())
        {
            return Err(Failure::StagedPredecessor);
        }
        self.publish_held(interruption)
    }

    /// The bundle's earliest deadline; an empty bundle has none.
    pub(in crate::physical_runtime::ordered_journal) fn deadline(
        &self,
    ) -> Result<PhysicalMutationDeadline, Failure> {
        self.entries
            .iter()
            .map(|(_, publication)| publication.deadline)
            .min_by_key(|deadline| deadline.signal_deadline().get())
            .ok_or(Failure::Empty)
    }

    /// Publishes under a Home journal writer the caller already holds.
    pub(in crate::physical_runtime::ordered_journal) fn publish_held(
        self,
        interruption: Option<Arc<worth_execution::ExecutionInterruptionView>>,
    ) -> Result<OrderedJournalBundlePublished, Failure> {
        let deadline = self.deadline()?;
        self.refuse_unresolved()?;
        match self.plan(deadline)? {
            PlannedBundle::Durable(published) => Ok(published),
            PlannedBundle::Append {
                append,
                receipts,
                heads,
                ..
            } => self.execute_planned(append, &receipts, heads, interruption),
        }
    }

    /// Appends a planned batch and settles every entry's receipt.
    pub(in crate::physical_runtime::ordered_journal) fn execute_planned(
        &self,
        append: AnchoredRecordAppend,
        receipts: &[BundleReceipt],
        heads: Vec<FramedHead>,
        interruption: Option<Arc<worth_execution::ExecutionInterruptionView>>,
    ) -> Result<OrderedJournalBundlePublished, Failure> {
        let outcome = self.execute(append, interruption)?;
        self.settle(outcome, receipts, heads)
    }

    /// Refuses, before any effect, a bundle naming a journal that holds an
    /// indeterminate entry.
    pub(in crate::physical_runtime::ordered_journal) fn refuse_unresolved(
        &self,
    ) -> Result<(), Failure> {
        let owner = self.runtime.ordered_journal_owner();
        let state = owner.lock().unwrap_or_else(|p| p.into_inner());
        match self
            .entries
            .iter()
            .find_map(|(name, _)| state.unresolved_first(*name).map(|p| (*name, p)))
        {
            Some((journal, position)) => Err(Failure::Journal {
                journal,
                failure: OrderedJournalPublicationFailure::Unresolved { position },
            }),
            None => Ok(()),
        }
    }

    /// Frames every entry against the durable heads. Refusals have no effect.
    pub(in crate::physical_runtime::ordered_journal) fn plan(
        &self,
        deadline: PhysicalMutationDeadline,
    ) -> Result<PlannedBundle, Failure> {
        let placement = self.entries[0].1.placement;
        let mut order: Vec<usize> = (0..self.entries.len()).collect();
        order.sort_unstable_by_key(|&idx| (self.entries[idx].0, self.entries[idx].1.position));
        let mut records = Vec::with_capacity(self.entries.len());
        let mut receipts = Vec::with_capacity(self.entries.len());
        let mut keys = Vec::with_capacity(self.entries.len());
        let mut chains: Vec<JournalChain> = Vec::new();
        let mut already = Vec::new();
        let mut selected_anchors = 0_usize;
        for &staging_idx in &order {
            let (name, publication) = &self.entries[staging_idx];
            let journal = OrderedJournal::new(self.runtime, *name);
            let digest: [u8; 32] = Sha256::digest(&publication.payload).into();
            let refused = |failure| Failure::Journal {
                journal: *name,
                failure,
            };
            keys.push((*name, publication.position, digest));
            if let Some(chain) = chains.last_mut().filter(|chain| chain.name == *name) {
                // A later entry of a journal already appending in this batch.
                let ordinal = chain.record_index as u64 + 1;
                let (header, record) = journal
                    .frame_in_batch_successor(&chain.header, ordinal, &publication.payload)
                    .map_err(refused)?;
                records.push(record);
                receipts.push((
                    staging_idx,
                    *name,
                    publication.position,
                    digest,
                    publication.payload.len() as u64,
                ));
                chain.header = header;
                chain.record_index = records.len() - 1;
                chain.next_generation = publication.position;
                continue;
            }
            let plan = journal
                .plan_successor(publication.position, &publication.payload, digest)
                .map_err(refused)?;
            selected_anchors = plan.selected_anchors;
            match plan.successor {
                JournalSuccessor::AlreadyCommitted(entry) => {
                    already.push((staging_idx, *name, entry))
                }
                JournalSuccessor::Next {
                    record,
                    expected_generation,
                    header,
                } => {
                    records.push(record);
                    receipts.push((
                        staging_idx,
                        *name,
                        publication.position,
                        digest,
                        publication.payload.len() as u64,
                    ));
                    chains.push(JournalChain {
                        name: *name,
                        expected_generation,
                        next_generation: publication.position,
                        header,
                        record_index: records.len() - 1,
                    });
                }
            }
        }
        if records.is_empty() {
            already.sort_unstable_by_key(|(staging_idx, _, _)| *staging_idx);
            return Ok(PlannedBundle::Durable(OrderedJournalBundlePublished {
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
            return Err(Failure::PartiallyCommitted { journal: *journal });
        }
        let new_anchors = chains
            .iter()
            .filter(|chain| chain.expected_generation == 0)
            .count();
        if selected_anchors + new_anchors > MAXIMUM_RECORD_ANCHORS {
            let journal = chains
                .iter()
                .find(|chain| chain.expected_generation == 0)
                .map_or(self.entries[0].0, |chain| chain.name);
            return Err(Failure::Journal {
                journal,
                failure: OrderedJournalPublicationFailure::AnchorTableFull,
            });
        }
        let record_bytes = records.iter().map(|record| record.len() as u64).sum();
        let mut heads = Vec::with_capacity(chains.len());
        let advances = chains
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
        let append = AnchoredRecordAppend {
            records,
            advances,
            idempotency: bundle_material(&keys),
            placement,
            deadline,
        };
        Ok(PlannedBundle::Append {
            append,
            receipts,
            record_bytes,
            heads,
        })
    }

    /// Takes the Home journal writer for this bundle's journals.
    pub(in crate::physical_runtime::ordered_journal::publication) fn admit_writer(
        &self,
        deadline: PhysicalMutationDeadline,
        interruption: Option<&worth_execution::ExecutionInterruptionView>,
    ) -> Result<AdmissionReservation, Failure> {
        let journals: Vec<_> = self.entries.iter().map(|(name, _)| *name).collect();
        admit_home_writer(self.runtime, &journals, deadline, interruption)
    }

    fn execute(
        &self,
        append: AnchoredRecordAppend,
        interruption: Option<Arc<worth_execution::ExecutionInterruptionView>>,
    ) -> Result<PhysicalMutationOutcome, Failure> {
        let prepared = append
            .into_durable_append()
            .and_then(|durable| {
                durable.prepare_with_interruption(&self.runtime.record_submission(), interruption)
            })
            .map_err(|failure| match failure {
                DurableRecordAppendFailure::Batch(denial) => Failure::Batch(denial),
                DurableRecordAppendFailure::Idempotency(denial) => Failure::Idempotency(denial),
                DurableRecordAppendFailure::Preparation(refusal) => Failure::Preparation(refusal),
                DurableRecordAppendFailure::ProvenNoEffect(fate) => Failure::ProvenNoEffect(fate),
                DurableRecordAppendFailure::Indeterminate(fate) => Failure::Indeterminate(fate),
                DurableRecordAppendFailure::CompletedWithoutRecords => {
                    Failure::CompletedWithoutRecords
                }
            });
        let prepared = match prepared {
            Ok(prepared) => prepared,
            Err(failure) => {
                if !failure.proven_no_effect() {
                    self.mark_unresolved();
                }
                return Err(failure);
            }
        };
        match prepared {
            PreparedDurableRecordAppend::Terminal(fact) => Ok(fact.outcome()),
            PreparedDurableRecordAppend::Prepared(prepared)
                if prepared.disposition()
                    == PhysicalMutationAdmissionDisposition::DuplicateUnresolved =>
            {
                // Joining an unresolved identity is not permission to replay it.
                drop(prepared);
                self.mark_unresolved();
                Err(Failure::UnresolvedDuplicate)
            }
            // The bundle holds the Home journal writer: it orders behind a
            // pending checkpoint or reclaim publication instead of refusing.
            PreparedDurableRecordAppend::Prepared(prepared) => {
                Ok(prepared.execute_ordered_behind_pending_publication())
            }
        }
    }

    fn settle(
        &self,
        outcome: PhysicalMutationOutcome,
        receipts: &[BundleReceipt],
        heads: Vec<FramedHead>,
    ) -> Result<OrderedJournalBundlePublished, Failure> {
        match outcome {
            PhysicalMutationOutcome::Completed(done) => {
                let records = done.persisted_records();
                if records.len() != receipts.len() {
                    self.mark_unresolved();
                    return Err(Failure::CompletedWithoutRecords);
                }
                let mut ordered: Vec<_> = records
                    .iter()
                    .zip(receipts)
                    .map(|(record, &(staging_idx, name, position, digest, bytes))| {
                        let entry = OrderedJournalEntry {
                            position,
                            record: PhysicalRecordId::from_persisted(*record),
                            payload_sha256: digest,
                            payload_bytes: bytes,
                        };
                        (
                            staging_idx,
                            (name, OrderedJournalPublished::Committed(entry)),
                        )
                    })
                    .collect();
                ordered.sort_unstable_by_key(|(staging_idx, _)| *staging_idx);
                let entries: Vec<_> = ordered.into_iter().map(|(_, item)| item).collect();
                let mut state = self.runtime.ordered_journal_state();
                state.record_committed(&entries);
                state.remember_heads(heads, records);
                drop(state);
                Ok(OrderedJournalBundlePublished {
                    entries,
                    achieved: Some(done.completed_breadth().achieved_durability()),
                })
            }
            PhysicalMutationOutcome::ProvenNoEffect(fate) => Err(Failure::ProvenNoEffect(fate)),
            PhysicalMutationOutcome::Indeterminate(fate) => {
                self.mark_unresolved();
                Err(Failure::Indeterminate(fate))
            }
        }
    }

    /// Every staged journal stays recovery-only: the bundle's one member may
    /// or may not be durable, and its entries share that fate.
    fn mark_unresolved(&self) {
        let owner = self.runtime.ordered_journal_owner();
        let mut state = owner.lock().unwrap_or_else(|p| p.into_inner());
        for (name, publication) in &self.entries {
            state.mark_unresolved_position(*name, publication.position);
        }
    }
}
