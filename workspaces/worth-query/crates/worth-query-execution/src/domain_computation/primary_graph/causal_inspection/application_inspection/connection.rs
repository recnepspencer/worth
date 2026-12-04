//! Exact original source/input and producer/output joins, after fresh diagnostics.
use super::WorthQueryApplicationInspectionTarget;
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;
use worth_query_execution_lineage::facade::ports::ObservedSourceInternalPort as _;
use worth_query_execution_lineage::facade::ports::PrimaryGraphIntegrationHandleInternalPort as _;
use worth_query_execution_query::facade::ports::ApplicationQueryObservationInternalPort as _;
use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;
mod evaluation;
#[cfg(test)]
pub(in crate::domain_computation::primary_graph::causal_inspection::application_inspection) use evaluation::require_compared;
mod output_refusal;
pub use evaluation::{
    WorthQueryApplicationProducerEvaluation, WorthQueryProducerEvaluationDecision,
    WorthQueryProducerEvaluationDenial,
};
#[derive(Clone, Copy)]
pub(super) enum SourceInspectionPurpose {
    Creation,
    Evaluation,
}
pub(super) enum ProducerExplanation {
    Creation(WorthQueryApplicationProducerConnection),
    Evaluation(WorthQueryApplicationProducerEvaluation),
}

mod overlap;
mod publication;
mod source;
use crate::domain_computation::{
    authorization::application_disclosure::DiagnosticComparisonAdmission,
    primary_graph::{
        admitted_capture::{run_retained_stage, CaptureStop},
        application_checkpoint::facts::FactPayload,
        application_output_demand::OriginalSettledProducerSource,
        source_disclosure::OriginalSourceInspectionDisclosure,
        WorthQueryApplicationBasisSelectionIdentity, WorthQueryApplicationCommitReceipt,
        WorthQueryApplicationCommittedChanges, WorthQueryApplicationOutputCorrespondence,
    },
};
pub use output_refusal::WorthQueryProducerOutputConnectionDenial;
use std::sync::Arc;
use worth_execution::{ExecutionMemoryReservation, ExecutionRequest, MapKernelFailure};
use worth_relational::facade::history::RelationalCommitReceipt;

/// Original retained evidence could not establish this requested connection.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryProducerConnectionDenial {
    Evaluation(WorthQueryProducerEvaluationDenial),
    ForeignSource,
    SourceDisclosureUnavailable,
    SourceDisclosureMismatch,
    ProducerUnavailable,
    PerformedInputsUnavailable,
    SourceInputUnconnected,
    OutputUnconnected,
}

/// Only the connection owner can attach output evidence after diagnostic admission.
pub enum ConnectionRefusal {
    General(WorthQueryProducerConnectionDenial),
    Output(WorthQueryProducerOutputConnectionDenial),
    StorageReservation(worth_execution::WorkCeilingDenial),
    StorageAllocation(std::collections::TryReserveError),
    Capture(
        crate::domain_computation::primary_graph::application_attempt::OutputFieldCaptureFailure,
    ),
}
impl From<WorthQueryProducerConnectionDenial> for ConnectionRefusal {
    fn from(cause: WorthQueryProducerConnectionDenial) -> Self {
        Self::General(cause)
    }
}
impl ConnectionRefusal {
    pub(super) fn producer_denial(&self) -> Option<WorthQueryProducerConnectionDenial> {
        match self {
            Self::General(cause) => Some(*cause),
            Self::Output(_) => Some(WorthQueryProducerConnectionDenial::OutputUnconnected),
            Self::StorageReservation(_) | Self::StorageAllocation(_) => None,
            Self::Capture(_) => Some(WorthQueryProducerConnectionDenial::Evaluation(
                WorthQueryProducerEvaluationDenial::OriginalCaptureUnavailable,
            )),
        }
    }
}

/// A source field was actually read by this producer, whose declared output
/// field was actually read by the query. This grants no execution authority.
pub struct WorthQueryApplicationProducerConnection {
    source: WorthQueryApplicationCommittedChanges,
    producer: WorthQueryApplicationCommittedChanges,
    output_publication: WorthQueryApplicationCommittedChanges,
    role: String,
    _inputs: FactPayload,
    _disclosure: Arc<OriginalSourceInspectionDisclosure>,
    native: worth_runtime_bridge::facade::BridgeConditionalCausalObservation,
    output_native: worth_runtime_bridge::facade::BridgeConditionalCausalObservation,
    _role_funding: Option<ExecutionMemoryReservation>,
}

impl WorthQueryApplicationProducerConnection {
    pub(super) fn native_observation(
        &self,
    ) -> &worth_runtime_bridge::facade::BridgeConditionalCausalObservation {
        &self.native
    }

    pub(super) fn output_native_observation(
        &self,
    ) -> &worth_runtime_bridge::facade::BridgeConditionalCausalObservation {
        &self.output_native
    }

    pub fn source_commit(&self) -> &RelationalCommitReceipt {
        self.source.commit_reference()
    }
    /// Current settled producer publication; this remains the currentness owner.
    pub fn producer_commit(&self) -> &RelationalCommitReceipt {
        self.producer.commit_reference()
    }
    /// The actual publication joined to the queried field's Native revision.
    /// It may precede the current settlement returned by `producer_commit()`.
    pub fn output_publication_commit(&self) -> &RelationalCommitReceipt {
        self.output_publication.commit_reference()
    }
    /// The original declared role name, retained at connection admission.
    pub fn output_role(&self) -> &str {
        &self.role
    }
    /// Current settlement's actual readiness, distinct from execution or suppression.
    pub fn readiness_decision(
        &self,
    ) -> worth_query_execution_contracts::facade::WorthQueryConditionalSignalDecision {
        crate::domain_computation::primary_graph::conditional_operation::classify_bridge_signal_observation(&self.native)
    }
    pub fn has_performed_invalidation(&self) -> bool {
        self.native.performed_signal_invalidation().is_some()
    }
}

