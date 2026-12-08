//! One Native candidate owns the declared authored stages and required producer wave.
use super::authored_edit::{AuthoredCandidateRound, CapturedAuthoredEditStage};
use super::producer::execution::{CoupledSourceReadStop, PreparedCoupledWriter};
use super::producer::{
    execution, registry, synchronous_outputs, WorthQueryOutputDemandDenial,
    WorthQueryOutputDemandDenialKind,
};
use crate::domain_computation::primary_graph::provider::pending_application_publication::WorthQueryPendingApplicationIdempotency;
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;
use worth_query_execution_lineage::facade::ports::CleanupRequiredInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use worth_query_installation::facade::ApplicationSchema;
mod applied_outputs;
mod assembly_round;
mod authored_stages;
mod candidate_reads;
mod discovered_stages;
mod disposal;
mod input_preparation;
mod ledger;
mod preparation;
mod qualification;
pub(in crate::domain_computation::primary_graph::application_contribution) use qualification::ReopenTarget;
mod settlement;
mod source_alignment;
mod source_selection;
mod succession;
mod verified_parents;
pub use input_preparation::{PlannedOutput, PreparedCoupledInputs};
pub(in crate::domain_computation::primary_graph::application_contribution) use qualification::AppendedMember;
pub use source_selection::SelectedCoupledSource;
mod validation;
use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::ops::ControlFlow;
use worth_query_admission::facade::authenticated_principal::{
    WorthQueryAuthenticatedExternalPrincipal, WorthQueryRequestScope,
};
use worth_relational::facade::mvcc::{
    RelationalAuthoredCoupledCandidate, RelationalAuthoredCoupledProducerAssembly,
    RelationalCoupledAssemblyFailure,
};
use {
    crate::domain_computation::primary_graph::{
        application_attempt::coupled_outputs::DeclaredCoupledOutputDemands,
        WorthQueryPrimaryGraphApplicationRuntime,
    },
    worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase,
};

pub type SettlementRoute = (&'static str, worth_relational::facade::identity::EntityId);

type SettlementDemandPlanner<'a> = dyn Fn(
        &worth_execution::ExecutionRequest<'_, '_>,
        &RelationalAuthoredCoupledCandidate<'_>,
    ) -> Result<
        (
            Vec<synchronous_outputs::CapturedSynchronousOutputs>,
            BTreeSet<SettlementRoute>,
        ),
        CoupledSourceReadStop,
    > + 'a;

pub struct CoupledApplicationAssembly<
    'a,
    'run,
    'phase,
    S: ApplicationSchema,
