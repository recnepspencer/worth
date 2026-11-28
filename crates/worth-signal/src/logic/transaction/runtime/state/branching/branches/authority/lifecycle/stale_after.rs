use super::*;
use crate::branch::owner_services::conditional_execution::{
    SignalOwnedAsyncManagedHandoff, SignalOwnedAsyncManagedProgress, SignalOwnedAsyncManagedReport,
    SignalOwnedAsyncQueueDenial as Denial,
};
use crate::data::temporal::ScheduledTemporalWake;

impl<D, I, T> BranchState<D, I, T>
where
    D: Copy + Ord + std::fmt::Debug + 'static,
    I: Copy + Ord,
    T: Copy + Ord,
{
    pub(super) fn arm_owned_async_stale_after(
        &mut self,
        node: ResourceNodeId,
        completed_at: ClockTick,
    ) -> Result<Option<ScheduledTemporalWake>, SignalConditionalServiceExecutionDenial> {
        let Some(duration) = self
            .derived
            .resource
            .stale_after_revalidation_duration(node)
        else {
            return Ok(None);
        };
        if self
            .derived
            .resource
            .active_stale_after_wake_for_node(node)
            .is_some()
        {
            return Err(SignalConditionalServiceExecutionDenial::DefinitionMismatch);
        }
        let due = ClockTick::new(completed_at.get().saturating_add(duration.get()))
            .max(self.derived.temporal.clock_basis().current_tick());
        let condition = TemporalCondition::after(duration.get())
            .map_err(SignalConditionalServiceExecutionDenial::SlotAdmission)?;
        let capture = self.captures_telemetry();
        let wake = self
            .derived
            .temporal
            .schedule_owned_wake(
                TemporalWakeOwner::ResourceNode(node.node()),
                condition,
                due,
                capture.then_some(&mut self.derived.telemetry.temporal),
            )
            .map_err(SignalConditionalServiceExecutionDenial::SlotAdmission)?;
        self.derived
            .resource
            .attach_stale_after_wake(node, wake.id());
        Ok(Some(wake))
    }

    pub(crate) fn retire_owned_async_stale_after(
        &mut self,
        node: ResourceNodeId,
        wake: &ScheduledTemporalWake,
        reason: TemporalWakeRetirementReason,
    ) -> Result<(), SignalConditionalServiceExecutionDenial> {
        self.require_owned_async_stale_after(node, wake)?;
        self.retire_optional_wake(Some(wake.id()), reason)?;
        self.derived.resource.clear_stale_after_wake_for_node(node);
        self.derived.temporal.release_resource_wake(wake.id());
        Ok(())
    }

    pub(crate) fn advance_owned_async_stale_after(
        &mut self,
        node: ResourceNodeId,
        wake: &ScheduledTemporalWake,
        coordinate: u64,
        capacity: u64,
    ) -> Result<Option<SignalOwnedAsyncManagedHandoff>, Denial> {
        self.require_owned_async_stale_after(node, wake)
            .map_err(Denial::Service)?;
        if coordinate < wake.due_tick().get() {
            return Ok(None);
        }
        if capacity == 0
            || self
                .derived
                .resource
                .active_request_handle_for_node(node)
                .is_some()
        {
            return Err(Denial::Service(
                SignalConditionalServiceExecutionDenial::DefinitionMismatch,
            ));
        }
        self.advance_owned_async_clock(node, coordinate)
            .map_err(Denial::Service)?;
        let digest = self
            .derived
            .resource
            .descriptor_for_node(node)
            .expect("owned wake has an installed source")
            .revalidation_decision_plan()
            .decision_digest()
            .clone();
        let tick = self.derived.temporal.clock_basis().current_tick();
        let timeout = self
            .schedule_owned_async_timeout(node, tick)
            .map_err(Denial::Service)?;
        let admitted = self.consume_owned_async_stale_after(node, wake, digest);
        let prepared = match admitted {
            Ok(prepared) => prepared,
            Err(cause) => {
                if let Some((timeout, _)) = timeout {
                    self.retire_optional_wake(
                        Some(timeout.id()),
                        TemporalWakeRetirementReason::Disposed,
                    )
                    .map_err(Denial::Service)?;
                    self.derived.temporal.release_resource_wake(timeout.id());
                }
                return Err(cause);
            }
        };
        let capture = self.captures_telemetry();
        if capture {
            self.derived
                .telemetry
                .resource
                .resource_stale_after_revalidation_count += 1;
        }
        let report = self.derived.resource.admit_prepared_resource_revalidation(
            prepared,
            self.branch_id(),
            tick,
            timeout.map(|(_, admission)| admission),
            capture.then_some(&mut self.derived.telemetry.resource),
        );
        let admitted = report
            .admitted_revalidation()
            .expect("prepared stale-after revalidation without an active request admits")
            .admitted_request();
        self.derived
            .resource
            .mark_process_local_request(admitted.handle());
        let handoff = self.replacement_handoff(
            SignalOwnedAsyncManagedProgress::Replaced,
            SignalOwnedAsyncManagedReport::Revalidation(report),
            Some(admitted),
            None,
            None,
        );
        Ok(Some(self.bind_managed_replacement_queue(capacity, handoff)))
    }

    fn consume_owned_async_stale_after(
        &mut self,
        node: ResourceNodeId,
        wake: &ScheduledTemporalWake,
        digest: crate::data::resource::ResourcePolicyDigest,
    ) -> Result<
        crate::logic::transaction::runtime::state::resource::PreparedResourceRevalidation,
        Denial,
    > {
        let capture = self.captures_telemetry();
        let ready = self
            .derived
            .temporal
            .resume_ready_wake(
                wake.id(),
                capture.then_some(&mut self.derived.telemetry.temporal),
            )
            .map_err(|cause| {
                Denial::Service(SignalConditionalServiceExecutionDenial::SlotAdmission(
                    cause,
                ))
            })?;
        let validation = self
            .derived
            .resource
            .validate_stale_after_resource_revalidation(node, &ready);
        if validation.is_some() {
            return Err(Denial::Service(
                SignalConditionalServiceExecutionDenial::DefinitionMismatch,
            ));
        }
        let prepared = self
            .derived
            .resource
            .prepare_stale_after_resource_revalidation(
                node,
                ready,
                digest,
                capture.then_some(&mut self.derived.telemetry.resource),
            )
            .map_err(|_| {
                Denial::Service(SignalConditionalServiceExecutionDenial::DefinitionMismatch)
            })?;
        self.retire_owned_async_stale_after(node, wake, TemporalWakeRetirementReason::Consumed)
            .map_err(Denial::Service)?;
        Ok(prepared)
    }

    fn require_owned_async_stale_after(
        &mut self,
        node: ResourceNodeId,
        wake: &ScheduledTemporalWake,
    ) -> Result<(), SignalConditionalServiceExecutionDenial> {
        self.admit_owned_async_source(node)?;
        if wake.owner() != TemporalWakeOwner::ResourceNode(node.node())
            || self.derived.resource.active_stale_after_wake_for_node(node) != Some(wake.id())
        {
            return Err(SignalConditionalServiceExecutionDenial::DefinitionMismatch);
        }
        Ok(())
    }
}
