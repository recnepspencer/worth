//! Resume an unfinished successor, and hand a queue frame's unfinished
//! successors to registry custody on their own rows.

use worth_query_execution_runtime::facade::ports::AdvancementPhaseInternalPort as _;
mod local_resume;

use super::super::progression::PerformedMembers;
use super::*;
use crate::domain_computation::primary_graph::application_output_demand::HeldRequiredSuccessor;
use crate::domain_computation::primary_graph::application_output_demand::OutputRowStage;
use crate::domain_computation::primary_graph::application_output_demand::WorthQueryOutputDemandKey;
use crate::domain_computation::primary_graph::WorthQueryAdvancementPhase;
pub use local_resume::resume as resume_local;

/// The registry's copy of one frame successor and the custody it is funded by.
pub struct HeldFrameSuccessor<Schema>
where
    Schema: ApplicationSchema,
{
    pub progress: RequiredFreshProgress<Schema>,
    // Declared after `progress`: the ticket refunds after its storage frees.
}

pub fn held_key<Schema>(held: &HeldRequiredSuccessor) -> Option<&WorthQueryOutputDemandKey>
where
    Schema: ApplicationSchema + 'static,
{
    held.downcast_ref::<HeldFrameSuccessor<Schema>>()
        .map(|held| held.progress.interest().key())
}

impl<Schema> RequiredContinuations<Schema>
where
    Schema: ApplicationSchema + 'static,
{
    /// The entry of the successor that refreshes `key`'s row, if any.
    fn position_of(
        &self,
        key: &WorthQueryOutputDemandKey,
    ) -> Result<Option<usize>, WorthQueryOutputDemandDenial> {
        Ok(self
            .entries
            .iter()
            .rposition(|entry| entry.interest().key() == key))
    }

    /// A queue frame ends with its wave. Each successor moves to registry
    /// custody on its own row, so a later advance can finish that row; the
    /// registry drops one whose row is already Ready, which outlives it for
    /// the owners that rejoin it.
    pub fn hold_unfinished(mut self, registry: &WorthQueryOutputDemandRegistry) {
        for progress in std::mem::take(&mut self.entries) {
            let held: HeldRequiredSuccessor = Box::new(HeldFrameSuccessor { progress });
            drop(registry.hold_required_successor(held, held_key::<Schema>));
        }
    }
}

/// What resuming the successor of a dependent's upstream row left the wave.
pub enum HeldUpstream {
    /// The successor finished with the row's Ready.
    Ready(SelectedReadyReadmission),
    /// The successor deferred, or none was held.
    Unfinished,
    /// The World superseded the successor before it published. The Ready it
    /// replaced answers for the occurrence again; certify the row once more.
    GaveBack,
}

pub enum ContinuationCustody<'a, Schema: ApplicationSchema> {
    Caller(&'a mut RequiredContinuations<Schema>, &'a mut usize),
    Queue(&'a mut RequiredContinuations<Schema>),
}

/// Resume the successor that refreshes `key`'s row: from `custody`, or from
/// the registry, where a queue frame left it. A finished successor is
/// `custody`'s newest entry: the predecessor edge its dependents still name
/// resolves through it. One whose source moved before it published is
/// dropped, and its occurrence goes back to the Ready it replaced.
pub fn resume_held_upstream<Schema>(
    phase: &WorthQueryAdvancementPhase<'_>,

    runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    principal: &WorthQueryAuthenticatedExternalPrincipal<Schema>,
    request: &WorthQueryRequestScope,
    branch: crate::basis::WorthQueryProductBranch,
    invocation: &worth_query_execution_lineage::facade::domain_computation::primary_graph::application_contribution::WorthQueryProducerCommitAuthority,
    custody: ContinuationCustody<'_, Schema>,
    key: &WorthQueryOutputDemandKey,

    performed: &std::cell::RefCell<PerformedMembers>,
) -> Result<HeldUpstream, WorthQueryOutputDemandDenial>
where
    Schema: ApplicationSchema + 'static,
{
    let (custody, caller_contacts) = match custody {
        ContinuationCustody::Caller(custody, contacts) => (custody, Some(contacts)),
        ContinuationCustody::Queue(custody) => (custody, None),
    };
    if let Some(index) = custody.position_of(key)? {
        return local_resume::resume(
            phase,
            runtime,
            principal,
            request,
            branch,
            custody,
            caller_contacts,
            index,
            invocation,
            performed,
        );
    }

    let Some(held) = runtime
        .runtime
        .output_demands
        .take_published_held_successor(key)?
    else {
        return Ok(HeldUpstream::Unfinished);
    };
    resume_registry_successor(
        phase, runtime, principal, request, branch, invocation, custody, held, performed,
    )
}

