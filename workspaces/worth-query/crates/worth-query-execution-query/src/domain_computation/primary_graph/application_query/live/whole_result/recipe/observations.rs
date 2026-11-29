//! Retain exact evidence under its canonical dependency identity.
use super::*;
use crate::domain_computation::primary_graph::application_attempt::fact::dependency_key::WorthQueryApplicationFactStorageKey;

// The retained fact owner already defines the complete storage identity. Match
// duplicate observations by full equality within those identity groups.
pub(super) fn retain_unique_observations(
    execution: &ExecutionRequest<'_, '_>,
    request: &WorthQueryRequestScope,
    facts: Vec<Fact>,
) -> Result<Vec<Fact>, FootprintStop> {
    if facts.len() < 2 {
        return Ok(facts);
    }
    let scratch = SourceFactsAllocation::open(execution).map_err(map_cause)?;
    let mut keys = scratch_slots(&scratch, execution, facts.len())?;
    for (ordinal, fact) in facts.iter().enumerate() {
        check_interruption(request)?;
        let bytes = fact
            .dependency_locator_byte_bound()
            .ok_or(FootprintStop::Execution(Cause::ChargedBytesOverflow))?;
        scratch.claim(execution, bytes).map_err(map_cause)?;
        SourceFactsAllocation::work(execution, bytes / 16 + 1).map_err(map_cause)?;
        keys.push((fact.dependency_key(), ordinal));
    }
    let mut keep = scratch_slots(&scratch, execution, facts.len())?;
    keep.resize(facts.len(), true);
    let sorting = (keys.len() as u64)
        .checked_mul(u64::from(usize::BITS - keys.len().leading_zeros()))
        .ok_or(FootprintStop::Execution(Cause::WorkCounterOverflow))?;
    SourceFactsAllocation::work(execution, sorting).map_err(map_cause)?;
    retain_first_observations(facts, keys, keep, || check_interruption(request))
}

pub(super) fn retain_first_observations(
    mut facts: Vec<Fact>,
    mut keys: Vec<(WorthQueryApplicationFactStorageKey, usize)>,
    mut keep: Vec<bool>,
    checkpoint: impl FnOnce() -> Result<(), FootprintStop>,
) -> Result<Vec<Fact>, FootprintStop> {
    keys.sort_unstable();
    keys.dedup_by(|(right_key, right), (left_key, left)| {
        let duplicate = right_key == left_key && facts[*right] == facts[*left];
        keep[*right] = !duplicate;
        duplicate
    });
    checkpoint()?;
    let mut retained = keep.into_iter();
    facts.retain(|_| {
        retained
            .next()
            .expect("one retained flag per source observation")
    });
    Ok(facts)
}

fn scratch_slots<T>(
    scratch: &SourceFactsAllocation,
    execution: &ExecutionRequest<'_, '_>,
    count: usize,
) -> Result<Vec<T>, FootprintStop> {
    scratch
        .claim_slice::<T>(execution, count)
        .map_err(map_cause)?;
    let mut slots = Vec::new();
    slots
        .try_reserve_exact(count)
        .map_err(|_| map_cause(Cause::AllocationFailed))?;
    Ok(slots)
}
