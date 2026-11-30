use super::signal_service_denial::signal_service_denial;
use worth_signal::facade::adapters::SignalInvalidationExecutionReceipt;
use worth_signal::facade::branch::SignalConditionalServiceExecutionRequest;
use worth_signal::facade::SignalConditionalDecisionEvidence;

use super::resolver_adapters::{ComparatorAdapter, ConditionAdapter};
mod retained;
use super::{
    BridgeConditionalDecisionEvidence, BridgeConditionalDenial, BridgeConditionalDenialKind,
    BridgeConditionalEvaluationAdmissionRequest, BridgeConditionalEvaluationSession,
    BridgeInstalledConditionalLowering,
};
use retained::{retain_bridge_decision, RetainedBridgeDecisionOutcome};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct BridgeConditionalExecutionCounters {
    pub signal_graph_checks: usize,
    pub snapshot_admission_attempts: usize,
    pub signal_slot_reuse_hits: usize,
    pub compute_provider_checks: usize,
    pub signal_execution_contacts: usize,
    pub observation_baseline_writes: usize,
    pub decisions_retained: usize,
    pub unrelated_lowering_scans: usize,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct BridgeConditionalReentryCounters {
    pub runtime_key_checks: usize,
    pub lowering_identity_checks: usize,
    pub installed_lowering_lookups: usize,
    pub signal_graph_checks: usize,
    pub signal_contract_checks: usize,
    pub snapshot_identity_checks: usize,
    pub query_continuation_rebindings: usize,
    pub unrelated_lowering_scans: usize,
}

pub struct BridgeConditionalExecutionRequest<'a> {
    pub lowering: &'a std::sync::Arc<BridgeInstalledConditionalLowering>,
    pub query_binding_identity: &'a str,
    pub query_capability_identity: u64,
    pub snapshot_identity: &'a str,
    pub truth_branch_identity: Option<&'a str>,
    pub bridge_snapshot_identity: Option<&'a crate::snapshot::TruthSnapshotIdentity>,
    pub execution_identity: &'a str,
    pub attempt: u64,
}

pub struct BridgeConditionalQueryContinuationAdmission<'a> {
    pub lowering: &'a std::sync::Arc<BridgeInstalledConditionalLowering>,
    pub query_binding_identity: &'a str,
    pub query_capability_identity: u64,
    pub signal_snapshot_projection: &'a str,
    pub bridge_snapshot_identity: Option<&'a crate::snapshot::TruthSnapshotIdentity>,
    pub signal_execution_projection: &'a str,
    pub attempt: u64,
}