// Both ordinary required-upstream resume and frozen thaw move the same successor.
pub fn resume_registry_successor<Schema: ApplicationSchema + 'static>(
    phase: &WorthQueryAdvancementPhase<'_>,
    runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    principal: &WorthQueryAuthenticatedExternalPrincipal<Schema>,
    request: &WorthQueryRequestScope,
    branch: crate::basis::WorthQueryProductBranch,
    invocation: &worth_query_execution_lineage::facade::domain_computation::primary_graph::application_contribution::WorthQueryProducerCommitAuthority,
    custody: &mut RequiredContinuations<Schema>,
    held: HeldRequiredSuccessor,

    performed: &std::cell::RefCell<PerformedMembers>,
) -> Result<HeldUpstream, WorthQueryOutputDemandDenial> {
    let mut held = held.downcast::<HeldFrameSuccessor<Schema>>().map_err(|_| {
        WorthQueryOutputDemandDenial::new(
            super::super::WorthQueryOutputDemandDenialKind::ForeignDemand,
            "held successor belongs to another schema",
        )
    })?;

    let result = held.progress.resume(
        phase, runtime, principal, request, branch, invocation, performed,
    );
    held.progress.report_caller_contacts(None);
    let key = held.progress.interest().key();
    let ready = match result {
        Ok(Some(ready)) => ready,
        Err(stop)
            if superseded(&stop)
                && runtime
                    .runtime
                    .output_demands
                    .give_back_replaced_ready(key)? =>
        {
            drop(stop);
            drop(held);
            return Ok(HeldUpstream::GaveBack);
        }
        // Refused custody ends the frame, retaining a real delivery owner or
        // closing an undelivered row that no entry can now finish.
        Err(stop) if super::progress::refused_custody(&stop) => {
            drop(held);
            return Err(stop);
        }
        unfinished => {
            // An unfinished successor returns to its row, which drops it if
            // the row has moved on meanwhile.
            drop(
                runtime
                    .runtime
                    .output_demands
                    .hold_required_successor(held, held_key::<Schema>),
            );
            return unfinished.map(|_| HeldUpstream::Unfinished);
        }
    };
    let HeldFrameSuccessor { progress, .. } = *held;
    let slot = custody.prepare_slot(&runtime.runtime.output_demands)?;

    slot.push(progress);
    Ok(HeldUpstream::Ready(ready))
}

/// Only the World superseding the successor gives its occurrence back; any
/// other stop is the wave's to report.
fn superseded(stop: &WorthQueryOutputDemandDenial) -> bool {
    stop.kind() == super::super::WorthQueryOutputDemandDenialKind::Superseded
}

impl<Schema> RequiredFreshProgress<Schema>
where
    Schema: ApplicationSchema + 'static,
{
    /// Run the successor's row again and drive its checkpoint to Ready. A
    /// row already Ready is not run again. Unlike wave_execution's fresh-slot
    /// loop, this resumes existing continuation custody; both use paid turns.
    pub fn resume(
        &mut self,
        phase: &WorthQueryAdvancementPhase<'_>,

        runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        principal: &WorthQueryAuthenticatedExternalPrincipal<Schema>,
        request: &WorthQueryRequestScope,
        branch: crate::basis::WorthQueryProductBranch,
        invocation: &worth_query_execution_lineage::facade::domain_computation::primary_graph::application_contribution::WorthQueryProducerCommitAuthority,

        performed: &std::cell::RefCell<PerformedMembers>,
    ) -> Result<Option<SelectedReadyReadmission>, WorthQueryOutputDemandDenial> {
        let registry = &runtime.runtime.output_demands;
        if registry
            .interest_ready_readmission(self.interest())?
            .is_some()
        {
            return Ok(None);
        }
        // Complete the already committed change before testing the producer's
        // frozen source again. A later source edit can require a fresh producer,
        // but it cannot erase the checkpoint or its exact scheduling identity.
        // The required wave still proves Current after this Ready delivery.
        if !matches!(
            registry.row_stage_admitted(self.interest())?,
            OutputRowStage::Published | OutputRowStage::PublicationPending
        ) {
            self.successor.resume(
                phase, runtime, principal, request, branch, invocation, performed,
            )?;
        }
        loop {
            let stage = match self.checkpoint().inspect(registry)? {
                WaveCheckpointTurn::Current(ready) => return Ok(Some(ready.into_readmission())),
                WaveCheckpointTurn::Awaiting(stage) => stage,
            };
            if !stage.advance(phase, runtime, request, principal, invocation)? {
                return Ok(None);
            }
        }
    }
}

