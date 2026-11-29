//! Check the installed graph and bind its authority before starting provider work.

use crate::domain_computation::managed_run::run::RunningRun;
use std::sync::Arc;
use worth_query_admission::facade::resource_admission::WorthQueryExecutionResourceSupport;
use worth_query_installation::facade::WorthQueryInstalledGraphParticipationAuthority;

use super::graph_execution::ActiveGraphExecution;
use super::graph_execution_lane::GraphExecutionLane;
use super::managed_graph_execution::{
    WorthQueryManagedGraphExecution, WorthQueryManagedGraphExecutionStartParts,
};
use super::provider_start::{
    start_managed_provider, WorthQueryManagedProviderStartFailure,
    WorthQueryManagedProviderStartFailureKind,
};
use super::step_contract_admission::{
    admit_managed_step_contract, WorthQueryAdmittedManagedStepContract,
};
use super::{WorthQueryManagedGraphCallRequest, WorthQueryManagedStepContractDenialKind};
use crate::domain_computation::primary_graph::WorthQueryAdvancementPhase;
use crate::domain_computation::provider_session::graph_provider::bounded_step::{
    provider_anchor::WorthQueryGraphProviderAnchor, WorthQueryGraphProviderStepArtifactContext,
};
use crate::domain_computation::{
    WorthQueryGraphProviderCall, WorthQueryProviderExecutionReleaseEvidence,
};

pub enum StartFailureKind {
    ForeignAdvancementPhase,
    MissingInstalledProvider,
    ProviderSupportMismatch,
    InvalidStepContract,
    StepContract(WorthQueryManagedStepContractDenialKind),
    ProviderStart(WorthQueryManagedProviderStartFailureKind),
}

pub trait StartLane: GraphExecutionLane {
    type Stage: ?Sized;
    type FailureKind: Copy + std::fmt::Debug;

    const FAILURE_NAME: &'static str;
    const SUPPORT_MISMATCH: &'static str;

    fn failure_kind(kind: StartFailureKind) -> Self::FailureKind;
    fn support_matches(
        running: &RunningRun<Self>,
        stage: &Self::Stage,
        role: &str,
        support: &WorthQueryExecutionResourceSupport,
    ) -> bool;
    fn bind_call(
        running: &RunningRun<Self>,
        stage: &Self::Stage,
        graph: &WorthQueryInstalledGraphParticipationAuthority,
        request: WorthQueryManagedGraphCallRequest,
    ) -> Result<WorthQueryGraphProviderCall, (Self::FailureKind, Arc<str>)>;
    fn bind_artifacts(
        running: &RunningRun<Self>,
        stage: &Self::Stage,
    ) -> Result<Option<WorthQueryGraphProviderStepArtifactContext>, (Self::FailureKind, Arc<str>)>;
}

pub struct GraphStartFailure<Lane: StartLane> {
    kind: Lane::FailureKind,
    detail: Arc<str>,
    running: RunningRun<Lane>,
    provider_retained_bytes: u64,
    provider_retained_allocation_count: u64,
    provider_execution_release: Option<WorthQueryProviderExecutionReleaseEvidence>,
}

impl<Lane: StartLane> GraphStartFailure<Lane> {
    fn before_provider(
        running: RunningRun<Lane>,
        kind: Lane::FailureKind,
        detail: impl Into<Arc<str>>,
    ) -> Self {
        Self {
            kind,
            detail: detail.into(),
            running,
            provider_retained_bytes: 0,
            provider_retained_allocation_count: 0,
            provider_execution_release: None,
        }
    }

    pub const fn kind(&self) -> Lane::FailureKind {
        self.kind
    }

    pub fn detail(&self) -> &str {
        &self.detail
    }

    pub fn into_running(self) -> RunningRun<Lane> {
        self.running
    }

    pub const fn provider_retained_bytes(&self) -> u64 {
        self.provider_retained_bytes
    }

    pub const fn provider_retained_allocation_count(&self) -> u64 {
        self.provider_retained_allocation_count
    }

    pub const fn provider_execution_release(
        &self,
    ) -> Option<&WorthQueryProviderExecutionReleaseEvidence> {
        self.provider_execution_release.as_ref()
    }
}

impl<Lane: StartLane> std::fmt::Debug for GraphStartFailure<Lane> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct(Lane::FAILURE_NAME)
            .field("kind", &self.kind)
            .field("detail", &self.detail)
            .field("run_identity", &self.running.identity())
            .finish()
    }
}

pub(in crate::domain_computation) fn begin<Lane: StartLane>(
    phase: &WorthQueryAdvancementPhase<'_>,
    running: RunningRun<Lane>,
    stage: &Lane::Stage,
    graph: &WorthQueryInstalledGraphParticipationAuthority,
    request: WorthQueryManagedGraphCallRequest,
) -> Result<ActiveGraphExecution<Lane>, GraphStartFailure<Lane>> {
    if running.request_in_advancement(phase).is_err() {
        return Err(GraphStartFailure::before_provider(
            running,
            Lane::failure_kind(StartFailureKind::ForeignAdvancementPhase),
            "phase belongs to another advancement runtime",
        ));
    }
    let inputs = match bind_graph::<Lane>(&running, stage, graph, request) {
        Ok(inputs) => inputs,
        Err((kind, detail)) => {
            return Err(GraphStartFailure::before_provider(running, kind, detail))
        }
    };
    start::<Lane>(phase, running, inputs)
}

