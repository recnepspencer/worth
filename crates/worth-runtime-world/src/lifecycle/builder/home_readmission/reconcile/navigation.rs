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
) -> Result<
    (
        ProductBranchObservation,
        Recorded,
        worth_signal::facade::branch::AdmittedSignalBranchBasis,
    ),
    Denial,
>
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
    let target_signal = target.basis().signal_basis().clone();
    let before_native = installed
        .descriptors
        .get(expected)
        .ok_or(Denial::MissingPredecessor)?;
    let target_native = installed
        .descriptors
        .original(&selected.commit)
        .ok_or(Denial::MissingPredecessor)?;
    if before_native.descriptor().reference().target()
        == target_native.descriptor().reference().target()
    {
        let observation = root.install_readmitted_navigation(
            before,
            target,
            before.basis().relational_basis().clone(),
        )?;
        return Ok((observation, before_native.clone(), target_signal));
    }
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
    Ok((observation, after, target_signal))
}

/// The Relational state a step from the first commit to the second
/// installed, when recovery still holds both and the step.
pub(super) fn navigated_state(
    step: &WorldNavigationRecord,
    descriptors: &Descriptors,
    authority: &RecoveredRelationalRuntimeAuthority,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
) -> Result<Option<Recorded>, Denial> {
    let (Some(before), Some(target)) = (
        descriptors.get(&step.expected),
        descriptors.original(&step.selected.commit),
    ) else {
        return Ok(None);
    };
    if before.descriptor().reference().target() == target.descriptor().reference().target() {
        return Ok(Some(before.clone()));
    }
    authority
        .recorded_navigation_successor(execution, before, target)
        .map_err(Denial::NativeRecorded)
}

/// Recover audit attribution from the movement record, including stopped steps
/// that World has just completed and steps whose commits were later disposed.
pub(super) fn readmit_audit<D, I, E, Ctx, T>(
    root: &RuntimeWorldOwnerRoot<D, I, E, Ctx, T>,
    recovered: &crate::durability::WorldRecoveredJournalState,
) where
    D: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    let mut audits = root
        .state
        .recovered_navigation_audits
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    audits.extend(recovered.navigations.values().filter_map(|(record, _)| {
        let crate::durability::WorldRecord::Navigated(step) = &record.record else {
            return None;
        };
        Some(crate::lifecycle::RecoveredNavigationAudit {
            principal: step.principal.clone()?,
            branch: step.selected.branch.name().to_owned(),
            incarnation: step.selected.incarnation.ordinal(),
            revision: step.selected.generation.get(),
            rewound: step.selected.commit.ordinal() < step.expected.commit.ordinal(),
        })
    }));
}
