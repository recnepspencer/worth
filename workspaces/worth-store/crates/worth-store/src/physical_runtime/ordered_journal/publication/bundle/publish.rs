//! One synchronous bundle publication under the Home journal writer.
//!
//! Concurrent bundles of one runtime publish through its WAL group commit:
//! a leader holds the writer from admission through the cohort's terminal,
//! so no other journal publication interleaves between reading the staged
//! journals' heads and the WAL decision. Each anchor's expected generation
//! is still checked against the committed root before any WAL effect.
use super::plan::{BundleReceipt, PlannedBundle};
use super::*;
use crate::physical_runtime::ordered_journal::head_memo::FramedHead;
use crate::physical_runtime::record_serving::{
    AnchoredRecordAppend, DurableRecordAppendFailure, PreparedDurableRecordAppend,
};
use crate::physical_runtime::{PhysicalMutationAdmissionDisposition, PhysicalMutationOutcome};
use std::sync::Arc;

type Failure = OrderedJournalBundleFailure;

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

    /// Joins the runtime's next WAL group commit cohort; an uncontended
    /// bundle leads its own cohort at once.
    fn publish(
        self,
        interruption: Option<Arc<worth_execution::ExecutionInterruptionView>>,
    ) -> Result<OrderedJournalBundlePublished, Failure> {
        self.publish_grouped(interruption)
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
            PlannedBundle::Append(planned) => self.execute_planned(
                planned.append,
                &planned.receipts,
                planned.heads,
                interruption,
            ),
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
        self.execute_planned_with_pin(append, receipts, heads, interruption, None)
    }

    pub(in crate::physical_runtime::ordered_journal) fn execute_planned_with_pin(
        &self,
        append: AnchoredRecordAppend,
        receipts: &[BundleReceipt],
        heads: Vec<FramedHead>,
        interruption: Option<Arc<worth_execution::ExecutionInterruptionView>>,
        pin: Option<Arc<crate::physical_runtime::stability::durable_pins::SuccessorRootPin>>,
    ) -> Result<OrderedJournalBundlePublished, Failure> {
        let outcome = self.execute(append, interruption, pin)?;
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

    fn execute(
        &self,
        append: AnchoredRecordAppend,
        interruption: Option<Arc<worth_execution::ExecutionInterruptionView>>,
        pin: Option<Arc<crate::physical_runtime::stability::durable_pins::SuccessorRootPin>>,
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
                let prepared = if let Some(pin) = pin {
                    prepared.with_successor_pin(pin)
                } else {
                    prepared
                };
                Ok(prepared.execute_ordered_behind_pending_publication(self.durability))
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
    pub(in crate::physical_runtime::ordered_journal) fn mark_unresolved(&self) {
        let owner = self.runtime.ordered_journal_owner();
        let mut state = owner.lock().unwrap_or_else(|p| p.into_inner());
        for (name, publication) in &self.entries {
            state.mark_unresolved_position(*name, publication.position);
        }
    }
}