> {
    phase: &'run WorthQueryAdvancementPhase<'phase>,
    coordination: &'a crate::domain_computation::primary_graph::provider::WorthQueryApplicationBranchCommitCoordination<'a>,
    pub application: &'a WorthQueryPrimaryGraphApplicationRuntime<S>,
    pub principal: Option<&'a WorthQueryAuthenticatedExternalPrincipal<S>>,
    pub before: &'a crate::basis::WorthQueryProductBranchLease,
    pub request: &'a WorthQueryRequestScope,
    demands: &'a DeclaredCoupledOutputDemands,
    authored_captures: &'a [CapturedAuthoredEditStage<S>],
    settlement_demands: Option<&'a SettlementDemandPlanner<'a>>,
    settlement_roster: RefCell<BTreeSet<SettlementRoute>>,
    settlement_consumed_fresh: Cell<bool>,
    causal_merge: bool,
    root: crate::domain_computation::primary_graph::provider::WorthQueryCoupledRoot, // attempt or settlement
    rounds: RefCell<synchronous_outputs::rounds::limits::ProducerRoundBudget>,
    writers: RefCell<Vec<CoupledWriter<'run, S>>>,
    authored: RefCell<Vec<AuthoredWriter<'run, S>>>,
    denial: RefCell<Option<WorthQueryOutputDemandDenial>>,
    abort_failures: RefCell<Vec<crate::domain_computation::primary_graph::WorthQueryApplicationUncommitted>>,
    next_candidate_round: Cell<AuthoredCandidateRound>,
    /// The last assembly round ended the edit (`Break`).
    broke: std::cell::Cell<bool>,
    /// The demand that owes the work now being prepared.
    owing: RefCell<OwedDemand>,
    /// Parent outputs identified so far; the next one's read identity.
    parent_reads: std::cell::Cell<usize>,
    /// The parent outputs the route now being prepared consumes.
    consuming: RefCell<Vec<crate::domain_computation::primary_graph::provider::ParentRead>>,
    /// Retained derivations and which later appends made them suspect (R2).
    ledger: RefCell<ledger::DerivationLedger>,
    /// The route now being read derives again: no prepared or verified reuse.
    superseding: std::cell::Cell<bool>,
    /// The wave task whose discovery is now retaining support (its owner).
    discovering: std::cell::Cell<Option<(usize, bool)>>,
    /// Parent outputs some derivation consumed (R3): (parent read, consumer read).
    consumed: RefCell<worth_execution::ExecutionOrderedMap<(usize, usize), ()>>,
    /// Retentions superseded at their authenticated invalidator, to reopen.
    reopens: RefCell<Vec<qualification::Reopen>>,
    /// Aligned managed Source reads, marked by each later append (#310).
    alignments: RefCell<source_alignment::Alignments>,
    /// Name reads a decision took on the candidate (#361, #426).
    candidate_reads: RefCell<candidate_reads::CandidateReads>,
    /// Successor rounds appended: their writers took their chain's slot.
    successors: std::cell::Cell<usize>,
}
/// The applied position of the earliest stage whose effect demands some work.
/// Work demanded through it (prerequisites, discovered children, continuations
/// and the writers they prepare) shares the same cell. A route that an earlier
/// demand also reaches lowers it to that demand, so the position is a lower
/// bound: settlement by position can only refuse more, never accept a stale read.
#[derive(Clone)]
pub struct OwedDemand(std::rc::Rc<std::cell::Cell<usize>>);
impl OwedDemand {
    pub fn at(position: usize) -> Self {
        Self(std::rc::Rc::new(std::cell::Cell::new(position)))
    }
    pub fn position(&self) -> usize {
        self.0.get()
    }
    /// Coalesce another demand for the same route: the earliest one owes it.
    pub fn coalesce(&self, other: &Self) {
        self.0.set(self.position().min(other.position()));
    }
}
struct AuthoredWriter<'run, S> {
    rounds: synchronous_outputs::rounds::limits::ProducerRoundBudget,
    capture: crate::domain_computation::primary_graph::application_contribution::authored_edit::CapturedAuthoredEditStage<S>,
    physical: usize,
    position: usize,
    stage: Option<CoupledWriterStage<'run, S>>,
}
struct CoupledWriter<'run, S> {
    position: usize,
    owed: OwedDemand,
    /// The parent outputs this route's derivation consumes.
    consumes: Vec<crate::domain_computation::primary_graph::provider::ParentRead>,
    /// This route's own derived output, as its consumers carry it.
    produces: crate::domain_computation::primary_graph::provider::ParentRead,
    producer: std::sync::Arc<registry::InstalledProducerProvider<S>>,
    stage: Option<CoupledWriterStage<'run, S>>,
    meaning: worth_relational::facade::mvcc::RequiredOutputPublicationMeaning,
    /// For a successor round: its chain head's original idempotency key,
    /// which every later round re-creates in place (§1.5 Identity).
    head_key: Option<String>,
}
enum CoupledWriterStage<'run, S> {
    Inspected(
        crate::domain_computation::primary_graph::application_attempt::InspectedCoupledWriter<
            'run,
            S,
        >,
    ),
    Prepared(
        crate::domain_computation::primary_graph::application_attempt::CommitPreparedCoupledWriter<
            'run,
            S,
        >,
    ),
}
impl<'a, 'run, 'phase, S: ApplicationSchema> CoupledApplicationAssembly<'a, 'run, 'phase, S> {
    /// Every member append, successor rounds included, takes the next one.
    fn applied_position(&self) -> usize {
        self.authored.borrow().len() + self.writers.borrow().len() + self.successors.get()
    }
    pub fn with_settlement_demands(
        mut self,
        planner: &'a SettlementDemandPlanner<'a>,
        causal_merge: bool,
    ) -> Self {
        self.causal_merge = causal_merge;
        assert!(self.root.settlement_root().is_some());
        self.settlement_demands = Some(planner);
        self
    }

