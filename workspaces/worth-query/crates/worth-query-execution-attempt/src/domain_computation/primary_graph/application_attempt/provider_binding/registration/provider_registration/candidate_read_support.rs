//! Actual graph discoveries belong to the registered edit, even without a new writer.
use super::WorthQueryPrimaryGraphApplicationAttempt;
use crate::domain_computation::primary_graph::{
    provider::{
        CandidateReadSupport, ParentRead, RetainedCandidateRead, RetainedReadRequalification,
    },
    WorthQueryApplicationAttemptDenial as Denial, WorthQueryApplicationAttemptDenialKind as Kind,
};
use worth_relational::facade::identity::EntityId;
mod outgoing;
/// The retained discovery reads of one coupled root's wave. A registered
/// application attempt holds one; a settlement root holds its own.
#[derive(Default)]
pub struct CandidateReadSupports {
    values: Vec<RetainedCandidateRead>,
    storage: Option<worth_execution::ExecutionMemoryReservation>,
    /// The slot of each retained verified parent, by its read.
    by_read: worth_execution::ExecutionOrderedMap<usize, usize>,
    /// The slots each wave task's discovery owns.
    by_owner: worth_execution::ExecutionOrderedMap<(usize, usize), ()>,
}
impl CandidateReadSupports {
    pub(in crate::domain_computation::primary_graph) fn retain(
        &mut self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        source: EntityId,
        position: usize,
        owner: Option<(usize, bool)>,
        support: CandidateReadSupport,
    ) -> Result<(), Denial> {
        let (owner, incoming) = (
            owner.map(|(task, _)| task),
            owner.is_some_and(|(_, incoming)| incoming),
        );
        let subject = support.subject();
        execution
            .run_native_with_checkpoint(|context| {
                crate::domain_computation::primary_graph::admitted_capture::checkpoint(context, 1)
            })
            .map_err(|cause| Denial::relational_read_stopped(cause.into(), subject))?
            .0
            .map_err(|cause| {
                Denial::relational_read_stopped(
                    worth_execution::WorkCeilingDenial::Stopped(cause).into(),
                    subject,
                )
            })?;
        if self.values.len() == self.values.capacity() {
            let capacity = || Denial::new(Kind::RetainedSourceStorageDenied, subject);
            let next = self
                .values
                .capacity()
                .checked_mul(2)
                .ok_or_else(capacity)?
                .max(1);
            let bytes = next
                .checked_mul(std::mem::size_of::<RetainedCandidateRead>())
                .and_then(|bytes| u64::try_from(bytes).ok())
                .ok_or_else(capacity)?;
            let memory = execution
                .allocation_policy()
                .reserve_memory(bytes)
                .map_err(|cause| Denial::allocation_denied(subject, cause))?;
            let mut replacement = Vec::new();
            replacement
                .try_reserve_exact(next)
                .map_err(|_| Denial::new(Kind::CandidateCapacityExceeded, subject))?;
            if replacement.capacity() != next {
                return Err(Denial::new(Kind::CandidateCapacityExceeded, subject));
            }
            execution
                .run_native_with_checkpoint(|context| {
                    crate::domain_computation::primary_graph::admitted_capture::checkpoint(
                        context, bytes,
                    )
                })
                .map_err(|cause| Denial::relational_read_stopped(cause.into(), subject))?
                .0
                .map_err(|cause| {
                    Denial::relational_read_stopped(
                        worth_execution::WorkCeilingDenial::Stopped(cause).into(),
                        subject,
                    )
                })?;
            replacement.append(&mut self.values);
            self.values = replacement;
            self.storage = memory;
        }
        let slot = self.values.len();
        self.index(execution, slot, owner, &support, subject)?;
        self.values.push(RetainedCandidateRead {
            source,
            position,
            owner,
            incoming,
            support,
            window_end: None,
            stage_window: false,
        });
        Ok(())
    }

    fn index(
        &mut self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        slot: usize,
        owner: Option<usize>,
        support: &CandidateReadSupport,
        subject: &str,
    ) -> Result<(), Denial> {
        let stopped = |cause| match cause {
            worth_execution::ExecutionOrderedMapDenial::Allocation(cause) => {
                Denial::allocation_denied(subject, cause)
            }
            worth_execution::ExecutionOrderedMapDenial::Request(cause) => {
                Denial::relational_read_stopped(cause.into(), subject)
            }
            worth_execution::ExecutionOrderedMapDenial::CapacityOverflow => {
                Denial::new(Kind::CandidateCapacityExceeded, subject)
            }
        };
        if let CandidateReadSupport::Parent(parent) = support
            && let Some(read) = parent.read()
        {
            charge_scan(
                execution,
                "retained read index",
                log_work(self.by_read.len()),
            )?;
            self.by_read
                .insert_cloned_native_for_request(&read.0, &slot, *execution)
                .map_err(stopped)?;
        }
        if let Some(owner) = owner {
            charge_scan(
                execution,
                "retained read index",
                log_work(self.by_owner.len()),
            )?;
            self.by_owner
                .insert_cloned_native_for_request(&(owner, slot), &(), *execution)
                .map_err(stopped)?;
        }
        Ok(())
    }
}

