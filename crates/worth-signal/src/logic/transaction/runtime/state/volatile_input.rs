//! Process-local samples enter through the canonical Signal output boundary.
use crate::data::aspect::{Aspect, AspectVersion};
use crate::data::comparator::DefaultComparatorPolicyResolver;
use crate::data::error::SignalError;
use crate::data::graph::SignalGraph;
use crate::data::handle::NodeId;
use crate::data::node::EvaluationCondition;
use crate::data::output::NodeEvaluationResult;
use crate::data::temporal::{
    ClockAdvanceRequest, ClockTick, ReadyTemporalWake, ScheduledTemporalWake, TemporalCondition,
    TemporalDuration, TemporalWakeOwner, TemporalWakeRetirementReason,
};
use crate::logic::evaluation::{
    apply_effect_with_policy_and_condition, resolve_reuse_boundary_authority, EvaluationVerdict,
    EvaluationWork,
};
use worth_execution::ExecutionRequest;

use super::{SignalRuntime, TemporalRuntimeState};

mod observation;
pub use observation::VolatileInputObservation;
pub(crate) use observation::{observe_freshness, VOLATILE_OBSERVATION_REVISION};

#[cfg(test)]
mod tests;

// All reads subscribe to the monotone revision, including reads of Absent.
pub(crate) const VOLATILE_INPUT_REVISION: Aspect = Aspect::new(0);
const VALUE: Aspect = Aspect::new(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VolatileInputValue {
    Absent,
    Present(u64),
}

pub(crate) fn observe_volatile_input(
    graph: &SignalGraph,
    node: NodeId,
) -> Result<VolatileInputValue, SignalError> {
    require_input(graph, node)?;
    let version = graph.node_aspect_version(node)?;
    if version.get(VOLATILE_INPUT_REVISION) == 0 {
        Ok(VolatileInputValue::Absent)
    } else {
        Ok(VolatileInputValue::Present(version.get(VALUE)))
    }
}

fn require_input(graph: &SignalGraph, node: NodeId) -> Result<TemporalDuration, SignalError> {
    match graph.node_eval_config(node)?.condition {
        EvaluationCondition::VolatileInput(duration) => Ok(duration),
        _ => Err(SignalError::invalid_input(
            "expected a declared volatile Signal input",
        )),
    }
}

pub(in crate::logic::transaction::runtime) fn update(
    graph: &mut SignalGraph,
    temporal: &mut TemporalRuntimeState,
    execution: &ExecutionRequest<'_, '_>,
    node: NodeId,
    value: u64,
) -> Result<ScheduledTemporalWake, SignalError> {
    publish(graph, temporal, execution, node, value, None)
}

pub(in crate::logic::transaction::runtime) fn publish(
    graph: &mut SignalGraph,
    temporal: &mut TemporalRuntimeState,
    execution: &ExecutionRequest<'_, '_>,
    node: NodeId,
    value: u64,
    advance: Option<ClockAdvanceRequest>,
) -> Result<ScheduledTemporalWake, SignalError> {
    execution
        .consult()
        .map_err(SignalError::execution_scope_denied)?;
    let duration = require_input(graph, node)?;
    let condition = TemporalCondition::stale_after(duration.get())?;
    let clock = temporal.clock_basis();
    if clock.domain() != condition.clock_domain() {
        return Err(SignalError::invalid_input(
            "volatile input requires the monotonic Signal clock",
        ));
    }
    let validated = advance
        .map(|advance| temporal.validate_clock_advance(advance))
        .transpose()?;
    let observed_at =
        advance.map_or_else(|| clock.current_tick(), ClockAdvanceRequest::target_tick);
    let due = observed_at
        .get()
        .checked_add(duration.get())
        .map(ClockTick::new)
        .ok_or_else(|| SignalError::invalid_input("volatile input freshness deadline overflow"))?;
    publish_sample(graph, node, value, observed_at)?;
    if let Some(validated) = validated {
        temporal.apply_clock_advance(validated);
    }
    Ok(arm_freshness(
        temporal,
        TemporalWakeOwner::Node(node),
        condition,
        due,
    ))
}

fn arm_freshness(
    temporal: &mut TemporalRuntimeState,
    owner: TemporalWakeOwner,
    condition: TemporalCondition,
    due: ClockTick,
) -> ScheduledTemporalWake {
    // An admitted source owns at most one active wake. The same clock and
    // owner remain exclusively borrowed from validation through publication.
    match temporal.active_wake_for_owner(owner) {
        Some(wake) => {
            if let Some(scheduled) = temporal.scheduled_wake(wake)
                && scheduled.due_tick() == due
            {
                return scheduled.clone();
            }
            let replacement = temporal
                .supersede_wake_with_condition(wake, condition, due, None)
                .expect("the active wake and freshness deadline were admitted");
            temporal.forget_retired_wake(wake);
            replacement.scheduled().clone()
        }
        None => temporal
            .schedule_owned_wake(owner, condition, due, None)
            .expect("the freshness deadline was admitted"),
    }
}

fn publish_sample(
    graph: &mut SignalGraph,
    node: NodeId,
    value: u64,
    observed_at: ClockTick,
) -> Result<(), SignalError> {
    let current = graph.node_aspect_version(node)?;
    let next = VolatileInputObservation::Fresh { value, observed_at };
    publish_observation(graph, node, current, next)
}

fn publish_observation(
    graph: &mut SignalGraph,
    node: NodeId,
    current: AspectVersion,
    observation: VolatileInputObservation,
) -> Result<(), SignalError> {
    let Some(next) = observation.prepare(&current)? else {
        return Ok(());
    };
    let result = NodeEvaluationResult::from_version(next);
    let mut comparator = DefaultComparatorPolicyResolver::default();
    let boundary = resolve_reuse_boundary_authority(graph, node, &comparator, Some(&result), None)?;
    apply_effect_with_policy_and_condition(
        graph,
        node,
        result,
        &mut comparator,
        None,
        EvaluationVerdict::Recomputed,
        true,
        boundary,
        None,
        None,
        None,
        None,
        None,
        false,
        None,
        &mut EvaluationWork::Ordinary,
    )?;
    Ok(())
}

pub(in crate::logic::transaction::runtime) fn take_due(
    graph: &mut SignalGraph,
    temporal: &mut TemporalRuntimeState,
    node: NodeId,
    advance: ClockAdvanceRequest,
) -> Result<Option<ReadyTemporalWake>, SignalError> {
    require_input(graph, node)?;
    let validated = temporal.validate_clock_advance(advance)?;
    let owner = TemporalWakeOwner::Node(node);
    let Some(id) = temporal.active_wake_for_owner(owner) else {
        temporal.apply_clock_advance(validated);
        return Ok(None);
    };
    let ready = temporal.ready_wake_for_owner(owner);
    let due = ready.as_ref().map_or_else(
        || {
            temporal
                .scheduled_wake(id)
                .expect("active scheduled wake")
                .due_tick()
        },
        ReadyTemporalWake::due_tick,
    );
    if due > advance.target_tick() {
        temporal.apply_clock_advance(validated);
        return Ok(None);
    }
    let current = graph.node_aspect_version(node)?;
    let expired = VolatileInputObservation::Stale {
        last_value: current.get(VALUE),
        expired_at: due,
    };
    publish_observation(graph, node, current, expired)?;
    temporal.apply_clock_advance(validated);
    // Under the exclusive borrow the admitted wake is still active and due.
    let ready =
        ready.unwrap_or_else(|| temporal.promote_wake_ready(id, None).expect("wake is due"));
    temporal
        .retire_wake(ready.id(), TemporalWakeRetirementReason::Consumed, None)
        .expect("ready wake is active");
    temporal.forget_retired_wake(ready.id());
    Ok(Some(ready))
}

impl<D, I, E, Ctx, T> SignalRuntime<D, I, E, Ctx, T>
where
    D: Copy + Ord + std::fmt::Debug + 'static,
    I: Copy + Ord,
    T: Copy + Ord,
{
    /// Publish one sample and arm its freshness wake in the selected memory branch.
    pub fn update_volatile_input(
        &mut self,
        execution: &ExecutionRequest<'_, '_>,
        node: NodeId,
        value: u64,
    ) -> Result<ScheduledTemporalWake, SignalError> {
        if self.owner_services.is_sealed() {
            return Err(SignalError::invalid_input(
                "Signal volatile input updates require the sealed owner service",
            ));
        }
        update(&mut self.graph, &mut self.temporal, execution, node, value)
    }

    /// Advance the monotonic clock and consume this source's ready freshness wake.
    pub fn take_volatile_input_wake(
        &mut self,
        node: NodeId,
        advance: ClockAdvanceRequest,
    ) -> Result<Option<ReadyTemporalWake>, SignalError> {
        take_due(&mut self.graph, &mut self.temporal, node, advance)
    }
}