    pub fn new(
        phase: &'run WorthQueryAdvancementPhase<'phase>,
        coordination: &'a crate::domain_computation::primary_graph::provider::WorthQueryApplicationBranchCommitCoordination<'a>,
        application: &'a WorthQueryPrimaryGraphApplicationRuntime<S>,
        principal: Option<&'a WorthQueryAuthenticatedExternalPrincipal<S>>,
        before: &'a crate::basis::WorthQueryProductBranchLease,
        request: &'a WorthQueryRequestScope,
        demands: &'a DeclaredCoupledOutputDemands,
        root: crate::domain_computation::primary_graph::provider::WorthQueryCoupledRoot,
    ) -> Self {
        let captures = demands
            .authored_stages
            .as_ref()
            .map(|stages| {
                stages
                    .downcast_ref::<Vec<CapturedAuthoredEditStage<S>>>()
                    .map(Vec::as_slice)
                    .ok_or_else(|| {
                        WorthQueryOutputDemandDenial::new(
                            WorthQueryOutputDemandDenialKind::ForeignSettlement,
                            "authored stage capture belongs to another schema",
                        )
                    })
            })
            .transpose();
        let (authored_captures, denial) = match captures {
            Ok(captures) => (captures.unwrap_or_default(), None),
            Err(denial) => (&[][..], Some(denial)),
        };
        Self {
            phase,
            coordination,
            application,
            principal,
            before,
            request,
            demands,
            authored_captures,
            settlement_demands: None,
            causal_merge: false,
            settlement_roster: RefCell::new(Default::default()),
            settlement_consumed_fresh: Cell::new(false),
            root,
            rounds: RefCell::new(
                synchronous_outputs::rounds::limits::ProducerRoundBudget::new(demands.round_limits),
            ),
            writers: RefCell::new(Vec::new()),
            authored: RefCell::new(Vec::new()),
            denial: RefCell::new(denial),
            abort_failures: RefCell::new(Vec::new()),
            next_candidate_round: Cell::new(AuthoredCandidateRound::Initial),
            broke: std::cell::Cell::new(false),
            owing: RefCell::new(OwedDemand::at(0)),
            parent_reads: std::cell::Cell::new(0),
            consuming: RefCell::new(Vec::new()),
            ledger: RefCell::new(ledger::DerivationLedger::default()),
            superseding: std::cell::Cell::new(false),
            discovering: std::cell::Cell::new(None),
            consumed: RefCell::new(worth_execution::ExecutionOrderedMap::default()),
            reopens: RefCell::new(Vec::new()),
            alignments: RefCell::default(),
            candidate_reads: RefCell::default(),
            successors: std::cell::Cell::new(0),
        }
    }
    pub fn owing(&self) -> OwedDemand {
        self.owing.borrow().clone()
    }
    /// The work prepared next is owed by this demand.
    pub fn owe(&self, demand: &OwedDemand) {
        *self.owing.borrow_mut() = demand.clone();
    }
    /// The work prepared next is owed by a new demand at this position.
    pub fn owe_at(&self, position: usize) {
        *self.owing.borrow_mut() = OwedDemand::at(position);
    }
    pub fn retain_discovery_support(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        source: worth_relational::facade::identity::EntityId,
        support: crate::domain_computation::primary_graph::provider::CandidateReadSupport,
    ) -> Result<(), WorthQueryOutputDemandDenial> {
        self.application
            .primary_provider
            .retain_candidate_read_support(
                execution,
                &self.root,
                source,
                self.applied_position(),
                self.discovering.get(),
                support,
            )
            .map_err(execution::denial::candidate_support_denied)
    }
    /// The wave tasks whose outgoing support is equal at `current` (PR C §4).
    pub fn refresh_outgoing_support(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        current: &worth_relational::facade::runtime::RelationalPinnedRead<
            worth_relational::facade::runtime::RelationalAppliedCandidateReadIdentity,
        >,
    ) -> Result<Vec<usize>, WorthQueryOutputDemandDenial> {
        self.application
            .primary_provider
            .refresh_outgoing_read_support(execution, &self.root, self.before, current)
            .map_err(execution::denial::candidate_support_denied)
    }
    pub fn take_denial(&self) -> Option<WorthQueryOutputDemandDenial> {
        self.denial.borrow_mut().take()
    }
    /// The last round ended the edit and left neither a refusing subject nor
    /// an abort failure for the caller: the refusal was lost.
    pub fn broke_without_subject(&self) -> bool {
        self.broke.get()
            && self.denial.borrow().is_none()
            && self.abort_failures.borrow().is_empty()
    }
    fn has_resumable_publication(&self) -> bool {
        // A reserved slot only fences preparation. Member completion can
        // resume publication once the root installs the performed custody.
        matches!(
            self.application
                .primary_provider
                .inspect_pending_application_idempotency(
                    self.before.observation().lifecycle_incarnation(),
                ),
            Some(WorthQueryPendingApplicationIdempotency::Pending(_))
        )
    }

