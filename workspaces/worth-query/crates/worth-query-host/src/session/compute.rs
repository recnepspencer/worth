//! Candidate simulation under the Session's request budget and current authority.

use worth_query_declaration::facade::{
    application_operation::{
        ApplicationMutationBinding, ApplicationMutationIntent, ApplicationMutationScopeResolution,
        BranchedMutationBinding, NoApplicationMutationSource,
    },
    application_program::ApplicationProgramDefinition,
    application_schema::ApplicationSchema,
};
use worth_query_publication::facade::application_entry::WorthQueryApplicationMutationOutcome;
use worth_relational::facade::mvcc::DiscardedRelationalCommitCandidate;

use super::{
    execution::{automatic::AutoMutationMode, map_mutation_outcome},
    WorthQueryAutoIdempotencyKey, WorthQueryHostSession, WorthQuerySessionRunDenial,
};

/// Query evidence that the prepared Native candidate was discarded before publication.
#[derive(Debug, Clone, Eq, PartialEq)]
pub struct WorthQueryDryRunReceipt(DiscardedRelationalCommitCandidate);

impl WorthQueryDryRunReceipt {
    pub fn released_record_reservation_count(&self) -> usize {
        self.0.released_record_reservation_count()
    }
}

pub struct SessionCompute<'call, 'home, Schema: ApplicationSchema, Program> {
    session: &'call WorthQueryHostSession<'home, Schema, Program>,
}

impl<'home, Schema: ApplicationSchema, Program> WorthQueryHostSession<'home, Schema, Program> {
    pub fn compute(&self) -> SessionCompute<'_, 'home, Schema, Program> {
        SessionCompute { session: self }
    }
}

impl<Schema, Program> SessionCompute<'_, '_, Schema, Program>
where
    Schema: ApplicationSchema,
    Program: ApplicationProgramDefinition<Schema>,
{
    /// Run a sourceless intent through Query and Native preparation and discard
    /// the candidate before World opens a publication.
    pub fn dry_run<Intent>(
        &self,
        intent: Intent,
    ) -> Result<
        WorthQueryDryRunReceipt,
        WorthQuerySessionRunDenial<<Intent::Binding as ApplicationMutationBinding<Schema>>::Denial>,
    >
    where
        Intent: ApplicationMutationIntent<Schema> + Clone + Send + Sync,
        Intent::Binding:
            BranchedMutationBinding<Schema, SourceExpectation = NoApplicationMutationSource>,
        <Intent::Binding as ApplicationMutationBinding<Schema>>::Input: Clone + Send + Sync,
        <Intent::Binding as ApplicationMutationBinding<Schema>>::IdempotencyKey:
            WorthQueryAutoIdempotencyKey,
        <Intent::Binding as ApplicationMutationBinding<Schema>>::ScopeBinding:
            ApplicationMutationScopeResolution<
                Schema,
                <Intent::Binding as ApplicationMutationBinding<Schema>>::PrincipalIdentity,
            >,
    {
        use worth_query_execution::facade::primary_graph::WorthQueryApplicationUncommitted;
        match self
            .session
            .advance_auto_intent(intent, AutoMutationMode::DryRun)?
            .into_mutation_outcome()
        {
            WorthQueryApplicationMutationOutcome::Commit(
                WorthQueryApplicationUncommitted::NoEffect(evidence),
            ) => evidence
                .into_dry_run()
                .map(WorthQueryDryRunReceipt)
                .map_err(|evidence| {
                    WorthQuerySessionRunDenial::Uncommitted(Box::new(
                        WorthQueryApplicationUncommitted::NoEffect(evidence),
                    ))
                }),
            outcome => match map_mutation_outcome(outcome) {
                Err(denial) => Err(denial),
                Ok(committed) => Err(WorthQuerySessionRunDenial::AlreadyCommitted(Box::new(
                    committed.receipt,
                ))),
            },
        }
    }
}

mod demand;
mod managed;

pub use managed::{
    ComputeBudget, ComputeProgress, ManagedComputeDenial, ManagedComputeHandle, ManagedComputeJob,
    ManagedComputeStep,
};
