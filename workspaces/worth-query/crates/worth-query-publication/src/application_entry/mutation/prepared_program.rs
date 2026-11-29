//! A program-gated candidate retained between preparation and publication.
use worth_query_execution::facade::application_contribution::WorthQueryAdvancementPhase as AdvancementPhase;
use worth_query_execution::publication_boundary::WorthQueryAdvancementDenialCommitExt as _;

use worth_query_declaration::facade::application_operation::{
    ApplicationMutationBinding, ApplicationMutationIntent, ApplicationMutationScopeResolution,
};
use worth_query_declaration::facade::application_program::ApplicationProgramDefinition;
use worth_query_execution::facade::application_installation::{
    WorthQueryProgramApplicationRuntime, WorthQueryProgramOwner, WorthQuerySelectedProgramOwner,
};
use worth_query_execution::facade::runtime::ExecutionAllocationPolicy;
use worth_query_installation::facade::ApplicationSchema;

use super::{
    commit_binding::WorthQueryMutationCommitBinding,
    preparation::{CandidatePreparation, PreparedCandidate},
    WorthQueryApplicationMutationOutcome, WorthQueryApplicationMutationRequestWithIdempotency,
};
use crate::application_entry::WorthQueryApplicationRequestMutationDenial;
mod authentication;

/// Preparation either retains an unpublished candidate or settles without a new result.
pub enum WorthQueryApplicationProgramMutationPreparation<
    'request,
    'application,
    Schema: ApplicationSchema,
    Binding: ApplicationMutationBinding<Schema>,
    Program: ApplicationProgramDefinition<Schema>,
> {
    Prepared(WorthQueryPreparedProgramMutation<'request, 'application, Schema, Binding, Program>),
    Settled(WorthQueryApplicationMutationOutcome<Binding::Denial, Binding::Result>),
}

/// An installed handler candidate and its exact platform read set, awaiting commit.
///
/// Preparation has no effects and registers no idempotency outcome. Dropping this
/// handle discards the candidate. The request remains borrowed so the input and
/// key cannot change; no branch commit lane is held. The result is private until
/// `commit` compares the captured basis, current authority and selected program.
/// Ordinary candidates may publish after unrelated edits when their sealed facts,
/// current authority, selected program, Signal and Correspondence remain equal.
/// Definition and exact-parent candidates retain their original basis. A further
/// head change after readmission still fails the native publication comparison.
///
/// An unpublished result cannot be extracted:
///
/// ```compile_fail,E0616
/// use worth_query_publication::facade::application_entry::WorthQueryPreparedProgramMutation;
/// use worth_query_declaration::facade::{application_operation::ApplicationMutationBinding,
///     application_program::ApplicationProgramDefinition};
/// use worth_query_installation::facade::ApplicationSchema;
/// fn extract<Schema: ApplicationSchema, Binding: ApplicationMutationBinding<Schema>,
///     Program: ApplicationProgramDefinition<Schema>>(
///     candidate: WorthQueryPreparedProgramMutation<'_, '_, Schema, Binding, Program>,
/// ) { let _result = candidate.candidate.result; }
/// ```
///
/// The supported transition publishes only through comparison:
///
/// ```
/// use worth_query_publication::facade::application_entry::{
///     WorthQueryApplicationMutationOutcome, WorthQueryPreparedProgramMutation};
/// use worth_query_declaration::facade::{application_operation::ApplicationMutationBinding,
///     application_program::ApplicationProgramDefinition};
/// use worth_query_installation::facade::ApplicationSchema;
/// use worth_query_execution::facade::runtime::ExecutionAllocationPolicy;
/// fn publish<Schema: ApplicationSchema, Binding: ApplicationMutationBinding<Schema>,
///     Program: ApplicationProgramDefinition<Schema>>(
///     candidate: WorthQueryPreparedProgramMutation<'_, '_, Schema, Binding, Program>,
///     allocation_policy: ExecutionAllocationPolicy<'_, '_>,
/// ) -> WorthQueryApplicationMutationOutcome<Binding::Denial, Binding::Result>
/// where Binding::Input: Clone + Send + Sync { candidate.commit(allocation_policy) }
/// ```
pub struct WorthQueryPreparedProgramMutation<
    'request,
    'application,
    Schema: ApplicationSchema,
    Binding: ApplicationMutationBinding<Schema>,
    Program: ApplicationProgramDefinition<Schema>,
> {
    candidate: PreparedCandidate<'request, Schema, Binding>,
    application: &'application WorthQueryProgramApplicationRuntime<Schema, Program>,
    selected_owner: Option<WorthQuerySelectedProgramOwner<'application, Schema>>,
}

