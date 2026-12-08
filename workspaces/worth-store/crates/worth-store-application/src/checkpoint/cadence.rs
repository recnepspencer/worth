//! Count-first scheduling reads only bounded descriptive suffix headers.
use crate::registry::GLOBAL_REACHABILITY_JOURNAL;
use worth_store_ordered_journal::facade::{
    OrderedJournalName, GLOBAL_RELATIONAL_CANONICAL_COMMITS, RELATIONAL_BRANCH_TRANSITIONS,
    RELATIONAL_CANONICAL_COMMITS,
};
mod memo;
use super::{ApplicationHomeCheckpointDenial as Denial, ApplicationHomeCheckpointLimits as Limits};
pub(crate) use memo::CadenceMemo;
use worth_execution::ExecutionRequest;
use worth_foundational::facade::WorldDurableJournal;
use worth_store::physical_runtime::*;

#[derive(Clone, Copy, Debug)]
pub struct ApplicationHomeCheckpointJournalObservation {
    pub name: &'static str,
    pub covered: u64,
    pub head: u64,
    /// None when a trigger avoided completing this journal's byte inspection.
    pub uncovered_payload_bytes: Option<u64>,
}
pub(crate) struct CheckpointCadence {
    pub(crate) journals: [ApplicationHomeCheckpointJournalObservation; JOURNAL_COUNT],
    pub(crate) due: bool,
}
pub(crate) fn inspect(
    serving: &ServingPhysicalRuntime,
    covered: [u64; JOURNAL_COUNT],
    uncovered_wal_bytes: u64,
    limits: Limits,
    request: &ExecutionRequest<'_, '_>,
) -> Result<CheckpointCadence, Denial> {
    let reader = super::selected_source::protect_checkpoint_read(serving, request)?;
    let mut observations = names().map(|name| ApplicationHomeCheckpointJournalObservation {
        name,
        covered: 0,
        head: 0,
        uncovered_payload_bytes: None,
    });
    let mut count_due = home_trigger_due(serving, uncovered_wal_bytes, limits);
    // Check all counts before requesting any suffix header. One count
    // trigger therefore avoids byte inspection even in another journal.
    for (index, observation) in observations.iter_mut().enumerate() {
        request.consult().map_err(Denial::Execution)?;
        observation.covered = covered[index];
        let journal = serving
            .ordered_journal(name(observation.name))
            .map_err(Denial::JournalUnavailable)?;
        observation.head = journal
            .head_position_from(&reader)
            .map_err(Denial::JournalRead)?;
        let delta = observation
            .head
            .checked_sub(observation.covered)
            .ok_or(Denial::CoverageAheadOfJournal)?;
        count_due |= delta >= limits.entries().get();
    }
    if count_due {
        return Ok(CheckpointCadence {
            journals: observations,
            due: true,
        });
    }
    // Every uncovered payload byte waits in the same physical WAL tail, so
    // the byte trigger compares the total across all journals.
    let mut total = 0u64;
    for observation in &mut observations {
        let journal = serving
            .ordered_journal(name(observation.name))
            .map_err(Denial::JournalUnavailable)?;
        let mut position = observation.covered;
        let mut bytes = 0u64;
        while position < observation.head {
            position = position.checked_add(1).ok_or(Denial::SizeLimit)?;
            request
                .run_native_with_checkpoint(|context| context.checkpoint(1))
                .map_err(Denial::Execution)?
                .0
                .map_err(|stop| {
                    Denial::Execution(worth_execution::WorkCeilingDenial::Stopped(stop))
                })?;
            let entry = journal
                .describe_entry_from(&reader, request, position)
                .map_err(Denial::JournalRead)?;
            if entry.position() != position {
                return Err(Denial::JournalDescriptionMismatch);
            }
            bytes = bytes
                .checked_add(entry.payload_bytes())
                .ok_or(Denial::SizeLimit)?;
            total = total
                .checked_add(entry.payload_bytes())
                .ok_or(Denial::SizeLimit)?;
            if total >= limits.payload_bytes().get() {
                break;
            }
        }
        if position == observation.head {
            observation.uncovered_payload_bytes = Some(bytes);
        }
        if total >= limits.payload_bytes().get() {
            break;
        }
    }
    Ok(CheckpointCadence {
        journals: observations,
        due: total >= limits.payload_bytes().get(),
    })
}
/// Journals covered by a Home checkpoint, in coverage order.
const JOURNAL_NAMES: &[&str] = &[
    RELATIONAL_CANONICAL_COMMITS,
    RELATIONAL_BRANCH_TRANSITIONS,
    WorldDurableJournal::Branches.name(),
    WorldDurableJournal::Custody.name(),
    WorldDurableJournal::Occurrences.name(),
    GLOBAL_RELATIONAL_CANONICAL_COMMITS,
    GLOBAL_REACHABILITY_JOURNAL,
];
pub(super) const JOURNAL_COUNT: usize = JOURNAL_NAMES.len();

fn names() -> [&'static str; JOURNAL_COUNT] {
    std::array::from_fn(|slot| JOURNAL_NAMES[slot])
}
pub(super) fn coverage(
    native: [u64; 2],
    world: [u64; 3],
    global: u64,
    reachability: u64,
) -> [u64; JOURNAL_COUNT] {
    let mut positions = native
        .into_iter()
        .chain(world)
        .chain([global, reachability]);
    std::array::from_fn(|_| {
        positions
            .next()
            .expect("every checkpoint journal has coverage")
    })
}
/// The derived reachability journal is rebuilt from heads on reopen, so its
/// whole published prefix is always acknowledged.
pub(super) fn reachability_coverage(serving: &ServingPhysicalRuntime) -> Option<u64> {
    let name = OrderedJournalName::new(GLOBAL_REACHABILITY_JOURNAL).ok()?;
    let head = serving.ordered_journal(name).ok()?.head().ok()?;
    Some(head.map_or(0, |head| head.position()))
}

/// The request-free triggers that need no journal position at all.
fn home_trigger_due(
    serving: &ServingPhysicalRuntime,
    uncovered_wal_bytes: u64,
    limits: Limits,
) -> bool {
    // Live idempotency bindings are reclaimed only after `retention` subsequent
    // checkpoints commit. Space checkpoints across the remaining binding budget
    // by counting bindings newly admitted since the last checkpoint (regardless
    // of key issuance generation), so a finished checkpoint resets this trigger
    // without allowing earlier-issued keys or reopened saturated registries to
    // exhaust `live_limit`.
    let idempotency = serving.durability_observation().idempotency_policy();
    let live_limit = u64::from(idempotency.live_binding_limit().get().get());
    let retention = idempotency.retention().get().get();
    let (live_bindings, admitted_since_checkpoint) = serving.idempotency_binding_counts();
    let remaining_bindings = live_limit.saturating_sub(live_bindings);
    let generation_budget = (remaining_bindings / retention.saturating_add(1)).max(1);
    // Physical WAL bytes grow several times faster than journal payload, so
    // the WAL written since the last completed checkpoint has its own bound.
    admitted_since_checkpoint >= generation_budget
        || serving.physical_retention_checkpoint_due()
        || uncovered_wal_bytes >= limits.effective_wal_bytes(serving.storage_budget())
}
fn name(name: &'static str) -> OrderedJournalName {
    OrderedJournalName::new(name).expect("closed checkpoint journal")
}
