//! Reset the event-driven wakes of the installed clock lane.
use std::collections::BTreeSet;

use worth_execution::{ExecutionRequest, MapKernelContext};
use worth_relational::facade::publication::PatchStreamPosition;
use worth_signal::facade::{
    ClockTick, TemporalCondition, TemporalWakeId, TemporalWakeRetirementReason,
};

use super::clock_lane::BridgeManagedTemporalIntentRecord;
use super::{
    clock_observation::{
        classify_observation, sampling_mode_mismatch, validate_observation_source,
        ObservationAdmission,
    },
    BridgeManagedClockLane, BridgeManagedClockObservationParts, BridgeManagedDueWake,
    BridgeManagedTemporalDenial,
};
use crate::conditional_execution::BridgeConditionalExecutionView;
use crate::relational_source::identity_parts::RelationalBridgeRecordIdentityParts;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct BridgeTemporalEventResetReport {
    pub rearmed_wakes: usize,
    pub suppressed_throttle_events: usize,
    pub expired_stale_after_nodes: usize,
}

impl BridgeConditionalExecutionView<'_> {
    /// Apply a fresh input event before promoting due work at this observation.
    /// A retained publication position makes retries of the same event idempotent.
    pub fn notify_managed_input_change(
        &self,
        execution: ExecutionRequest<'_, '_>,
        observation: &BridgeManagedClockObservationParts<'_>,
        position: Option<PatchStreamPosition>,
        mut touches: impl FnMut(RelationalBridgeRecordIdentityParts) -> bool,
        mut may_rearm: impl FnMut(RelationalBridgeRecordIdentityParts) -> bool,
    ) -> Result<BridgeTemporalEventResetReport, BridgeManagedTemporalDenial> {
        if observation.binding.lease.sampler.is_some() {
            return Err(sampling_mode_mismatch());
        }
        validate_observation_source(observation)?;
        let cell = self.admit_managed_clock_lane(observation.binding)?;
        let mut lane = super::lock_lane(&cell)?;
        super::lifecycle::require_clock_lane(&lane, observation.binding)?;
        if matches!(
            classify_observation(
                lane.last_observation(),
                observation.sequence,
                observation.observed_coordinate,
            ),
            ObservationAdmission::Stale | ObservationAdmission::Reordered
        ) {
            return Ok(BridgeTemporalEventResetReport::default());
        }
        let (result, _) = execution
            .run_native_with_checkpoint(|control| {
                let mut fixed_input_changed = false;
                for record in lane.lowering.fixed_input_records() {
                    checkpoint(control)?;
                    if touches(record) {
                        fixed_input_changed = true;
                        break;
                    }
                }
                lane.notify_input_change(
                    control,
                    observation.observed_coordinate,
                    position,
                    |record| (fixed_input_changed || touches(record)) && may_rearm(record),
                )
            })
            .map_err(BridgeManagedTemporalDenial::execution_denied)?;
        result
    }

    pub fn managed_due_wake_was_rearmed(
        &self,
        binding: &super::BridgeManagedClockBinding,
        wake: &BridgeManagedDueWake,
    ) -> bool {
        if wake.binding_identity() != binding.binding_identity() {
            return false;
        }
        self.admit_managed_clock_lane(binding)
            .and_then(|cell| {
                let lane = super::lock_lane(&cell)?;
                Ok(lane
                    .intents
                    .get(wake.intent_identity())
                    .is_some_and(|intent| {
                        intent.event_observed
                            && intent.revision == wake.revision()
                            && intent.wake_id != Some(wake.signal_wake_id)
                    }))
            })
            .unwrap_or(false)
    }

    /// Carry live deadlines to the fresh evaluation lane for a successor
    /// snapshot. Only the same durable intent revision can inherit its event.
    /// Signal subscriptions of the predecessor follow the successor.
    /// The caller supplies promoted wakes that still await application re-entry.
    pub fn inherit_managed_input_changes<'wake>(
        &self,
        execution: ExecutionRequest<'_, '_>,
        predecessor: &super::BridgeManagedClockBinding,
        successor: &super::BridgeManagedClockBinding,
        unsettled_wakes: impl IntoIterator<Item = &'wake BridgeManagedDueWake>,
    ) -> Result<(), BridgeManagedTemporalDenial> {
        let from = self.admit_managed_clock_lane(predecessor)?;
        let to = self.admit_managed_clock_lane(successor)?;
        if predecessor.binding_identity() == successor.binding_identity() {
            return Ok(());
        }
        // All two-lane operations acquire the bindings in identity order.
        let (from, mut to) = if predecessor.binding_identity() < successor.binding_identity() {
            (super::lock_lane(&from)?, super::lock_lane(&to)?)
        } else {
            let to = super::lock_lane(&to)?;
            (super::lock_lane(&from)?, to)
        };
        super::lifecycle::require_clock_lane(&from, predecessor)?;
        super::lifecycle::require_clock_lane(&to, successor)?;
        if to.last_observation().is_some()
            || predecessor.timeline_identity() != successor.timeline_identity()
            || predecessor.source_identity() != successor.source_identity()
            || from.lowering.contract().identity() != to.lowering.contract().identity()
        {
            return Err(BridgeManagedTemporalDenial::new(
                super::BridgeManagedTemporalDenialKind::InvalidContract,
                "temporal input events require the same definition and a fresh successor clock",
            ));
        }
        let (result, _) = execution
            .run_native_with_checkpoint(|control| {
                let mut unsettled = BTreeSet::new();
                for wake in unsettled_wakes {
                    checkpoint(control)?;
                    if wake.binding_identity() == predecessor.binding_identity()
                        && from.retains_own_due_wake(wake)
                    {
                        unsettled.insert(wake.signal_wake_id);
                    }
                }
                to.inherit_input_changes(&from, &unsettled, control)
            })
            .map_err(BridgeManagedTemporalDenial::execution_denied)?;
        result?;
        predecessor.lease.hand_observations_to(&successor.lease);
        Ok(())
    }

    pub fn managed_clock_has_event_driven_wakes(
        &self,
        binding: &super::BridgeManagedClockBinding,
    ) -> Result<bool, BridgeManagedTemporalDenial> {
        let cell = self.admit_managed_clock_lane(binding)?;
        let lane = super::lock_lane(&cell)?;
        super::lifecycle::require_clock_lane(&lane, binding)?;
        Ok(lane.has_event_driven_wakes())
    }
}