impl<Schema, Binding, Program> WorthQueryPreparedProgramMutation<'_, '_, Schema, Binding, Program>
where
    Schema: ApplicationSchema,
    Binding: ApplicationMutationBinding<Schema>,
    Binding::Input: Clone + Send + Sync,
    Program: ApplicationProgramDefinition<Schema>,
{
    /// Consumes this candidate through the authoritative program commit path.
    /// Denial, cancellation and duplicate replay never release the candidate result.
    pub fn commit(
        self,
        allocation_policy: ExecutionAllocationPolicy<'_, '_>,
    ) -> WorthQueryApplicationMutationOutcome<Binding::Denial, Binding::Result> {
        self.commit_report(allocation_policy).into_outcome()
    }

    /// Publishes once, retaining the original preparation's work even on duplicate commit.
    pub fn commit_report(
        self,
        allocation_policy: ExecutionAllocationPolicy<'_, '_>,
    ) -> super::WorthQueryApplicationMutationAttemptReport<
        WorthQueryApplicationMutationOutcome<Binding::Denial, Binding::Result>,
    > {
        let scope = self.candidate.program.request_scope().clone();
        let runtime = self.application.runtime();
        let work = self.candidate.decision_work;
        runtime
            .with_funded_application_advancement(&scope, allocation_policy, |phase| {
                self.commit_report_in_advancement(&phase, allocation_policy)
            })
            .unwrap_or_else(|cause| {
                super::WorthQueryApplicationMutationAttemptReport::new(
                    WorthQueryApplicationMutationOutcome::Commit(cause.into_uncommitted()),
                    work,
                )
            })
    }

    /// Commit within the application's existing phase, with allocation from
    /// that request or a bounded descendant. Foreign phase custody refuses first.
    pub fn commit_report_in_advancement(
        self,
        phase: &AdvancementPhase<'_>,
        allocation_policy: ExecutionAllocationPolicy<'_, '_>,
    ) -> super::WorthQueryApplicationMutationAttemptReport<
        WorthQueryApplicationMutationOutcome<Binding::Denial, Binding::Result>,
    > {
        self.resolve_in_advancement(phase, allocation_policy, ProgramMutationMode::Publish)
    }

    /// Run the installed candidate's commit-boundary checks and discard it.
    /// A successful dry-run returns the typed dry-run no-effect evidence.
    pub fn dry_run_in_advancement(
        self,
        phase: &AdvancementPhase<'_>,
        allocation_policy: ExecutionAllocationPolicy<'_, '_>,
    ) -> WorthQueryApplicationMutationOutcome<Binding::Denial, Binding::Result> {
        self.resolve_in_advancement(phase, allocation_policy, ProgramMutationMode::DryRun)
            .into_outcome()
    }

    fn resolve_in_advancement(
        self,
        phase: &AdvancementPhase<'_>,
        allocation_policy: ExecutionAllocationPolicy<'_, '_>,
        mode: ProgramMutationMode,
    ) -> super::WorthQueryApplicationMutationAttemptReport<
        WorthQueryApplicationMutationOutcome<Binding::Denial, Binding::Result>,
    > {
        if let Err(cause) =
            phase.checked_execution_request_for(self.application.runtime().product_runtime())
        {
            return super::WorthQueryApplicationMutationAttemptReport::new(
                WorthQueryApplicationMutationOutcome::Commit(cause.into_uncommitted()),
                self.candidate.decision_work,
            );
        }
        let PreparedCandidate {
            program,
            result,
            identities,
            extension,
            decision_work,
            principal: _,
        } = self.candidate;
        let binding = WorthQueryMutationCommitBinding::new(&identities, extension);
        let outcome = match self.selected_owner {
            Some(owner) => advance_program_action(&owner, phase, program, &binding, allocation_policy, mode),
            None => advance_program_action(self.application, phase, program, &binding, allocation_policy, mode),
        };
        let outcome = match outcome.landed() {
            Ok(worth_query_execution::facade::primary_graph::WorthQueryApplicationLandedCommit::Live { receipt }) => {
                WorthQueryApplicationMutationOutcome::Committed { receipt, result }
            }
            Ok(worth_query_execution::facade::primary_graph::WorthQueryApplicationLandedCommit::Recovered(receipt)) => WorthQueryApplicationMutationOutcome::RecoveredCommitted(receipt),
                    Err(uncommitted) => WorthQueryApplicationMutationOutcome::Commit(uncommitted),
        };
        super::WorthQueryApplicationMutationAttemptReport::new(outcome, decision_work)
    }
}

enum ProgramMutationMode {
    Publish,
    DryRun,
}

fn advance_program_action<Schema, Binding>(
    owner: &impl WorthQueryProgramOwner<Schema>,
    phase: &AdvancementPhase<'_>,
    program: worth_query_execution::facade::primary_graph::WorthQueryApplicationEffectProgram<
        Schema, Binding::Operation, Binding::Input,
        <Binding::ScopeBinding as worth_query_declaration::facade::application_operation::ApplicationMutationScopeBinding<Schema>>::Scope,
    >,
    binding: &WorthQueryMutationCommitBinding<'_, '_, Schema, Binding>,
    allocation: ExecutionAllocationPolicy<'_, '_>,
    mode: ProgramMutationMode,
) -> worth_query_execution::facade::primary_graph::WorthQueryApplicationCommitOutcome
where
    Schema: ApplicationSchema,
    Binding: ApplicationMutationBinding<Schema>,
    Binding::Input: Clone + Send + Sync,
{
    let extend = |idempotency| binding.extension().apply(idempotency);
    match mode {
        ProgramMutationMode::Publish => owner.commit_program_action_in_advancement(
            phase, program, binding.identities(), extend, allocation,
        ),
        ProgramMutationMode::DryRun => owner.dry_run_program_action_in_advancement(
            phase, program, binding.identities(), extend, allocation,
        ),
    }
}

mod capability_preparation;
mod preparation;
