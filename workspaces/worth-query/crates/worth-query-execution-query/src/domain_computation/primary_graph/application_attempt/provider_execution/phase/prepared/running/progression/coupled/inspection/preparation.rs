//! Retain the real staged protocol until the root's one World transition settles it.
use super::*;
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use worth_query_execution_runtime::facade::ports::SessionPrepareOutcomeInternalPort as _;
pub struct CommitPreparedCoupledWriter<'run, S> {
    pub(super) custody: CoupledWriterCustody<S>,
    pub prepared:
        crate::domain_computation::provider_session::WorthQueryPreparedProposedCommit<'run>,
}
impl<'run, S: ApplicationSchema> ApprovedCoupledWriter<'run, S> {
    pub fn prepare(
        self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        phase: &WorthQueryAdvancementPhase<'_>,
        application: &WorthQueryPrimaryGraphApplicationRuntime<S>,
        coordination: &crate::domain_computation::primary_graph::provider::WorthQueryApplicationBranchCommitCoordination<'_>,
    ) -> Result<CommitPreparedCoupledWriter<'run, S>, WorthQueryApplicationCommitOutcome> {
        let Self {
            mut custody,
            candidate,
        } = self;
        let terminal = candidate.provider_session_terminal_binding();
        let pin = custody
            .lease
            .applied_projection()
            .expect("coupled handler retains its actual applied pin")
            .clone();
        let control = crate::domain_computation::primary_graph::application_attempt::retained_decision_facts::StorageControl::new(execution.allocation_policy(), Some(&custody.request));
        let prepared = candidate.compare_and_prepare(|authority, fresh| {
            application
                .runtime
                .primary_provider
                .recompare_application_read_set_on_image(
                    execution,
                    authority,
                    fresh,
                    Some(&pin),
                    custody.own_outputs.as_ref(),
                    control,
                )
        });
        match prepared {
            Ok(prepared) => Ok(CommitPreparedCoupledWriter { custody, prepared }),
            Err(compared) => {
                let context = custody.authority.comparison(WriterComparison {
                    provider: &application.runtime.primary_provider,
                    original_completion: &custody.original_completion,
                    product: custody.lease.product().publication_binding(),
                    dispatch_outbox: custody.dispatch_outbox.take(),
                    terminal,
                    coordination,
                });
                let outcome = super::super::super::commit_resolution::finish_authorized_compare(
                    execution, compared, context,
                );
                Err(custody.finish(execution, phase, application, outcome))
            }
        }
    }
}
impl<S: ApplicationSchema> CommitPreparedCoupledWriter<'_, S> {
    pub fn completion(
        &self,
    ) -> crate::domain_computation::primary_graph::output_lineage::CoupledOutputCompletion {
        self.custody
            .completion
            .as_ref()
            .expect("producer completion belongs to a producer member")
            .clone()
    }
    pub fn terminal_binding(
        &self,
    ) -> crate::domain_computation::provider_session::WorthQueryProviderSessionTerminalBinding {
        self.prepared.terminal_binding()
    }
    pub fn authored_member(
        &self,
        stage: usize,
        identity: worth_query_declaration::facade::application_operation::ApplicationEditStageIdentity,
        source: worth_relational::facade::identity::EntityId,
        binding: &'static str,
    ) -> crate::domain_computation::primary_graph::provider::CoupledApplicationMember {
        crate::domain_computation::primary_graph::provider::CoupledApplicationMember::from_authored_stage_session(
            self.prepared.terminal_binding(), stage, identity, source, binding,
        )
    }
    pub fn has_original_completion(&self) -> bool {
        self.custody
            .original_completion
            .has_completion(&self.terminal_binding())
    }
    pub fn member(
        &self,
        producer: &str,
        meaning: worth_relational::facade::mvcc::RequiredOutputPublicationMeaning,
    ) -> crate::domain_computation::primary_graph::provider::CoupledApplicationMember {
        crate::domain_computation::primary_graph::provider::CoupledApplicationMember::from_prepared_session(self.prepared.terminal_binding(), producer, meaning)
    }

    pub fn complete(
        self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        phase: &WorthQueryAdvancementPhase<'_>,
        application: &WorthQueryPrimaryGraphApplicationRuntime<S>,
        coordination: &crate::domain_computation::primary_graph::provider::WorthQueryApplicationBranchCommitCoordination<'_>,
        unpublished: Option<&crate::domain_computation::WorthQueryProductUnpublishedApplication>,
    ) -> WorthQueryApplicationCommitOutcome {
        let Self {
            mut custody,
            prepared,
        } = self;
        let terminal = prepared.terminal_binding();
        let provider = &application.runtime.primary_provider;
        let product = custody.lease.product().publication_binding();
        let compared =
            prepared.commit_with(|prepared| {
                prepared.commit_using(|_, session| {
                    provider.complete_coupled_session(
                    execution,
                    &terminal,
                    &custody.original_completion,
                    session,
                    &product,
                    coordination,
                    unpublished,
                ).map(crate::domain_computation::WorthQueryProviderCommitCompletion::Committed)
                })
            });
        let context = custody.authority.comparison(WriterComparison {
            provider,
            original_completion: &custody.original_completion,
            product,
            dispatch_outbox: custody.dispatch_outbox.take(),
            terminal,
            coordination,
        });
        let outcome = super::super::super::commit_resolution::finish_authorized_compare(
            execution, compared, context,
        );
        custody.finish(execution, phase, application, outcome)
    }
    pub fn abort(
        self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        phase: &WorthQueryAdvancementPhase<'_>,
        application: &WorthQueryPrimaryGraphApplicationRuntime<S>,
    ) -> WorthQueryApplicationCommitOutcome {
        self.prepared.discard();
        self.custody.finish(
            execution,
            phase,
            application,
            WorthQueryProviderProgressionOutcome::Aborted,
        )
    }
}
