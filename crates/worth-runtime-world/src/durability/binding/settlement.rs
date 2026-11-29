//! Settlement of one original journal subject under the caller's request.
use super::WorldDurablePublicationStop as Stop;
use super::{WorldCommittedPublication, WorldDurableArtifact, WorldDurableMediumBinding};
use std::sync::Arc;
use worth_execution::{ExecutionRequest, ExecutionStop};

#[derive(Debug)]
pub(crate) enum WorldDurableSettlementStop {
    Publication(Stop),
    /// The medium had already accepted the subject and can still commit it.
    PendingRequest(ExecutionStop),
}

impl WorldDurableMediumBinding {
    pub(crate) fn publish_until_settled(
        self: &Arc<Self>,
        subject: &WorldDurableArtifact,
        execution: &ExecutionRequest<'_, '_>,
        planned_leg_stopped: Option<&dyn Fn() -> bool>,
    ) -> Result<WorldCommittedPublication, WorldDurableSettlementStop> {
        use WorldDurableSettlementStop as Settlement;
        let mut pending = false;
        loop {
            match self.publish(subject, execution) {
                Ok(committed) => return Ok(committed),
                Err(Stop::Pending) => {
                    pending = true;
                    execution.consult().map_err(Settlement::PendingRequest)?;
                    if planned_leg_stopped.is_some_and(|stopped| stopped()) {
                        return Err(Settlement::Publication(Stop::Unresolved));
                    }
                }
                Err(Stop::Busy) if planned_leg_stopped.is_some() => {
                    let stopped = planned_leg_stopped.expect("planned leg stops are supplied");
                    execution.consult().map_err(Settlement::PendingRequest)?;
                    if stopped() {
                        let stop = if pending {
                            Stop::Unresolved
                        } else {
                            Stop::Busy
                        };
                        return Err(Settlement::Publication(stop));
                    }
                }
                Err(Stop::Busy) if pending => {
                    return Err(Settlement::Publication(Stop::Unresolved));
                }
                Err(stop) => return Err(Settlement::Publication(stop)),
            }
            std::thread::yield_now();
        }
    }
}
