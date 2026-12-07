//! The leader's cohort under the held Home journal writer: refuse members
//! whose deadline or request ended while queued, publish staged predecessors,
//! position and admit each remaining member in FIFO order into one record
//! batch, append that batch once and settle every member from its one outcome.
use super::super::admission::AdmissionReservation;
use super::super::bundle::plan::{BatchPlanner, BundleAddition, BundleAdditionRefusal};
use super::*;
use std::collections::BTreeSet;
use std::ops::Range;
use worth_store_ordered_journal::facade::{CohortMember, LeaderTenure};

type Tenure<'queue> = LeaderTenure<'queue, QueuedBundle, GroupCommitMemberOutcome>;
type Member = CohortMember<QueuedBundle>;

/// A member admitted into the cohort's batch: its ticket and its entries'
/// staging range in the combined bundle.
struct AdmittedMember {
    ticket: u64,
    range: Range<usize>,
    interruption: Interruption,
}

/// The cohort's batch: its planner, its combined entries in FIFO member
/// order, and the members whose entries it carries.
struct CohortBatch<'runtime> {
    planner: BatchPlanner<'runtime>,
    entries: Vec<(OrderedJournalName, OrderedJournalPublication)>,
    admitted: Vec<AdmittedMember>,
    durability: WalCommitRequirement,
}

impl ServingPhysicalRuntime {
    /// Publishes the queue's head cohort under `writer` and settles every
    /// member it takes. A member that depends on or would overfill the batch
    /// the earlier members built returns to the queue's head untouched.
    pub(super) fn publish_cohort(&self, tenure: &mut Tenure<'_>, writer: &AdmissionReservation) {
        let cohort = tenure.take_cohort();
        let cohort = self.refuse_ended_members(tenure, cohort);
        if cohort.is_empty() {
            return;
        }
        let single = (cohort.len() == 1).then(|| cohort[0].item.interruption.clone());
        // Entries staged before the cohort stay ahead of it in WAL order;
        // when they were not published, no member is written.
        if !self.flush_staged_held(writer, single.flatten()) {
            for member in cohort {
                let outcome = GroupCommitMemberOutcome::classify(Err(Failure::StagedPredecessor));
                tenure.settle(member.ticket(), outcome);
            }
            return;
        }
        let (batch, deferred) = self.admit_members(tenure, cohort);
        tenure.defer_to_next_cohort(deferred);
        if batch.admitted.is_empty() {
            return;
        }
        self.append_cohort(tenure, batch);
    }

    /// Settles, before any effect, each member whose deadline elapsed or
    /// whose original request stopped while it was queued.
    fn refuse_ended_members(&self, tenure: &mut Tenure<'_>, cohort: Vec<Member>) -> Vec<Member> {
        let mut live = Vec::with_capacity(cohort.len());
        for member in cohort {
            let refusal = self.member_refusal(&member);
            match refusal {
                Some(failure) => tenure.settle(
                    member.ticket(),
                    GroupCommitMemberOutcome::classify(Err(failure)),
                ),
                None => live.push(member),
            }
        }
        live
    }

    fn member_refusal(&self, member: &Member) -> Option<Failure> {
        let stopped = member
            .item
            .interruption
            .as_ref()
            .and_then(|view| view.check_live().err());
        match stopped {
            Some(stop) => Some(Failure::OriginalRequestStopped(stop)),
            None => {
                (self.monotonic_clock().now() >= member.expiry()).then_some(Failure::WriterBusy)
            }
        }
    }

    /// Admits each member in FIFO order against the batch the members before
    /// it built. Own refusals and already-durable members settle now; a
    /// member that interacts with the batch is deferred to the next cohort.
    fn admit_members(
        &self,
        tenure: &mut Tenure<'_>,
        cohort: Vec<Member>,
    ) -> (CohortBatch<'_>, Vec<Member>) {
        let mut batch = CohortBatch {
            planner: BatchPlanner::new(self),
            entries: Vec::new(),
            admitted: Vec::new(),
            durability: WalCommitRequirement::StoreDefault,
        };
        let mut deferred = Vec::new();
        let mut deferred_journals = BTreeSet::new();
        for mut member in cohort {
            // Staged predecessor I/O and earlier members' planning can consume
            // time after the queue hands the cohort to its leader.
            if let Some(failure) = self.member_refusal(&member) {
                tenure.settle(
                    member.ticket(),
                    GroupCommitMemberOutcome::classify(Err(failure)),
                );
                continue;
            }
            // Preserve per-journal FIFO across capacity/placement deferrals:
            // once any journal is deferred to the next cohort, every later
            // member touching it (and transitively its co-staged journals)
            // rides behind it rather than jumping ahead against stale heads.
            let journals = member.item.entries.journals();
            if journals
                .iter()
                .any(|journal| deferred_journals.contains(journal))
            {
                deferred_journals.extend(journals);
                deferred.push(member);
                continue;
            }
            // A tail append takes its journal's next position after every
            // member admitted before it.
            let entries = std::mem::take(&mut member.item.entries);
            let (positioning, entries) = match entries.position_in(&batch.planner) {
                Ok(positioned) => positioned,
                Err(failure) => {
                    let outcome = GroupCommitMemberOutcome::classify(Err(failure));
                    tenure.settle(member.ticket(), outcome);
                    continue;
                }
            };
            let bundle = OrderedJournalBundle {
                runtime: self,
                entries,
                durability: member.item.durability,
            };
            let placement = batch.entries.first().map(|(_, first)| first.placement);
            let admission = match bundle.refuse_unresolved() {
                Err(failure) => Err(BundleAdditionRefusal::Refused(failure)),
                Ok(()) if placement.is_some_and(|p| p != bundle.entries[0].1.placement) => {
                    let denial = OrderedJournalBundleDenial::PlacementMismatch;
                    Err(BundleAdditionRefusal::BatchInteraction(Failure::Staging(
                        denial,
                    )))
                }
                Ok(()) => batch
                    .planner
                    .add_bundle(&bundle.entries, batch.entries.len()),
            };
            match admission {
                Ok(BundleAddition::Appended) => {
                    batch.durability = batch.durability.max(bundle.durability);
                    let start = batch.entries.len();
                    batch.entries.extend(bundle.into_entries());
                    batch.admitted.push(AdmittedMember {
                        ticket: member.ticket(),
                        range: start..batch.entries.len(),
                        interruption: member.item.interruption.clone(),
                    });
                }
                Ok(BundleAddition::Durable(published)) => {
                    let outcome = GroupCommitMemberOutcome::classify(Ok(published));
                    tenure.settle(member.ticket(), outcome);
                }
                // An empty batch has nothing to interact with: the refusal is
                // the member's own, so the head of a cohort always settles.
                Err(BundleAdditionRefusal::BatchInteraction(failure))
                    if batch.planner.is_empty() =>
                {
                    tenure.settle(
                        member.ticket(),
                        GroupCommitMemberOutcome::classify(Err(failure)),
                    );
                }
                Err(BundleAdditionRefusal::BatchInteraction(_)) => {
                    deferred_journals.extend(journals);
                    member.item.entries = positioning.restore_queued(bundle.into_entries());
                    deferred.push(member);
                }
                Err(BundleAdditionRefusal::Refused(failure)) => {
                    tenure.settle(
                        member.ticket(),
                        GroupCommitMemberOutcome::classify(Err(failure)),
                    );
                }
            }
        }
        (batch, deferred)
    }