impl<Schema: ApplicationSchema + 'static> RequiredFreshProgress<Schema> {
}

impl<Schema, Family> TypedRequiredSuccessor<Schema, Family>
where
    Schema: ApplicationSchema + 'static,
    Family: WorthQueryProducerOutputFamily<Schema>,
    FamilySourceValue<Schema, Family>:
        WorthQueryApplicationProjection<Schema, FamilySourceQuery<Schema, Family>> + 'static,
    FamilySourceQuery<Schema, Family>: 'static,
{
    /// Advance the typed demand from its frozen source under the commit
    /// authority that issued it.
    pub(crate) fn run_again(
        &mut self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        phase: &WorthQueryAdvancementPhase<'_>,

        runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        principal: &WorthQueryAuthenticatedExternalPrincipal<Schema>,
        request: &WorthQueryRequestScope,
        branch: crate::basis::WorthQueryProductBranch,
        invocation: &worth_query_execution_lineage::facade::domain_computation::primary_graph::application_contribution::WorthQueryProducerCommitAuthority,
        performed: &std::cell::RefCell<PerformedMembers>,
    ) -> Result<WorthQueryOutputDemandAdvance, WorthQueryOutputDemandDenial> {
        let demand = self.demand.as_mut().ok_or_else(|| {
            WorthQueryOutputDemandDenial::new(
                super::super::WorthQueryOutputDemandDenialKind::RequiredSuccessorStateUnavailable,
                "required successor has no admitted demand",
            )
        })?;

        let authority = demand
            .progression_provenance
            .required()
            .ok_or_else(|| {
                WorthQueryOutputDemandDenial::new(
                    super::super::WorthQueryOutputDemandDenialKind::RequiredSuccessorStateUnavailable,
                    "required successor has no execution provenance",
                )
            })?
            .commit_authority()
            .clone();
        runtime.advance_retained_with_commit_authority(
            execution,
            phase,
            demand,
            principal,
            request,
            branch,
            authority,
            performed,
        )
    }
}

mod court_doors_for_test {
    use super::*;

    impl<Schema, Family> TypedRequiredSuccessor<Schema, Family>
    where
        Schema: ApplicationSchema + 'static,
        Family: WorthQueryProducerOutputFamily<Schema>,
        FamilySourceValue<Schema, Family>:
            WorthQueryApplicationProjection<Schema, FamilySourceQuery<Schema, Family>> + 'static,
        FamilySourceQuery<Schema, Family>: 'static,
    {
        #[doc(hidden)]
        pub fn run_again_for_test(
            &mut self,
            execution: &worth_execution::ExecutionRequest<'_, '_>,
            phase: &WorthQueryAdvancementPhase<'_>,
            runtime: &dyn crate::ports::ApplicationRuntimeRef<Schema>,
            principal: &WorthQueryAuthenticatedExternalPrincipal<Schema>,
            request: &WorthQueryRequestScope,
            branch: crate::basis::WorthQueryProductBranch,
            invocation: &worth_query_execution_lineage::facade::domain_computation::primary_graph::application_contribution::WorthQueryProducerCommitAuthority,
            performed: &std::cell::RefCell<PerformedMembers>,
        ) -> Result<WorthQueryOutputDemandAdvance, WorthQueryOutputDemandDenial> {
            Self::run_again(
                self,
                execution,
                phase,
                runtime.runtime_inner(),
                principal,
                request,
                branch,
                invocation,
                performed,
            )
        }
    }
}