    pub fn settle_writers(
        &self, execution: &worth_execution::ExecutionRequest<'_, '_>,
        root: crate::domain_computation::primary_graph::application_attempt::WorthQueryProviderProgressionOutcome,
    ) -> crate::domain_computation::primary_graph::application_attempt::WorthQueryProviderProgressionOutcome{
        use crate::domain_computation::primary_graph::application_attempt::WorthQueryProviderProgressionOutcome as Progression;
        use crate::domain_computation::primary_graph::WorthQueryApplicationUncommitted as Uncommitted;
        let unpublished = match &root {
            Progression::ProductUnpublished(value) => Some(value),
            _ => None,
        };
        let mut failure = self.settle_authored(execution, unpublished);
        for writer in self.writers.borrow_mut().drain(..) {
            let Some(CoupledWriterStage::Prepared(prepared)) = writer.stage else {
                unreachable!("whole candidate prepares each writer before World")
            };
            let completion = prepared.completion();
            let effected = unpublished.is_some()
                || prepared.has_original_completion()
                || self.has_resumable_publication();
            let outcome = if effected {
                writer.producer.coupled_executor().complete_coupled_writer(
                    execution,
                    self.phase,
                    self.application,
                    prepared,
                    self.coordination,
                    unpublished,
                )
            } else {
                self.retain_abort_outcome(prepared.abort(execution, self.phase, self.application));
                continue;
            };
            let uncommitted = match outcome.landed() {
                Ok(landed) => {
                    if let crate::domain_computation::primary_graph::application_attempt::WorthQueryApplicationLandedCommit::Live { receipt } = &landed {
                        execution::contact_observation::record_live_completion(
                            self.application, execution, &writer.producer.declaration.identity,
                            completion.source().root(), receipt, self.before,
                            match &root { Progression::Committed(receipt) => Some(receipt.original_publication()), _ => None },
                        );
                    }
                    completion.complete(landed);
                    continue;
                }
                Err(Uncommitted::ProductUnpublished(_)) => continue,
                Err(failure) => failure,
            };
            failure = Some(match (failure.take(), uncommitted) {
                (Some(prior), Uncommitted::CleanupRequired(cleanup)) => {
                    let (_, cleanup) = cleanup.into_parts();
                    Uncommitted::CleanupRequired(crate::domain_computation::primary_graph::application_attempt::WorthQueryApplicationCleanupRequired::from_parts(prior.into(), cleanup))
                }
                (Some(prior), _) => prior,
                (None, failure) => failure,
            });
        }
        self.finish_abort(failure.map(Progression::CoupledFailure).unwrap_or(root))
    }
    pub fn authorize_members(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        coordination: &crate::domain_computation::primary_graph::provider::WorthQueryApplicationBranchCommitCoordination<'_>,
    ) -> Result<(), worth_query_execution_runtime::facade::WorthQueryOperationAuthorizationDenial>
    {
        for writer in self.authored.borrow().iter() {
            let Some(CoupledWriterStage::Prepared(prepared)) = writer.stage.as_ref() else {
                unreachable!("validated authored stage")
            };
            writer.capture.executor.authorize(
                prepared,
                execution,
                self.application,
                coordination,
            )?;
        }
        for writer in self.writers.borrow().iter() {
            let Some(CoupledWriterStage::Prepared(approved)) = writer.stage.as_ref() else {
                unreachable!("validated group contains approved writers")
            };
            writer
                .producer
                .coupled_executor()
                .authorize_coupled_writer(execution, self.application, approved, coordination)?;
        }
        Ok(())
    }
}