    /// Appends the cohort's batch as one WAL member with one barrier and
    /// settles every admitted member from that one outcome.
    fn append_cohort(&self, tenure: &mut Tenure<'_>, batch: CohortBatch<'_>) {
        let CohortBatch {
            planner,
            entries,
            admitted,
            durability,
        } = batch;
        let combined = OrderedJournalBundle {
            runtime: self,
            entries,
            durability,
        };
        // A member's deadline bounds its wait for admission; once admitted it
        // rides the shared append under the most patient member's deadline,
        // so a member admitted with little time left never times out its
        // siblings' write.
        let deadline = combined
            .entries
            .iter()
            .map(|(_, publication)| publication.deadline)
            .max_by_key(|deadline| deadline.signal_deadline().get())
            .expect("an admitted member stages at least one entry");
        let placement = combined.entries[0].1.placement;
        let planned = planner.finish(placement, deadline);
        // A lone member keeps its own cancellation through the append; a
        // shared append is never stopped by one member's request.
        let interruption = match admitted.as_slice() {
            [only] => only.interruption.clone(),
            _ => None,
        };
        tenure.begin_shared_write();
        let fence = SharedWriteFence {
            combined: Some(&combined),
        };
        let result = combined.execute_planned(
            planned.append,
            &planned.receipts,
            planned.heads,
            interruption,
        );
        fence.disarm();
        settle_admitted(tenure, admitted, result);
    }
}

/// Settles every admitted member: each receives its own receipts on success,
/// and the shared failure otherwise.
fn settle_admitted(
    tenure: &mut Tenure<'_>,
    admitted: Vec<AdmittedMember>,
    result: Result<OrderedJournalBundlePublished, Failure>,
) {
    match result {
        Ok(published) => {
            for member in admitted {
                let own = OrderedJournalBundlePublished {
                    entries: published.entries[member.range].to_vec(),
                    achieved: published.achieved,
                };
                tenure.settle(member.ticket, GroupCommitMemberOutcome::Published(own));
            }
        }
        Err(failure) => {
            for member in admitted {
                let outcome = GroupCommitMemberOutcome::classify(Err(failure.shared_copy()));
                tenure.settle(member.ticket, outcome);
            }
        }
    }
}

/// Marks every journal of the shared append unresolved if the leader
/// unwinds between submitting the append and receiving its outcome.
struct SharedWriteFence<'bundle, 'runtime> {
    combined: Option<&'bundle OrderedJournalBundle<'runtime>>,
}

impl SharedWriteFence<'_, '_> {
    fn disarm(mut self) {
        self.combined = None;
    }
}

impl Drop for SharedWriteFence<'_, '_> {
    fn drop(&mut self) {
        if let Some(combined) = self.combined {
            combined.mark_unresolved();
        }
    }
}

impl OrderedJournalBundleFailure {
    /// This shared append's failure, as every admitted member receives it.
    /// A shared append fails only with a physical outcome; any other
    /// failure is answered by its effect posture alone.
    fn shared_copy(&self) -> Self {
        match self {
            Self::Batch(denial) => Self::Batch(denial.clone()),
            Self::Idempotency(denial) => Self::Idempotency(*denial),
            Self::Preparation(refusal) => Self::Preparation(refusal.clone()),
            Self::ProvenNoEffect(fate) => Self::ProvenNoEffect(fate.clone()),
            Self::Indeterminate(fate) => Self::Indeterminate(fate.clone()),
            Self::UnresolvedDuplicate => Self::UnresolvedDuplicate,
            Self::CompletedWithoutRecords => Self::CompletedWithoutRecords,
            other => Self::CohortLeaderLost {
                effect_possible: !other.proven_no_effect(),
            },
        }
    }
}