impl BridgeManagedClockLane {
    pub(super) fn has_event_driven_wakes(&self) -> bool {
        self.intents.values().any(|intent| {
            matches!(
                intent.schedule.condition(),
                TemporalCondition::Debounce(_)
                    | TemporalCondition::Throttle(_)
                    | TemporalCondition::StaleAfter(_)
            )
        })
    }

    fn inherit_input_changes(
        &mut self,
        from: &Self,
        unsettled_wakes: &BTreeSet<TemporalWakeId>,
        control: &mut MapKernelContext<'_, '_>,
    ) -> Result<(), BridgeManagedTemporalDenial> {
        for (identity, previous) in &from.intents {
            checkpoint(control)?;
            if !previous.event_observed
                || !self.intents.get(identity).is_some_and(|current| {
                    current.revision == previous.revision
                        && current.schedule == previous.schedule
                        && current.idempotency_identity == previous.idempotency_identity
                        && current.source_record_identity == previous.source_record_identity
                })
            {
                continue;
            }
            let unsettled = previous
                .wake_id
                .is_some_and(|wake| unsettled_wakes.contains(&wake));
            if previous.wake_promoted && !unsettled {
                self.inherit_promoted_wake(identity, previous.due_coordinate)?;
            } else {
                self.rearm_event_wake(identity, ClockTick::new(previous.due_coordinate))?;
            }
            let current = self.intents.get_mut(identity).ok_or_else(missing_intent)?;
            current.event_observed = true;
            current.event_position = previous.event_position;
        }
        Ok(())
    }

    // O(active intents + affected intents × log(active intents)); each intent owns its
    // publication watermark and the edge for its current throttle window.
    pub(super) fn notify_input_change(
        &mut self,
        control: &mut MapKernelContext<'_, '_>,
        observed_at: u64,
        position: Option<PatchStreamPosition>,
        mut touches: impl FnMut(RelationalBridgeRecordIdentityParts) -> bool,
    ) -> Result<BridgeTemporalEventResetReport, BridgeManagedTemporalDenial> {
        let mut report = BridgeTemporalEventResetReport::default();
        let observed = ClockTick::new(observed_at);
        // Visit the bounded lane in place. Drop each record borrow before moving
        // Signal so a refusal leaves its original wake and watermark retryable.
        let mut previous = None;
        loop {
            use std::ops::Bound::{Excluded, Unbounded};
            let mut next = None;
            for (identity, intent) in self
                .intents
                .range((previous.as_ref().map_or(Unbounded, Excluded), Unbounded))
            {
                checkpoint(control)?;
                if let Some(change) = event_deadline(intent, observed)
                    && position.is_none_or(|position| Some(position) > intent.event_position)
                    && touches(intent.source_record_identity)
                {
                    next = Some((identity.clone(), change));
                    break;
                }
            }
            let Some((identity, change)) = next else {
                break;
            };
            match change {
                EventDeadline::Rearm(due, expired) => {
                    report.rearmed_wakes += usize::from(self.rearm_event_wake(&identity, due)?);
                    report.expired_stale_after_nodes += usize::from(expired);
                }
                EventDeadline::ThrottleSuppressed => report.suppressed_throttle_events += 1,
                EventDeadline::ThrottleDue => {}
            }
            let intent = self.intents.get_mut(&identity).ok_or_else(missing_intent)?;
            intent.event_observed = true;
            if position.is_some() {
                intent.event_position = position;
            }
            previous = Some(identity);
        }
        Ok(report)
    }