impl super::execution_view::BridgeConditionalExecutionView<'_> {
    pub fn execute(
        &self,
        execution_request: worth_execution::ExecutionRequest<'_, '_>,
        signal_basis: &super::BridgeConditionalSignalBasisBinding,
        request: BridgeConditionalExecutionRequest<'_>,
        compute_context: &mut dyn std::any::Any,
    ) -> Result<BridgeConditionalDecisionEvidence, BridgeConditionalDenial> {
        self.execute_with_managed_source_record(
            execution_request,
            signal_basis,
            request,
            None,
            compute_context,
        )
    }

    pub(super) fn execute_with_managed_source_record(
        &self,
        execution_request: worth_execution::ExecutionRequest<'_, '_>,
        signal_basis: &super::BridgeConditionalSignalBasisBinding,
        request: BridgeConditionalExecutionRequest<'_>,
        managed_source_record: Option<
            crate::relational_source::identity_parts::RelationalBridgeRecordIdentityParts,
        >,
        compute_context: &mut dyn std::any::Any,
    ) -> Result<BridgeConditionalDecisionEvidence, BridgeConditionalDenial> {
        let mut admission_counters = BridgeConditionalExecutionCounters::default();
        if request.bridge_snapshot_identity.is_some() {
            admission_counters.signal_graph_checks = 1;
            admission_counters.snapshot_admission_attempts = 1;
        }
        let session = self
            .admit_conditional_evaluation_with_record(
                match request.bridge_snapshot_identity {
                    Some(identity) => {
                        BridgeConditionalEvaluationAdmissionRequest::source_present_at_signal_basis(
                            signal_basis,
                            identity,
                        )
                    }
                    None => {
                        BridgeConditionalEvaluationAdmissionRequest::source_free_at_signal_basis(
                            signal_basis,
                        )
                    }
                },
                managed_source_record,
                execution_request,
            )
            .map_err(|denial| {
                if denial.kind() == BridgeConditionalDenialKind::StaleLowering {
                    admission_counters.snapshot_admission_attempts = 0;
                }
                denial.with_bridge_execution_counters(admission_counters)
            })?;
        self.execute_admitted_conditional(execution_request, &session, request, compute_context)
    }

    pub fn execute_admitted_conditional(
        &self,
        execution_request: worth_execution::ExecutionRequest<'_, '_>,
        session: &BridgeConditionalEvaluationSession,
        request: BridgeConditionalExecutionRequest<'_>,
        compute_context: &mut dyn std::any::Any,
    ) -> Result<BridgeConditionalDecisionEvidence, BridgeConditionalDenial> {
        self.execute_admitted_conditional_with_causality(
            execution_request,
            session,
            request,
            compute_context,
            None,
        )
    }

    pub(super) fn execute_admitted_conditional_with_causality(
        &self,
        execution_request: worth_execution::ExecutionRequest<'_, '_>,
        session: &BridgeConditionalEvaluationSession,
        request: BridgeConditionalExecutionRequest<'_>,
        compute_context: &mut dyn std::any::Any,
        managed_causality: Option<super::managed_wake_execution::ManagedWakeCausalInput>,
    ) -> Result<BridgeConditionalDecisionEvidence, BridgeConditionalDenial> {
        let mut counters = BridgeConditionalExecutionCounters {
            signal_graph_checks: 1,
            snapshot_admission_attempts: 0,
            ..BridgeConditionalExecutionCounters::default()
        };
        self.validate_evaluation_session(session, &request)
            .map_err(|denial| denial.with_bridge_execution_counters(counters))?;
        let decision_reservation = super::retention::reserve_decision(self.retention, &request)?;
        let context_reservation = super::retention::reserve_context(self.retention, &request)?;
        let execution = execution_request
            .in_scope(|_| {
                self.execute_installed_signal_conditional(
                    session,
                    &request,
                    compute_context,
                    &mut counters,
                    context_reservation.as_ref(),
                    execution_request,
                )
            })
            .map_err(|denial| {
                BridgeConditionalDenial::new(
                    BridgeConditionalDenialKind::ExecutionDenied(denial.into()),
                    "Bridge conditional execution scope refused admission",
                )
            })?;
        let (signal, observations, performed_signal_invalidation) =
            execution.map_err(|denial| denial.with_bridge_execution_counters(counters))?;
        retain_successful_observation_baseline(session, &observations);
        counters.observation_baseline_writes = observations.len();
        counters.decisions_retained = 1;
        let history = self
            .bridge
            .diagnostics
            .retain_conditional_history(execution_request, &signal)
            .map_err(|cause| {
                BridgeConditionalDenial::new(
                    BridgeConditionalDenialKind::ExecutionDenied(cause.into()),
                    "Bridge conditional history capture stopped the actual request",
                )
            })?;
        Ok(retain_bridge_decision(
            &request,
            self.bridge.signal_runtime_key,
            RetainedBridgeDecisionOutcome {
                history,
                managed_causality,
                reservation: decision_reservation,
                source_snapshot: session.source_snapshot.as_ref().map(std::sync::Arc::clone),
                signal,
                observations,
                counters,
                performed_signal_invalidation,
            },
        ))
    }

    fn execute_installed_signal_conditional(
        &self,
        session: &BridgeConditionalEvaluationSession,
        request: &BridgeConditionalExecutionRequest<'_>,
        compute_context: &mut dyn std::any::Any,
        counters: &mut BridgeConditionalExecutionCounters,
        context_reservation: Option<&std::sync::Arc<super::retention::BridgeRetentionReservation>>,
        execution: worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<
        (
            SignalConditionalDecisionEvidence,
            super::observation_retention::BridgeRetainedObservations,
            Option<SignalInvalidationExecutionReceipt>,
        ),
        BridgeConditionalDenial,
    > {
        counters.compute_provider_checks = 1;
        let compute = request.lowering.providers.compute.as_ref().ok_or_else(|| {
            BridgeConditionalDenial::new(
                BridgeConditionalDenialKind::MissingComputeProvider,
                "installed conditional lowering lost its exact compute provider",
            )
        })?;
        let previous_observations = session.observation_baselines.snapshot()?;
        let mut condition = ConditionAdapter::new(
            request.lowering,
            session.source_snapshot.as_deref(),
            &previous_observations,
            session.managed_source_record,
            request.truth_branch_identity,
            request.snapshot_identity,
            &session.observation_baselines.ledger,
            context_reservation,
            execution,
        );
        let mut comparator = ComparatorAdapter::new(request.lowering);
        counters.signal_execution_contacts = 1;
        let signal_request = if request
            .lowering
            .providers
            .trigger
            .as_ref()
            .is_some_and(|provider| provider.requested())
        {
            SignalConditionalServiceExecutionRequest::new(request.attempt).force_on_demand()
        } else {
            SignalConditionalServiceExecutionRequest::new(request.attempt)
        };
        let completion = session
            .signal_port
            .execute(
                execution,
                &session.signal,
                signal_request,
                &mut condition,
                &mut comparator,
                worth_signal::facade::SignalConditionalBaselineCompute(|output_version_before| {
                    if let Some(ledger) = execution.work_ledger() {
                        let location = request.lowering.location();
                        ledger.record(
                            worth_execution::WorkLedgerEvent::SignalNodeEvaluated,
                            &worth_execution::staged_work_identity(
                                location.stage_identity(),
                                location.node_identity(),
                            ),
                        );
                    }
                    compute
                        .compute_from_baseline(compute_context, output_version_before)
                        .map_err(worth_signal::facade::SignalError::invalid_input)
                }),
            )
            .map_err(signal_service_denial)?;
        counters.signal_slot_reuse_hits = usize::from(completion.slot_reused());
        if !completion.slot_reused() {
            counters.snapshot_admission_attempts = session.snapshot_admission_attempts;
        }
        let (signal, performed_signal_invalidation) = completion.into_parts();
        let signal = admit_signal_execution(signal, &mut condition)?;
        let performed_signal_invalidation = performed_signal_invalidation.map_err(|error| {
            BridgeConditionalDenial::new(
                super::signal_execution_denial::kind(&error),
                error.to_string(),
            )
        })?;
        let observations = condition.take_observations();
        Ok((signal, observations, performed_signal_invalidation))
    }

    pub(super) fn require_current_signal_graph(
        &self,
        lowering: &BridgeInstalledConditionalLowering,
    ) -> Result<(), BridgeConditionalDenial> {
        if lowering.signal_contract().graph_instance_id() == self.signal_graph_instance_id {
            return Ok(());
        }
        Err(BridgeConditionalDenial::new(
            BridgeConditionalDenialKind::StaleLowering,
            "conditional lowering belongs to another Signal graph",
        ))
    }

    fn validate_evaluation_session(
        &self,
        session: &BridgeConditionalEvaluationSession,
        request: &BridgeConditionalExecutionRequest<'_>,
    ) -> Result<(), BridgeConditionalDenial> {
        let requested_snapshot = request.bridge_snapshot_identity;
        let retained_snapshot = session
            .source_snapshot
            .as_ref()
            .map(|snapshot| snapshot.snapshot_identity());
        if session.bridge_runtime_key != self.bridge.signal_runtime_key
            || !std::sync::Arc::ptr_eq(&session.lowering, request.lowering)
            || retained_snapshot != requested_snapshot
        {
            return Err(BridgeConditionalDenial::new(
                BridgeConditionalDenialKind::SnapshotAdmission,
                "conditional evaluation session does not match this runtime, lowering, or source",
            ));
        }
        self.require_live_installed_lowering(request.lowering)
    }
}

fn retain_successful_observation_baseline(
    session: &BridgeConditionalEvaluationSession,
    observations: &super::observation_retention::BridgeRetainedObservations,
) {
    if !observations.is_empty() {
        session.observation_baselines.publish(observations.clone());
    }
}

fn admit_signal_execution(
    signal: Result<
        SignalConditionalDecisionEvidence,
        worth_signal::facade::SignalConditionalExecutionFailure,
    >,
    condition: &mut ConditionAdapter<'_>,
) -> Result<SignalConditionalDecisionEvidence, BridgeConditionalDenial> {
    match signal {
        Ok(signal) => Ok(signal),
        Err(failure) => {
            let counters = failure.counters();
            let observation_reads = condition.observation_count();
            if let Some(denial) = condition.take_observation_denial() {
                return Err(denial.with_execution_counters(counters, observation_reads));
            }
            let error = failure.into_error();
            Err(BridgeConditionalDenial::new(
                super::signal_execution_denial::kind(&error),
                format!("{error:?}"),
            )
            .with_execution_counters(counters, observation_reads))
        }
    }
}
#[cfg(test)]
#[path = "execution_inline_type_budget.rs"]
pub(crate) mod inline_type_budget;
