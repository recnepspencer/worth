//! A journaled workspace step readmits at its exact generation, bound to the
//! Relational branch state the step installed.
//!
//! The journal records the step before Relational moves. When recovery holds
//! no Relational navigation for it, the process stopped in between: the step
//! is completed now, from exactly the Relational head it left. Relational's
//! generation only advances, so a branch still at that head never took it.
use super::{find, Denial, Descriptors, Observations};
use crate::branch::ProductBranchObservation;
use crate::durability::WorldNavigationRecord;
use crate::lifecycle::owner::RuntimeWorldOwnerRoot;
use std::collections::BTreeMap;
use worth_foundational::facade::DurableCompositeCommitIdentity;
use worth_relational::facade::{
    branch::RecordedRelationalComponentReference as Recorded,
    durability::RecoveredRelationalRuntimeAuthority, runtime::RelationalRuntime,
};

/// The references reinstalled so far.
pub(super) struct Installed<'a> {
    pub(super) observations: &'a Observations,
    pub(super) descriptors: &'a Descriptors,
    pub(super) ancestors:
        &'a BTreeMap<DurableCompositeCommitIdentity, (ProductBranchObservation, usize)>,
}

pub(super) fn install<D, I, E, Ctx, T>(
    root: &RuntimeWorldOwnerRoot<D, I, E, Ctx, T>,
    navigation: &WorldNavigationRecord,
    installed: &Installed<'_>,
    native: &RelationalRuntime,
    authority: &RecoveredRelationalRuntimeAuthority,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
) -> Result<(ProductBranchObservation, Recorded), Denial>
where
    D: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    let (expected, selected) = (&navigation.expected, &navigation.selected);
    let before = find(installed.observations, expected)?;
    let target = installed
        .ancestors
        .get(&selected.commit)
        .filter(|(_, distance)| *distance == 0)
        .map(|(observation, _)| observation)
        .ok_or(Denial::MissingPredecessor)?;
    let [Some(before_native), Some(target_native)] =
        [expected.commit, selected.commit].map(|commit| installed.descriptors.get(&commit))
    else {
        return Err(Denial::MissingPredecessor);
    };
    let recorded = authority
        .recorded_navigation_successor(execution, before_native, target_native)
        .map_err(Denial::NativeRecorded)?;
    let (relational, after) = match recorded {
        Some(after) => {
            let basis = authority
                .admit_recorded_component(execution, native, &after)
                .map_err(|cause| Denial::NativeComponent(Box::new(cause)))?;
            (basis.into_basis(), after)
        }
        None => {
            let services = root.state.relational_services();
            let moved = services
                .lifecycle_port()
                .navigate_branch(
                    execution,
                    before.basis().relational_basis(),
                    target.basis().relational_basis(),
                )
                .map_err(|_| Denial::NativeReadmissionRequired)?;
            let after = services
                .basis_port()
                .export_recorded_retained_component(execution, &moved)
                .map_err(Denial::NativeRecorded)?;
            (moved, after)
        }
    };
    let observation = root.install_readmitted_navigation(before, target, relational)?;
    Ok((observation, after))
}

/// The Relational state a step from the first commit to the second
/// installed, when recovery still holds both and the step.
pub(super) fn navigated_state(
    (expected, selected): (
        DurableCompositeCommitIdentity,
        DurableCompositeCommitIdentity,
    ),
    descriptors: &Descriptors,
    authority: &RecoveredRelationalRuntimeAuthority,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
) -> Result<Option<Recorded>, Denial> {
    let (Some(before), Some(target)) = (descriptors.get(&expected), descriptors.get(&selected))
    else {
        return Ok(None);
    };
    authority
        .recorded_navigation_successor(execution, before, target)
        .map_err(Denial::NativeRecorded)
}