pub(super) enum OriginalSourceCandidate<'a> {
    Comparison(super::request::ComparisonSource<'a>),
    IndependentlyAdmitted(&'a WorthQueryApplicationCommitReceipt),
}

pub(super) fn connect<Schema: worth_query_installation::facade::ApplicationSchema>(
    runtime: &crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime<
        Schema,
    >,
    execution: &ExecutionRequest<'_, '_>,
    target: &WorthQueryApplicationInspectionTarget,
    candidate: OriginalSourceCandidate<'_>,
    diagnostic: &DiagnosticComparisonAdmission<'_>,
    source_diagnostic: Option<&DiagnosticComparisonAdmission<'_>>,
    memory: &mut Option<ExecutionMemoryReservation>,
) -> Result<WorthQueryApplicationProducerConnection, CaptureStop<ConnectionRefusal>> {
    use WorthQueryProducerConnectionDenial as Denial;
    run_retained_stage(execution, memory, |context, _| {
        let source = match &candidate {
            OriginalSourceCandidate::Comparison(source) => source.receipt(),
            OriginalSourceCandidate::IndependentlyAdmitted(source) => *source,
        };
        let disclosure = source::validate(context, target, source)?;
        if let OriginalSourceCandidate::Comparison(candidate) = &candidate
            && !candidate.matches(&disclosure)
        {
            return Err(MapKernelFailure::Domain(
                Denial::SourceDisclosureMismatch.into(),
            ));
        }
        let original = target
            .original()
            .ok_or(MapKernelFailure::Domain(Denial::ForeignSource.into()))?;
        let supplier = original
            .source()
            .original_settled_producer()
            .ok_or(MapKernelFailure::Domain(Denial::ProducerUnavailable.into()))?;
        if !matches!(&original.source().selection(),
            WorthQueryApplicationBasisSelectionIdentity::Product(read) if supplier.read() == read)
        {
            return Err(MapKernelFailure::Domain(Denial::ProducerUnavailable.into()));
        }
        let OriginalSettledProducerSource::Committed {
            changes,
            inputs,
            conditional: Some(native),
            ..
        } = supplier.source()
        else {
            return Err(MapKernelFailure::Domain(Denial::ProducerUnavailable.into()));
        };
        let inputs = inputs.as_ref().ok_or(MapKernelFailure::Domain(
            Denial::PerformedInputsUnavailable.into(),
        ))?;
        let observed = overlap::ObservationConnection {
            execution: *execution,
            original,
            diagnostic,
            layout: &runtime
                .inner
                .runtime
                .primary_provider_ref()
                .graph_ref()
                .layout_ref(),
            contracts: runtime.installed_schema().native_contracts(),
        };
        source::require_input(
            &observed,
            context,
            target,
            source.committed_changes(),
            inputs,
            source_diagnostic,
        )?;
        let output = publication::select(
            &observed,
            context,
            target,
            source,
            supplier,
            source_diagnostic,
        )?;
        let role = supplier
            .correspondence()
            .native_witness_role_at(output.role)
            .ok_or(MapKernelFailure::Domain(Denial::OutputUnconnected.into()))?;
        let role_name = role.0;
        let bytes = u64::try_from(role_name.len()).map_err(|_| {
            MapKernelFailure::Stop(worth_execution::MapKernelStop::WorkCounterOverflow)
        })?;
        crate::domain_computation::primary_graph::admitted_capture::checkpoint(context, bytes)
            .map_err(MapKernelFailure::Stop)?;
        let role_funding = execution
            .reserve_retained_memory_in_stage(context, bytes)
            .map_err(|cause| {
                MapKernelFailure::Domain(ConnectionRefusal::StorageReservation(cause))
            })?;
        let mut role = String::new();
        role.try_reserve_exact(role_name.len()).map_err(|cause| {
            MapKernelFailure::Domain(ConnectionRefusal::StorageAllocation(cause))
        })?;
        role.push_str(role_name);
        Ok(WorthQueryApplicationProducerConnection {
            source: source.committed_changes().clone(),
            producer: changes.clone(),
            output_publication: output.changes,
            role,
            _inputs: output.inputs,
            _disclosure: disclosure,
            native: native.clone(),
            output_native: output.native,
            _role_funding: role_funding,
        })
    })
}

pub(super) fn explain<Schema: worth_query_installation::facade::ApplicationSchema>(
    runtime: &crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime<
        Schema,
    >,
    execution: &ExecutionRequest<'_, '_>,
    target: &WorthQueryApplicationInspectionTarget,
    source: &WorthQueryApplicationCommitReceipt,
    diagnostic: &DiagnosticComparisonAdmission<'_>,
    source_diagnostic: Option<&DiagnosticComparisonAdmission<'_>>,
    memory: &mut Option<ExecutionMemoryReservation>,
    purpose: SourceInspectionPurpose,
) -> Result<ProducerExplanation, CaptureStop<ConnectionRefusal>> {
    match purpose {
        SourceInspectionPurpose::Creation => connect(
            runtime,
            execution,
            target,
            OriginalSourceCandidate::IndependentlyAdmitted(source),
            diagnostic,
            source_diagnostic,
            memory,
        )
        .map(ProducerExplanation::Creation),
        SourceInspectionPurpose::Evaluation => evaluation::evaluate(
            runtime,
            execution,
            target,
            source,
            diagnostic,
            source_diagnostic,
            memory,
        )
        .map(ProducerExplanation::Evaluation),
    }
}
