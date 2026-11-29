use std::sync::{Arc, Mutex, TryLockError};

use worth_signal::facade::TemporalPreviousValueReference;

use super::{
    execution_view::BridgeConditionalExecutionView, BridgeConditionalDecisionEvidence,
    BridgeConditionalDenial, BridgeConditionalDenialKind, BridgeConditionalEvaluationSession,
    BridgeConditionalExecutionRequest, BridgeInstalledConditionalLowering, BridgeManagedDueWake,
};

/// Exact managed-wake input for one Bridge-owned conditional evaluation.
/// The Signal wake identity remains private to Bridge.
pub struct BridgeManagedConditionalExecutionRequest<'a> {
    pub due_wake: &'a BridgeManagedDueWake,
    pub lowering: &'a Arc<BridgeInstalledConditionalLowering>,
    pub signal_basis: &'a super::BridgeConditionalSignalBasisBinding,
    pub query_binding_identity: &'a str,
    pub query_capability_identity: u64,
    pub snapshot_identity: &'a str,
    pub truth_branch_identity: Option<&'a str>,
    pub bridge_snapshot_identity: Option<&'a crate::snapshot::TruthSnapshotIdentity>,
    pub triggering_correspondence:
        Option<&'a crate::correspondence::BridgeCorrespondenceDeliveryReceipt>,
    pub attempt: u64,
}

/// The logical attempt supplied to a managed wake's compute provider. Its
/// fallback is evaluated only when Signal actually requests computation.
pub struct BridgeManagedConditionalComputeInput {
    attempt: u64,
    previous_temporal_value: Option<TemporalPreviousValueReference>,
}

impl BridgeManagedConditionalComputeInput {
    pub const fn new(attempt: u64) -> Self {
        Self {
            attempt,
            previous_temporal_value: None,
        }
    }

    pub const fn attempt(&self) -> u64 {
        self.attempt
    }

    pub fn previous_temporal_value(&self) -> Option<&TemporalPreviousValueReference> {
        self.previous_temporal_value.as_ref()
    }

    pub fn output_version(&self, before: Option<u64>) -> Option<u64> {
        match before {
            Some(version) => version.checked_add(1),
            None => Some(self.attempt),
        }
    }
}

pub(super) struct RetainedWakeSession {
    evaluation: Mutex<()>,
    wake: worth_signal::facade::TemporalWakeId,
    ready: u64,
    session: BridgeConditionalEvaluationSession,
    _reservation: super::retention::BridgeRetentionReservation,
}

pub(super) struct ManagedWakeCausalInput {
    pub(super) previous_temporal_value: Option<TemporalPreviousValueReference>,
    pub(super) triggering_change_set: Option<super::retention::BridgeRetainedTrigger>,
}

impl RetainedWakeSession {
    fn matches(&self, request: &BridgeManagedConditionalExecutionRequest<'_>) -> bool {
        self.wake == request.due_wake.signal_wake_id
            && self.ready == request.due_wake.signal_ready_ordinal()
            && self.session.signal_basis().admission_identity()
                == request.signal_basis.admission_identity()
            && Arc::ptr_eq(&self.session.lowering, request.lowering)
            && self
                .session
                .source_snapshot
                .as_ref()
                .map(|source| source.snapshot_identity())
                == request.bridge_snapshot_identity
    }
}

