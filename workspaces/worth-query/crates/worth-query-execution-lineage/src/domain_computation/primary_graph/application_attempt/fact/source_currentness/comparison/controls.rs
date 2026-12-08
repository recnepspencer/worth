//! Re-observe retained external authorities at the committed basis and the selected image.
use super::super::super::persistent_group::{PersistentGroupAnswer, PersistentGroupRead};
use super::super::super::{ManagedSourceRead, SourceReadAuthorization};
use super::*;
use worth_relational::facade::{runtime::RelationalRuntime, snapshots::SnapshotHandle};

pub(super) fn compare_authorization(
    observation: &SourceReadAuthorization,
    image: &FactReadImage<'_>,
    execution: &ExecutionRequest<'_, '_>,
) -> Result<bool, Failure> {
    let FactReadImage {
        runtime,
        before: snapshot,
        applied,
    } = *image;
    if let Some(pin) = applied
        && observation.applied_candidate().is_some()
    {
        return observation
            .supports_final_candidate(execution, runtime, snapshot, pin)
            .map_err(attempt_failure);
    }
    observation
        .validate_current(runtime, execution, snapshot)
        .map_err(Failure::OutputObservation)?;
    let Some(pin) = applied else {
        return Ok(true);
    };
    let before = runtime
        .read_truth()
        .project_snapshot(snapshot)
        .ok_or(Failure::Unavailable)?;
    observation
        .permission_equal_between(execution, &before, &pin.project_candidate())
        .map_err(attempt_failure)
}
pub(super) fn compare_managed_index(
    observation: &ManagedSourceRead,
    image: &FactReadImage<'_>,
    execution: &ExecutionRequest<'_, '_>,
) -> Result<bool, Failure> {
    let FactReadImage {
        runtime,
        before: snapshot,
        applied,
    } = *image;
    if let Some(pin) = applied
        && observation.key().applied_prefix
    {
        return Ok(observation
            .applied_alignment()
            .is_some_and(|alignment| alignment.unchanged_at(pin.candidate_identity()))
            && observation
                .authorization()
                .supports_final_candidate(execution, runtime, snapshot, pin)
                .map_err(attempt_failure)?);
    }
    let current = observation.remains_equal(runtime, execution, snapshot)?;
    match applied {
        Some(pin) if observation.key().previous_output => {
            let before = runtime
                .read_truth()
                .project_snapshot(snapshot)
                .ok_or(Failure::Unavailable)?;
            Ok(current
                && observation
                    .authorization()
                    .permission_equal_between(execution, &before, &pin.project_candidate())
                    .map_err(attempt_failure)?)
        }
        Some(pin) => {
            let Some(alignment) = observation.applied_alignment() else {
                return Ok(false);
            };
            if !current || !alignment.unchanged_at(pin.candidate_identity()) {
                return Ok(false);
            }
            let before = runtime
                .read_truth()
                .project_snapshot(snapshot)
                .ok_or(Failure::Unavailable)?;
            observation
                .authorization()
                .permission_equal_between(execution, &before, &pin.project_candidate())
                .map_err(attempt_failure)
        }
        None => Ok(current),
    }
}
pub(super) fn compare_group(
    read: &PersistentGroupRead,
    answer: &PersistentGroupAnswer,
    image: &FactReadImage<'_>,
    execution: &ExecutionRequest<'_, '_>,
    pair: Option<&CoupledImages<'_>>,
) -> Result<bool, Stop> {
    let FactReadImage {
        runtime,
        before,
        applied,
    } = *image;
    if !read
        .remains_equal(answer, runtime, before)
        .map_err(|_| Failure::Unavailable)?
    {
        return Ok(false);
    }
    if applied.is_none() {
        return Ok(true);
    }
    // Claims in the observed scheme refuse at append. Its answer rests on
    // the committed index and on the exact member records at this image.
    let committed = FactReadImage {
        applied: None,
        ..*image
    };
    for entity in read
        .rested_members(answer, runtime, before)
        .map_err(|_| Failure::Unavailable)?
        .unwrap_or_default()
    {
        let equal = if let Some(pair) = pair {
            pair.entity(execution, entity).map_err(Stop::Support)?
        } else {
            let original = committed
                .live_kind(execution, entity)
                .map_err(Failure::Execution)?;
            let current = image
                .live_kind(execution, entity)
                .map_err(Failure::Execution)?;
            original.is_some() && original == current
        };
        if !equal {
            return Ok(false);
        }
    }
    Ok(true)
}

pub(super) fn paired_managed_index(
    fact: &WorthQueryApplicationObservedFact,
    observation: &ManagedSourceRead,
    execution: &ExecutionRequest<'_, '_>,
    runtime: &RelationalRuntime,
    before: &SnapshotHandle,
    pair: &CoupledImages<'_>,
) -> Result<bool, Denial> {
    if observation.key().applied_prefix {
        return Ok(observation
            .applied_alignment()
            .is_some_and(|alignment| alignment.unchanged_at(pair.complete.candidate_identity()))
            && observation.authorization().supports_final_candidate(
                execution,
                runtime,
                before,
                pair.complete,
            )?);
    }
    let unchanged = if observation.key().previous_output {
        true
    } else {
        observation.applied_alignment().is_some_and(|alignment| {
            alignment.unchanged_between(
                pair.after_own.candidate_identity(),
                pair.complete.candidate_identity(),
            )
        })
    };
    if !unchanged {
        return Ok(false);
    }
    // Neither the writer's own effect nor any prior member may change the
    // conventional permission granted at the committed basis.
    Ok(
        fact.remains_equal_in_image(runtime, execution, before, None)?
            && observation.authorization().permission_equal_between(
                execution,
                &runtime
                    .read_truth()
                    .project_snapshot(before)
                    .ok_or_else(super::super::super::effect_support::unavailable)?,
                &pair.complete.project_candidate(),
            )?,
    )
}
