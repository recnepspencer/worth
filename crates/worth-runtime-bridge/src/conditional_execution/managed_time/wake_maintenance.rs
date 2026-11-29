use worth_signal::facade::{IntervalWakeRegeneration, TemporalRetiredWakeCompactionReport};

use super::*;
use crate::conditional_execution::execution_view::BridgeConditionalExecutionView;

impl BridgeConditionalExecutionView<'_> {
    pub fn regenerate_managed_interval_wake(
        &self,
        binding: &BridgeManagedClockBinding,
        wake: &BridgeManagedDueWake,
    ) -> Result<IntervalWakeRegeneration, BridgeManagedTemporalDenial> {
        self.regenerate_interval(binding, wake, None)
    }

    /// Advances the derived wake after the authoritative occurrence row commits.
    /// The row's successor coordinate must agree with Signal's native cadence.
    pub fn regenerate_committed_interval_wake(
        &self,
        wake: &BridgeManagedDueWake,
        successor: BridgeManagedTemporalIntentReconciliationParts<'_>,
    ) -> Result<IntervalWakeRegeneration, BridgeManagedTemporalDenial> {
        self.regenerate_interval(successor.binding, wake, Some(successor))
    }

    fn regenerate_interval(
        &self,
        binding: &BridgeManagedClockBinding,
        wake: &BridgeManagedDueWake,
        committed: Option<BridgeManagedTemporalIntentReconciliationParts<'_>>,
    ) -> Result<IntervalWakeRegeneration, BridgeManagedTemporalDenial> {
        let cell = self.admit_managed_clock_lane(binding)?;
        let mut lane = lock_lane(&cell)?;
        lifecycle::require_clock_lane(&lane, binding)?;

        if wake.binding_identity != binding.binding_identity || !lane.retains_own_due_wake(wake) {
            return Err(BridgeManagedTemporalDenial::new(
                BridgeManagedTemporalDenialKind::InvalidContract,
                "interval regeneration requires the current due wake of the supplied clock",
            ));
        }

        if let Some(parts) = &committed {
            let current = &lane.intents[&wake.intent_identity];
            let observed = lane
                .last_observation()
                .map_or(0, |(_, coordinate)| coordinate);
            let next_due = current
                .schedule
                .interval_successor(wake.due_coordinate, observed)?;
            super::contract::validate_identity(
                &parts.idempotency_identity,
                "temporal intent idempotency",
            )?;
            if parts.identity != wake.intent_identity
                || parts.source_record_identity != wake.source_record_identity
                || Some(parts.revision) != wake.revision.checked_add(1)
                || parts.lifecycle != BridgeManagedTemporalIntentLifecycle::Active
                || current.schedule.condition() != parts.condition.condition()
                || next_due != Some(parts.condition.first_due(observed))
            {
                return Err(BridgeManagedTemporalDenial::new(
                    BridgeManagedTemporalDenialKind::InvalidContract,
                    "committed interval successor disagrees with the retained wake",
                ));
            }
        }
        lane.begin_effect()?;
        let result = lane.signal.regenerate_interval_wake(wake.signal_wake_id);
        let report = lane.admit_signal_result(result)?;
        lane.after_signal_before_publication()?;
        let successor = report.scheduled();
        let intent = lane
            .intents
            .get_mut(&wake.intent_identity)
            .expect("admitted intent");
        intent.wake_id = Some(successor.id());
        intent.wake_promoted = false;
        intent.due_coordinate = successor.due_tick().get();
        intent.authored_due_coordinate = intent.due_coordinate;
        if let Some(parts) = committed {
            intent.revision = parts.revision;
            intent.idempotency_identity = parts.idempotency_identity;
            intent.schedule = parts.condition;
        }
        lane.wake_to_intent.remove(&wake.signal_wake_id);
        lane.wake_to_intent
            .insert(successor.id(), wake.intent_identity.clone());
        lane.finish_effect();
        Ok(report)
    }

    pub fn retire_managed_due_wake(
        &self,
        binding: &BridgeManagedClockBinding,
        wake: &BridgeManagedDueWake,
        revision: u64,
    ) -> Result<BridgeManagedTemporalIntentReconciliation, BridgeManagedTemporalDenial> {
        let cell = self.admit_managed_clock_lane(binding)?;
        let mut lane = lock_lane(&cell)?;
        lifecycle::require_clock_lane(&lane, binding)?;
        if wake.binding_identity != binding.binding_identity
            || Some(revision) != wake.revision.checked_add(1)
        {
            return Err(BridgeManagedTemporalDenial::new(
                BridgeManagedTemporalDenialKind::InvalidContract,
                "terminal retirement requires the wake's clock and next revision",
            ));
        }
        if lane
            .intents
            .get(&wake.intent_identity)
            .is_some_and(|intent| intent.revision >= revision)
        {
            return Ok(BridgeManagedTemporalIntentReconciliation::Stale);
        }
        if lane.intents.contains_key(&wake.intent_identity) && !lane.retains_own_due_wake(wake) {
            return Err(BridgeManagedTemporalDenial::new(
                BridgeManagedTemporalDenialKind::InvalidContract,
                "terminal retirement requires the retained due wake",
            ));
        }
        lane.reconcile_terminal_intent(
            &wake.intent_identity,
            revision,
            BridgeManagedTemporalIntentLifecycle::Completed,
        )
    }

    pub fn compact_managed_retired_wakes(
        &self,
        binding: &BridgeManagedClockBinding,
        retained_limit: u32,
        max_expired: u32,
    ) -> Result<TemporalRetiredWakeCompactionReport, BridgeManagedTemporalDenial> {
        let cell = self.admit_managed_clock_lane(binding)?;
        let lane = lock_lane(&cell)?;
        lifecycle::require_clock_lane(&lane, binding)?;
        lane.signal
            .compact_retired_temporal_wake_tail(retained_limit, max_expired)
            .map_err(clock_lane::signal_denial)
    }
}