    fn rearm_event_wake(
        &mut self,
        identity: &super::BridgeManagedTemporalIntentIdentity,
        due: ClockTick,
    ) -> Result<bool, BridgeManagedTemporalDenial> {
        let intent = self.intents.get(identity).ok_or_else(missing_intent)?;
        if due.get() == intent.due_coordinate && !intent.wake_promoted {
            return Ok(false);
        }
        let old_wake = intent.wake_id;
        let condition = intent.schedule.condition().clone();
        self.begin_effect()?;
        let wake = self.replace_signal_wake(old_wake, condition, due)?;
        self.after_signal_before_publication()?;
        if let Some(old_wake) = old_wake {
            self.wake_to_intent.remove(&old_wake);
        }
        self.wake_to_intent.insert(wake, identity.clone());
        let intent = self.intents.get_mut(identity).ok_or_else(missing_intent)?;
        intent.wake_id = Some(wake);
        intent.due_coordinate = due.get();
        intent.wake_promoted = false;
        self.finish_effect();
        Ok(true)
    }

    fn inherit_promoted_wake(
        &mut self,
        identity: &super::BridgeManagedTemporalIntentIdentity,
        due: u64,
    ) -> Result<(), BridgeManagedTemporalDenial> {
        let wake = self
            .intents
            .get(identity)
            .ok_or_else(missing_intent)?
            .wake_id;
        if let Some(wake) = wake {
            self.begin_effect()?;
            self.retire_signal_wake(wake, TemporalWakeRetirementReason::Cancelled)?;
            self.after_signal_before_publication()?;
            self.wake_to_intent.remove(&wake);
        }
        let intent = self.intents.get_mut(identity).ok_or_else(missing_intent)?;
        intent.wake_id = None;
        intent.due_coordinate = due;
        intent.wake_promoted = true;
        if wake.is_some() {
            self.finish_effect();
        }
        Ok(())
    }
}

fn checkpoint(control: &mut MapKernelContext<'_, '_>) -> Result<(), BridgeManagedTemporalDenial> {
    let result = if control.has_accounting() {
        control.checkpoint(1)
    } else {
        control.poll()
    };
    result.map_err(BridgeManagedTemporalDenial::execution_denied)
}

fn missing_intent() -> BridgeManagedTemporalDenial {
    BridgeManagedTemporalDenial::new(
        super::BridgeManagedTemporalDenialKind::InvalidContract,
        "event wake has no active temporal intent",
    )
}

enum EventDeadline {
    Rearm(ClockTick, bool),
    ThrottleSuppressed,
    ThrottleDue,
}

fn event_deadline(
    intent: &BridgeManagedTemporalIntentRecord,
    observed: ClockTick,
) -> Option<EventDeadline> {
    let schedule = &intent.schedule;
    let due = intent.due_coordinate;
    let condition = schedule.condition();
    match condition {
        TemporalCondition::Debounce(_) => Some(EventDeadline::Rearm(
            condition.first_due_tick(observed),
            false,
        )),
        TemporalCondition::StaleAfter(_) => Some(EventDeadline::Rearm(
            condition.first_due_tick(observed),
            due <= observed.get(),
        )),
        TemporalCondition::Throttle(throttle) => {
            let leading = throttle.is_leading_edge();
            let end = if leading {
                due.saturating_add(throttle.window().get())
            } else {
                due
            };
            Some(
                if !intent.event_observed || (intent.wake_promoted && observed.get() >= end) {
                    let edge = if leading {
                        observed
                    } else {
                        condition.first_due_tick(observed)
                    };
                    EventDeadline::Rearm(edge, false)
                } else if observed.get() < end {
                    EventDeadline::ThrottleSuppressed
                } else {
                    EventDeadline::ThrottleDue
                },
            )
        }
        _ => None,
    }
}