fn log_work(entries: usize) -> usize {
    entries.max(1).ilog2() as usize + 1
}
impl WorthQueryPrimaryGraphApplicationAttempt {
    /// The retained reads this registered root's coupled wave holds.
    pub fn candidate_read_support(&self) -> &[RetainedCandidateRead] {
        self.candidate_read_support.retained()
    }
    /// The registered root's own support store, for its coupled wave.
    pub(in crate::domain_computation::primary_graph) fn candidate_read_supports_mut(
        &mut self,
    ) -> &mut CandidateReadSupports {
        &mut self.candidate_read_support
    }
}
/// Retained-read rules hold for the store whichever root owns it.
impl CandidateReadSupports {
    /// The reads the wave retained, in retention order.
    pub fn retained(&self) -> &[RetainedCandidateRead] {
        &self.values
    }
    /// Discovery evidence a reopened task retained ends at its invalidator.
    pub(in crate::domain_computation::primary_graph) fn supersede_owned_candidate_support(
        &mut self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        owner: usize,
        invalidator: usize,
    ) -> Result<(), Denial> {
        let subject = "reopened discovery support";
        let supports = self;
        charge_scan(execution, subject, log_work(supports.by_owner.len()))?;
        let Some(mut rank) = supports
            .by_owner
            .first_at_or_after(&(owner, 0))
            .and_then(|(first, ())| supports.by_owner.rank_of(first))
        else {
            return Ok(());
        };
        while let Some((&(found, slot), ())) = supports.by_owner.entry_at(rank) {
            if found != owner {
                break;
            }
            charge_scan(execution, subject, 1)?;
            crate::domain_computation::execution_observation::record_retained_reads_visited(1);
            let entry = &mut supports.values[slot];
            // Only evidence retained before the invalidating append.
            if entry.position < invalidator && entry.window_end.is_none() {
                entry.window_end = Some(invalidator);
            }
            rank += 1;
        }
        Ok(())
    }
    pub(in crate::domain_computation::primary_graph) fn reset(&mut self) {
        *self = Self::default();
    }
    /// The verified parent retained as `read` is reopened with a parent it
    /// consumed: its window ends at that invalidator (R3).
    pub(in crate::domain_computation::primary_graph) fn supersede_retained_parent(
        &mut self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        read: ParentRead,
        invalidator: usize,
    ) -> Result<(), Denial> {
        let supports = self;
        charge_scan(
            execution,
            "retained parent reopen",
            log_work(supports.by_read.len()),
        )?;
        if let Some(&slot) = supports.by_read.get(&read.0) {
            let entry = &mut supports.values[slot];
            if entry.window_end.is_none() {
                entry.window_end = Some(invalidator);
            }
        }
        Ok(())
    }
    /// Whether any selector's query support is live: an append must compare it.
    pub(in crate::domain_computation::primary_graph) fn has_live_selection_support(&self) -> bool {
        self.values.iter().any(|entry| {
            entry.window_end.is_none() && matches!(entry.support, CandidateReadSupport::Query(_))
        })
    }
    /// The wave tasks whose selector's query support `current` changed, each
    /// once with whether its incoming prerequisite selection changed (#238). Query support has no proof keys, so every append compares
    /// every live entry retained before it (conservative, charged per entry).
    /// A changed task-owned entry ends at `invalidator`, whose comparison is
    /// its authenticated invalidation; its task selects again. A root
    /// selection (owner at or above `first_root`) is skipped: its stage
    /// window ends at the next authored stage (`end_root_selections`).
    pub(in crate::domain_computation::primary_graph) fn changed_selection_owners(
        &mut self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        runtime: &worth_relational::facade::runtime::RelationalRuntime,
        before: &worth_relational::facade::snapshots::SnapshotHandle,
        current: &worth_relational::facade::runtime::RelationalPinnedRead<
            worth_relational::facade::runtime::RelationalAppliedCandidateReadIdentity,
        >,
        invalidator: usize,
        first_root: usize,
    ) -> Result<Vec<(usize, bool)>, Denial> {
        let mut owners: Vec<(usize, bool)> = Vec::new();
        for entry in &mut self.values {
            let (Some(owner), None, CandidateReadSupport::Query(_)) =
                (entry.owner, entry.window_end, &entry.support)
            else {
                continue;
            };
            // A root's support is judged only within its own stage.
            if entry.position >= invalidator || owner >= first_root {
                continue;
            }
            charge_scan(execution, "selection support qualification", 1)?;
            crate::domain_computation::execution_observation::record_retained_reads_visited(1);
            let changed = match entry
                .support
                .changed_fact(execution, runtime, before, entry.support.pin(), current)
            {
                Ok(changed) => changed.is_some(),
                // Unavailable at this image: unknown. The selection is kept;
                // final support compares this support strictly.
                Err(cause) if !crate::domain_computation::primary_graph::provider::application_attempt_state::candidate_read_support::is_hard_comparison_stop(&cause) => false,
                Err(cause) => return Err(cause),
            };
            if changed {
                entry.window_end = Some(invalidator);
                match owners.iter_mut().find(|(task, _)| *task == owner) {
                    Some((_, incoming)) => *incoming |= entry.incoming,
                    None => owners.push((owner, entry.incoming)),
                }
            }
        }
        Ok(owners)
    }
    /// The authored stage appended at `at` ends every earlier root's stage:
    /// each live root-owned selection support retained before it holds only
    /// up to that append (#238). One commit per stage evaluates a root once,
    /// so a later change to its support is no change to what it selected.
    pub(in crate::domain_computation::primary_graph) fn end_root_selections(
        &mut self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        first_root: usize,
        at: usize,
    ) -> Result<(), Denial> {
        for entry in &mut self.values {
            let (Some(owner), None) = (entry.owner, entry.window_end) else {
                continue;
            };
            if owner < first_root || entry.position >= at {
                continue;
            }
            charge_scan(execution, "root selection window", 1)?;
            entry.window_end = Some(at);
            entry.stage_window = true;
        }
        Ok(())
    }
    pub(in crate::domain_computation::primary_graph) fn retained_parent_publication(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        read: ParentRead,
    ) -> Result<Option<worth_relational::facade::mvcc::RelationalRequiredOutputPublication>, Denial>
    {
        charge_scan(
            execution,
            "retired parent publication",
            log_work(self.by_read.len()),
        )?;
        let Some(&slot) = self.by_read.get(&read.0) else {
            return Ok(None);
        };
        let CandidateReadSupport::Parent(parent) = &self.values[slot].support else {
            unreachable!("matched a verified parent")
        };
        Ok(parent.publication().cloned())
    }

