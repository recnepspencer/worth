use crate::physical_runtime::PhysicalDispatchCompletion;

use crate::physical_runtime::work::{PhysicalExecutorDispatch, PhysicalWorkSettlement};
use crate::physical_runtime::PhysicalWorkCompletionPosture;

use super::PhysicalRecoveryCoordination;

/// Settles one dispatched recovery command: its causality is recorded and
/// its effect activity and capacity are released before this returns.
pub(super) fn settle(
    coordination: &PhysicalRecoveryCoordination,
    dispatch: PhysicalExecutorDispatch,
) {
    let settlement = PhysicalWorkSettlement::settle(dispatch);
    let (settled, _revocation, effect_activity, _residency) = settlement.into_parts();
    coordination.submission.record_settled_causality(&settled);
    drop(settled);
    drop(effect_activity);
}

pub(super) fn completion_posture(
    outcome: &PhysicalDispatchCompletion,
) -> PhysicalWorkCompletionPosture {
    if matches!(outcome, PhysicalDispatchCompletion::Bound) {
        PhysicalWorkCompletionPosture::Bound
    } else {
        PhysicalWorkCompletionPosture::Contradicted
    }
}