impl BridgeConditionalExecutionView<'_> {
    pub fn execute_managed_due_wake(
        &self,
        execution: worth_execution::ExecutionRequest<'_, '_>,
        request: BridgeManagedConditionalExecutionRequest<'_>,
        compute_context: &mut dyn std::any::Any,
    ) -> Result<BridgeConditionalDecisionEvidence, BridgeConditionalDenial> {
        self.reconsider_managed_due_wake(execution, request, None, compute_context)
    }

    /// Execute the exact due wake, reusing its Signal evaluation slot when
    /// the preceding decision still belongs to this source and Signal basis.
    pub fn reconsider_managed_due_wake(
        &self,
        execution: worth_execution::ExecutionRequest<'_, '_>,
        request: BridgeManagedConditionalExecutionRequest<'_>,
        preceding: Option<&BridgeConditionalDecisionEvidence>,
        compute_context: &mut dyn std::any::Any,
    ) -> Result<BridgeConditionalDecisionEvidence, BridgeConditionalDenial> {
        if let Some(input) = compute_context.downcast_mut::<BridgeManagedConditionalComputeInput>()
        {
            input.previous_temporal_value = None;
        }
        let clock = self.validate_managed_due_wake(&request)?;
        self.validate_triggering_correspondence(&request)?;
        let dispatch = clock
            .prepare_signal_observation(&execution)
            .map_err(|cause| {
                BridgeConditionalDenial::new(
                    BridgeConditionalDenialKind::ExecutionDenied(cause.into()),
                    "managed Signal observation delivery exhausted its request",
                )
            })?;
        let retained_trigger = request
            .triggering_correspondence
            .map(|trigger| {
                super::retention::BridgeRetainedTrigger::prepare(
                    self.retention,
                    trigger.change_set(),
                )
            })
            .transpose()?;
        let execution_identity = format!(
            "managed-wake:{}:revision={}:signal={}:scheduled={}:ready={}",
            request.due_wake.intent_identity().as_str(),
            request.due_wake.revision(),
            request.due_wake.signal_wake_id.get(),
            request.due_wake.signal_scheduled_ordinal(),
            request.due_wake.signal_ready_ordinal(),
        );
        let retained = preceding
            .and_then(|decision| decision.managed_session.as_ref())
            .filter(|session| session.matches(&request))
            .map(Arc::clone)
            .map_or_else(|| self.admit_wake_session(execution, &request), Ok)?;
        // Serialize previous-value capture and execution on this exact slot.
        // A provider that re-enters the same slot receives a typed refusal.
        let _evaluation = retained.evaluation.try_lock().map_err(|cause| {
            let detail = match cause {
                TryLockError::WouldBlock => "managed wake evaluation is already in progress",
                TryLockError::Poisoned(_) => "managed wake evaluation is quarantined",
            };
            BridgeConditionalDenial::new(BridgeConditionalDenialKind::ManagedWakeMismatch, detail)
        })?;
        let previous = if let Some(input) =
            compute_context.downcast_mut::<BridgeManagedConditionalComputeInput>()
        {
            let previous =
                self.previous_temporal_value(&execution, request.due_wake, &retained.session)?;
            input.previous_temporal_value = Some(previous.clone());
            Some(previous)
        } else {
            None
        };
        let mut evidence = self.execute_admitted_conditional_with_causality(
            execution,
            &retained.session,
            BridgeConditionalExecutionRequest {
                lowering: request.lowering,
                query_binding_identity: request.query_binding_identity,
                query_capability_identity: request.query_capability_identity,
                snapshot_identity: request.snapshot_identity,
                truth_branch_identity: request.truth_branch_identity,
                bridge_snapshot_identity: request.bridge_snapshot_identity,
                execution_identity: &execution_identity,
                attempt: request.attempt,
            },
            compute_context,
            Some(ManagedWakeCausalInput {
                previous_temporal_value: previous,
                triggering_change_set: retained_trigger,
            }),
        )?;
        evidence.managed_session = Some(Arc::clone(&retained));
        dispatch.publish(&evidence);
        Ok(evidence)
    }

    fn previous_temporal_value(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        wake: &BridgeManagedDueWake,
        session: &BridgeConditionalEvaluationSession,
    ) -> Result<TemporalPreviousValueReference, BridgeConditionalDenial> {
        let lane = self
            .managed_clock_lanes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(wake.binding_identity())
            .cloned()
            .ok_or_else(|| {
                BridgeConditionalDenial::new(
                    BridgeConditionalDenialKind::ManagedWakeMismatch,
                    "managed clock stopped before previous-value capture",
                )
            })?;
        let lane = super::managed_time::lock_lane(&lane).map_err(|denial| {
            BridgeConditionalDenial::new(
                BridgeConditionalDenialKind::ManagedClockQuarantined,
                denial.detail(),
            )
        })?;
        if !lane.retains_due_wake(&session.lowering, wake) {
            return Err(BridgeConditionalDenial::new(
                BridgeConditionalDenialKind::ManagedWakeMismatch,
                "managed clock no longer retains this ready wake",
            ));
        }
        lane.signal
            .previous_temporal_value(
                execution,
                &session.signal,
                wake.signal_wake_id,
                wake.ready_ordinal,
            )
            .map_err(BridgeConditionalDenial::previous_value_refused)
    }

    fn admit_wake_session(
        &self,
        execution: worth_execution::ExecutionRequest<'_, '_>,
        request: &BridgeManagedConditionalExecutionRequest<'_>,
    ) -> Result<Arc<RetainedWakeSession>, BridgeConditionalDenial> {
        let bytes = super::retention::arc_charge::<RetainedWakeSession>()
            .map_err(super::observation_retention::retention_denial)?;
        let reservation = self
            .retention
            .reserve(0, 0, bytes)
            .map_err(super::observation_retention::retention_denial)?;
        let admission = match request.bridge_snapshot_identity {
            Some(identity) => {
                super::BridgeConditionalEvaluationAdmissionRequest::source_present_at_signal_basis(
                    request.signal_basis,
                    identity,
                )
            }
            None => {
                super::BridgeConditionalEvaluationAdmissionRequest::source_free_at_signal_basis(
                    request.signal_basis,
                )
            }
        };
        let mut session = self.admit_conditional_evaluation_with_record(
            admission,
            Some(request.due_wake.source_record_identity()),
            execution,
        )?;
        session.observation_baselines = Arc::clone(&request.due_wake.observation_baselines);
        Ok(Arc::new(RetainedWakeSession {
            evaluation: Mutex::new(()),
            wake: request.due_wake.signal_wake_id,
            ready: request.due_wake.signal_ready_ordinal(),
            session,
            _reservation: reservation,
        }))
    }

    fn validate_managed_due_wake(
        &self,
        request: &BridgeManagedConditionalExecutionRequest<'_>,
    ) -> Result<Arc<super::managed_time::BridgeManagedClockLease>, BridgeConditionalDenial> {
        let retired = || {
            BridgeConditionalDenial::new(
                BridgeConditionalDenialKind::ManagedWakeMismatch,
                "managed due wake lost its exact clock, intent, or conditional lowering affinity",
            )
        };
        let lane = self
            .managed_clock_lanes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(request.due_wake.binding_identity())
            .cloned()
            .ok_or_else(retired)?;
        let lane = super::managed_time::lock_lane(&lane).map_err(|denial| {
            BridgeConditionalDenial::new(
                BridgeConditionalDenialKind::ManagedClockQuarantined,
                denial.detail(),
            )
        })?;
        lane.retains_due_wake(request.lowering, request.due_wake)
            .then(|| Arc::clone(&lane.lease))
            .ok_or_else(retired)
    }

    fn validate_triggering_correspondence(
        &self,
        request: &BridgeManagedConditionalExecutionRequest<'_>,
    ) -> Result<(), BridgeConditionalDenial> {
        let Some(trigger) = request.triggering_correspondence else {
            return Ok(());
        };
        let change_set = trigger.change_set();
        let dependency = change_set.dependency();
        let installed = request
            .lowering
            .correspondences
            .iter()
            .any(|correspondence| correspondence.dependency() == dependency);
        let record = request.due_wake.source_record_identity();
        let touches_wake = change_set
            .changes()
            .iter()
            .any(|change| change.relational_record_identity() == Some(record));
        if installed && touches_wake {
            return Ok(());
        }
        Err(BridgeConditionalDenial::new(
            BridgeConditionalDenialKind::ManagedWakeMismatch,
            "triggering correspondence does not match the installed dependency and due record",
        ))
    }
}
#[cfg(test)]
#[path = "managed_wake_execution_inline_type_budget.rs"]
pub(crate) mod inline_type_budget;