    /// Compare the verified parent retained as `read` from its own image to
    /// `current`. A change base does not settle supersedes it at `invalidator`.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::domain_computation::primary_graph) fn requalify_retained_parent(
        &mut self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        runtime: &worth_relational::facade::runtime::RelationalRuntime,
        before: &worth_relational::facade::snapshots::SnapshotHandle,
        read: ParentRead,
        current: &worth_relational::facade::runtime::RelationalPinnedRead<
            worth_relational::facade::runtime::RelationalAppliedCandidateReadIdentity,
        >,
        invalidator: usize,
        settles: impl Fn(&dyn crate::ports::CandidateReadSupportPort) -> bool,
    ) -> Result<RetainedReadRequalification, Denial> {
        let supports = self;
        charge_scan(
            execution,
            "retained parent qualification",
            log_work(supports.by_read.len()),
        )?;
        let Some(&slot) = supports.by_read.get(&read.0) else {
            // An assembly round reset this support; nothing retained it.
            return Ok(RetainedReadRequalification::Equal);
        };
        crate::domain_computation::execution_observation::record_retained_reads_visited(1);
        let entry = &mut supports.values[slot];
        let CandidateReadSupport::Parent(parent) = &entry.support else {
            unreachable!("matched a verified parent")
        };
        match parent.changed_fact(execution, runtime, before, parent.pin(), current) {
            Ok(None) => return Ok(RetainedReadRequalification::Equal),
            Ok(Some(_)) => {}
            // Unavailable at this image: unknown. The retention is kept;
            // final support compares it strictly.
            Err(cause) if !crate::domain_computation::primary_graph::provider::application_attempt_state::candidate_read_support::is_hard_comparison_stop(&cause) => return Ok(RetainedReadRequalification::Equal),
            Err(cause) => return Err(cause),
        }
        if settles(parent.as_ref()) {
            return Ok(RetainedReadRequalification::Settled);
        }
        entry.window_end = Some(invalidator);
        Ok(RetainedReadRequalification::Superseded)
    }
}

/// Charge one pass over the retained reads.
fn charge_scan(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    subject: &'static str,
    entries: usize,
) -> Result<(), Denial> {
    let work = u64::try_from(entries)
        .map_err(|_| Denial::new(Kind::CandidateCapacityExceeded, subject))?;
    crate::domain_computation::execution_observation::record_wave_charged(work);
    execution
        .run_native_with_checkpoint(|context| {
            crate::domain_computation::primary_graph::admitted_capture::checkpoint(context, work)
        })
        .map_err(|cause| Denial::relational_read_stopped(cause.into(), subject))?
        .0
        .map_err(|cause| {
            Denial::relational_read_stopped(
                worth_execution::WorkCeilingDenial::Stopped(cause).into(),
                subject,
            )
        })
}
