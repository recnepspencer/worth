//! A declined discovery read at the same qualification boundary as real support.
use std::ops::ControlFlow;
use worth_execution::ExecutionRequest;
use worth_query_execution::facade::primary_graph::{
    WorthQueryApplicationAttemptDenial, WorthQueryApplicationAttemptDenialKind,
    WorthQueryInvariantExecutionFailure,
};
use worth_query_execution_attempt::facade::ports::CandidateReadSupportPort;
use worth_query_execution_attempt::facade::primary_graph::{
    provider::{
        CandidateReadSupport, ClosedCoupledInvariantReceipts, CoupledApplicationMember,
        CoupledProducerAssembly, WorthQueryCoupledRoot, WorthQueryPrimaryGraphProvider,
        WorthQuerySettlementCoupledRoot,
    },
    WorthQueryApplicationObservedFact,
};
use worth_relational::facade::{
    identity::EntityId,
    mvcc::{
        RelationalAuthoredCoupledCandidate, RelationalAuthoredCoupledProducerAssembly,
        RelationalCoupledAssemblyFailure, ValidatedRelationalProposal,
    },
    runtime::{RelationalAppliedCandidateReadIdentity, RelationalPinnedRead, RelationalRuntime},
    snapshots::SnapshotHandle,
};

type Pin = RelationalPinnedRead<RelationalAppliedCandidateReadIdentity>;

pub(super) struct RefusingSettlement<'a> {
    assembly: &'a dyn CoupledProducerAssembly,
    provider: &'a WorthQueryPrimaryGraphProvider,
    subject: EntityId,
    root: WorthQueryCoupledRoot,
}

impl<'a> RefusingSettlement<'a> {
    pub(super) fn new(
        assembly: &'a dyn CoupledProducerAssembly,
        provider: &'a WorthQueryPrimaryGraphProvider,
        subject: EntityId,
    ) -> Self {
        Self {
            assembly,
            provider,
            subject,
            root: WorthQueryCoupledRoot::settlement(),
        }
    }
}

impl RelationalAuthoredCoupledProducerAssembly for RefusingSettlement<'_> {
    fn assemble(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        candidate: &mut RelationalAuthoredCoupledCandidate<'_>,
    ) -> Result<ControlFlow<()>, RelationalCoupledAssemblyFailure> {
        self.provider
            .reset_candidate_read_support(&self.root)
            .unwrap();
        let pin = candidate.pin_source(execution).unwrap();
        self.provider
            .retain_candidate_read_support(
                execution,
                &self.root,
                self.subject,
                0,
                None,
                CandidateReadSupport::Query(Box::new(RefusedRead(pin))),
            )
            .unwrap();
        self.assembly.assemble(execution, candidate)
    }
}

impl CoupledProducerAssembly for RefusingSettlement<'_> {
    fn is_authored_edit(&self) -> bool {
        false
    }
    fn settlement_root(&self) -> Option<&WorthQuerySettlementCoupledRoot> {
        self.root.settlement_root()
    }
    fn authored_stage_sources(&self) -> Vec<EntityId> {
        Vec::new()
    }
    fn prepared_members(&self) -> Vec<CoupledApplicationMember> {
        self.assembly.prepared_members()
    }
    fn invariant_requirements(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        provider: &WorthQueryPrimaryGraphProvider,
        candidate: &ValidatedRelationalProposal,
    ) -> Result<
        Vec<worth_query_installation::facade::WorthQueryInstalledInvariantExecutionRequirement>,
        WorthQueryInvariantExecutionFailure,
    > {
        self.assembly
            .invariant_requirements(execution, provider, candidate)
    }
    fn admit_validated(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        provider: &WorthQueryPrimaryGraphProvider,
        receipts: &ClosedCoupledInvariantReceipts<'_>,
    ) -> Result<(), WorthQueryInvariantExecutionFailure> {
        self.assembly.admit_validated(execution, provider, receipts)
    }
}

struct RefusedRead(Pin);
impl CandidateReadSupportPort for RefusedRead {
    fn subject(&self) -> &str {
        "settlement discovery"
    }
    fn pin(&self) -> &Pin {
        &self.0
    }
    fn changed_fact(
        &self,
        _: &ExecutionRequest<'_, '_>,
        _: &RelationalRuntime,
        _: &SnapshotHandle,
        _: &Pin,
        _: &Pin,
    ) -> Result<Option<&WorthQueryApplicationObservedFact>, WorthQueryApplicationAttemptDenial>
    {
        Err(WorthQueryApplicationAttemptDenial::new(
            WorthQueryApplicationAttemptDenialKind::ForeignPhase,
            self.subject(),
        ))
    }
}
