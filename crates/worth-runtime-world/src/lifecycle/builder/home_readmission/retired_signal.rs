//! Finish a disposed World retirement whose Signal effect did not land.
use crate::durability::{WorldReadmissionDenial as Denial, WorldRecoveredJournalState};
use crate::lifecycle::{RuntimeWorldAuthoredSignalAttachment, WorldSignalRetirementDenial};
use worth_execution::{ExecutionRequest, ExecutionRequestArrayBuilder};
use worth_runtime_bridge::facade::BridgeAuthoredBranchRetirementDenial;
use worth_signal::facade::{
    branch::{SignalBranchBasisObservationDenial, SignalBranchRetirementDenial},
    durability::{SignalDurableRetirementDenial, SignalDurableSourceDenial},
};

pub(super) fn retire_disposed_signal_branches<D, I, E, Ctx, T>(
    owner: &RuntimeWorldAuthoredSignalAttachment<D, I, E, Ctx, T>,
    recovered: &WorldRecoveredJournalState,
    request: &ExecutionRequest<'_, '_>,
) -> Result<(), Denial>
where
    D: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    let source = owner.source_port();
    if recovered.retired_branches.is_empty() {
        return Ok(());
    }
    let backing =
        |cause| Denial::Medium(crate::durability::WorldDurableMediumDenial::Backing(cause));
    let mut records = ExecutionRequestArrayBuilder::allocate(*request, recovered.created.len())
        .map_err(backing)?;
    for record in recovered.created.values() {
        records.push(record).map_err(backing)?;
    }
    let records = records.seal().map_err(backing)?;
    // A descendant's creation comes later. Release its cell first.
    for record in records.iter().rev() {
        let created = record.created();
        let Some(retired) = recovered
            .retired_branches
            .get(&created.intent.destination.incarnation)
        else {
            continue;
        };
        if !matches!(
            created.intent.signal,
            crate::branch::SignalBranchCreationPlan::ForkExact { .. }
        ) || retired.is_archived()
            || !recovered
                .retired_history
                .contains_key(&retired.head().commit)
            || !recovered
                .retired_history
                .contains_key(&created.intent.destination.commit)
        {
            continue;
        }
        let branch = created.components.signal.point().descriptor().branch();
        let descriptor = match source.observe(branch) {
            Ok(descriptor) => descriptor,
            Err(SignalDurableSourceDenial::Observation(
                SignalBranchBasisObservationDenial::UnknownBranch { .. },
            )) => continue,
            Err(cause) => {
                return Err(retirement_denial(WorldSignalRetirementDenial::Source(
                    cause,
                )))
            }
        };
        let expected = source
            .readmit_descriptor(&descriptor)
            .map_err(|cause| retirement_denial(WorldSignalRetirementDenial::Source(cause)))?;
        if let Err(cause) = owner.retire_selected_branch(request, expected) {
            if !has_remaining_holders(&cause) {
                return Err(retirement_denial(cause));
            }
        }
    }
    Ok(())
}

fn has_remaining_holders(cause: &WorldSignalRetirementDenial) -> bool {
    let signal = match cause {
        WorldSignalRetirementDenial::Signal(cause) => cause,
        WorldSignalRetirementDenial::Bridge(cause) => match cause.as_ref() {
            BridgeAuthoredBranchRetirementDenial::Signal(cause) => cause,
            BridgeAuthoredBranchRetirementDenial::Projection(_) => return false,
        },
        _ => return false,
    };
    matches!(
        signal.as_ref(),
        SignalDurableRetirementDenial::Retirement(
            SignalBranchRetirementDenial::LiveChildren { .. }
                | SignalBranchRetirementDenial::RetainedComponentBasis { .. }
                | SignalBranchRetirementDenial::RetainedAdmittedBasis { .. }
                | SignalBranchRetirementDenial::SharedAdmittedBasis { .. }
        )
    )
}

fn retirement_denial(cause: WorldSignalRetirementDenial) -> Denial {
    Denial::SignalRetirement(Box::new(cause))
}