struct BoundGraphStart {
    anchor: Arc<WorthQueryGraphProviderAnchor>,
    call: WorthQueryGraphProviderCall,
    contract: WorthQueryAdmittedManagedStepContract,
    artifact_context: Option<WorthQueryGraphProviderStepArtifactContext>,
}

fn bind_graph<Lane: StartLane>(
    running: &RunningRun<Lane>,
    stage: &Lane::Stage,
    graph: &WorthQueryInstalledGraphParticipationAuthority,
    request: WorthQueryManagedGraphCallRequest,
) -> Result<BoundGraphStart, (Lane::FailureKind, Arc<str>)> {
    let anchor = graph.retain_provider_anchor::<WorthQueryGraphProviderAnchor>().ok_or_else(|| (
        Lane::failure_kind(StartFailureKind::MissingInstalledProvider),
        Arc::from("installed graph authority does not retain the exact execution-owned provider anchor"),
    ))?;
    if !Lane::support_matches(running, stage, graph.role(), anchor.resource_support()) {
        return Err((
            Lane::failure_kind(StartFailureKind::ProviderSupportMismatch),
            Arc::from(Lane::SUPPORT_MISMATCH),
        ));
    }
    let call = Lane::bind_call(running, stage, graph, request)?;
    let contract = call
        .resource_envelope()
        .bounded_step_contract()
        .map_err(|detail| {
            (
                Lane::failure_kind(StartFailureKind::InvalidStepContract),
                Arc::from(detail),
            )
        })?;
    let contract = admit_managed_step_contract(contract, running.bridge_basis().step_contract())
        .map_err(|denial| {
            (
                Lane::failure_kind(StartFailureKind::StepContract(denial.kind())),
                Arc::from(denial.detail()),
            )
        })?;
    let artifact_context = Lane::bind_artifacts(running, stage)?;
    Ok(BoundGraphStart {
        anchor,
        call,
        contract,
        artifact_context,
    })
}

fn start<Lane: StartLane>(
    phase: &WorthQueryAdvancementPhase<'_>,
    mut running: RunningRun<Lane>,
    inputs: BoundGraphStart,
) -> Result<ActiveGraphExecution<Lane>, GraphStartFailure<Lane>> {
    running.provider_work_mut().begin_step_call();
    let started = match start_managed_provider(
        running
            .request_in_advancement(phase)
            .expect("start admitted this runtime phase"),
        &inputs.anchor,
        &inputs.call,
        inputs.contract.installed().retained_bytes_ceiling(),
    ) {
        Ok(started) => started,
        Err(failure) => return Err(close_failed_start::<Lane>(running, failure)),
    };
    running
        .provider_work_mut()
        .observe_active_provider_memory(started.memory.snapshot());
    Ok(ActiveGraphExecution::new(
        running,
        WorthQueryManagedGraphExecution::new(WorthQueryManagedGraphExecutionStartParts {
            call: inputs.call,
            execution: started.execution,
            anchor: inputs.anchor,
            contract: inputs.contract,
            artifact_context: inputs.artifact_context,
            memory: started.memory,
        }),
    ))
}

fn close_failed_start<Lane: StartLane>(
    mut running: RunningRun<Lane>,
    failure: WorthQueryManagedProviderStartFailure,
) -> GraphStartFailure<Lane> {
    let WorthQueryManagedProviderStartFailure {
        kind,
        detail,
        memory,
        provider_execution_release,
    } = failure;
    let snapshot = memory.snapshot();
    let ledger = running.provider_work_mut();
    if let Some(release) = &provider_execution_release {
        ledger.record_provider_execution_release(release);
    }
    ledger.retain_provider_memory(memory);
    ledger.abandon();
    GraphStartFailure {
        kind: Lane::failure_kind(StartFailureKind::ProviderStart(kind)),
        detail,
        running,
        provider_retained_bytes: snapshot.retained_bytes(),
        provider_retained_allocation_count: snapshot.retained_allocation_count(),
        provider_execution_release,
    }
}

macro_rules! start_failure_kind {
    ($kind:ident, $debug_name:literal) => {
        const FAILURE_NAME: &'static str = $debug_name;

        fn failure_kind(kind: StartFailureKind) -> Self::FailureKind {
            use super::provider_start::WorthQueryManagedProviderStartFailureKind as Provider;
            match kind {
                StartFailureKind::ForeignAdvancementPhase => $kind::ForeignAdvancementPhase,
                StartFailureKind::MissingInstalledProvider => $kind::MissingInstalledProvider,
                StartFailureKind::ProviderSupportMismatch => $kind::ProviderSupportMismatch,
                StartFailureKind::InvalidStepContract => $kind::InvalidStepContract,
                StartFailureKind::StepContract(cause) => $kind::StepContract(cause),
                StartFailureKind::ProviderStart(cause) => match cause {
                    Provider::Rejected => $kind::ProviderStart,
                    Provider::Panicked => $kind::ProviderStartPanicked,
                    Provider::ContractDenied => $kind::ProviderStartContractDenied,
                    Provider::MemoryLeaked => $kind::ProviderStartMemoryLeaked,
                    Provider::ProviderExecutionReleaseRecoveryRequired => {
                        $kind::ProviderStartReleaseRecoveryRequired
                    }
                },
            }
        }
    };
}

pub(super) use start_failure_kind;
