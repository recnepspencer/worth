//! The same Home's recorded dispatch custody is admitted before service.
use super::*;
use crate::domain_computation::application_aftermath::dispatch_journal::{
    QueryDispatchJournalDenial as Denial, QueryDispatchMedium,
};

use worth_query_execution_runtime::facade::ports::ProductRuntimeInternalPort as _;

impl<Schema: worth_query_installation::facade::ApplicationSchema + 'static, Program: 'static>
    ReadmittedHomeQueryService<Schema, Program>
{
    /// Install the Home's scoped dispatch policy before custody readmission.
    pub fn install_scoped_effect_authority(
        &self,
        authority: worth_query_execution_query::facade::domain_computation::primary_graph::application_runtime::WorthQueryScopedEffectAuthority<Schema>,
    ) {
        let _ = self
            .runtime
            .runtime()
            .inner
            .install_scoped_effect_authority(authority);
    }

    pub(super) fn admit_dispatch_contracts(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        continuable_native: &std::collections::BTreeMap<
            worth_relational::facade::history::CommitId,
            worth_foundational::facade::DurableCompositePublicationAttemptIdentity,
        >,
        unpublished_native: &std::collections::BTreeSet<
            worth_relational::facade::history::CommitId,
        >,
    ) -> Result<(), QueryHomeCustodyReadmissionDenial> {
        use QueryHomeCustodyReadmissionDenial as Denial;
        let application = self.runtime.runtime();
        let runtime = &application.inner.product_runtime;
        let observation = runtime.owner_ref().observation_port();
        let inspection = runtime.owner_ref().inspection_port();
        let inventory = observation
            .observe_installed_product_branches(execution)
            .map_err(|_| {
                Denial::DispatchOutbox(
                    worth_query_execution_contracts::facade::WorthQueryCommittedDispatchOutboxReadDenial::ExactCommitUnavailable,
                )
            })?;
        let scoped_branches = inventory
            .branches()
            .iter()
            .map(|branch| branch.basis().relational_basis())
            .filter(|basis| {
                runtime
                    .environment_of_relational(&basis.identity().branch_id().0)
                    .is_some_and(|environment| {
                        environment.isolation().outbound()
                            == worth_foundational::facade::OutboundPosture::Scoped
                    })
            });
        if application
            .inner
            .primary_provider
            .readmit_dispatch_outboxes(
                execution,
                &observation,
                &inspection,
                scoped_branches,
                continuable_native,
                unpublished_native,
                self.metadata_readmission_authority.as_ref(),
            )
            .map_err(Denial::DispatchOutbox)?
        {
            application
                .inner
                .readmit_inbound_terminal_sources(execution, unpublished_native)
                .map_err(Denial::Inbound)?;
        }
        Ok(())
    }

    /// Folds recorded DATA only. No attempt is contacted, replayed or reissued,
    /// and a retried admission must reach the identical protected prefix.
    pub(super) fn admit_dispatch_custody(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        dispatch: std::sync::Arc<dyn QueryDispatchMedium>,
    ) -> Result<(), Denial> {
        let application = self.runtime.runtime();
        let owner = application
            .inner
            .product_runtime
            .owner_ref()
            .owner_identity();
        if owner.durable().map(|owner| owner.home()) != Some(dispatch.home()) {
            return Err(Denial::ForeignHome);
        }
        let fence = owner.home_incarnation_fence().ok_or(Denial::ForeignHome)?;
        if fence.admit(dispatch.incarnation().fence()).is_err() {
            return Err(Denial::StaleIncarnation);
        }
        let admission = (&application.inner.aftermath.dispatch_journal).readmit(
            dispatch,
            execution,
            application
                .inner
                .primary_provider
                .dispatch_readmission_catalog(),
        )?;
        match self.dispatch_custody_admission.get() {
            Some(existing) => {
                if existing.position() != admission.position()
                    || existing.digest() != admission.digest()
                    || existing.payload_digest() != admission.payload_digest()
                {
                    return Err(Denial::PrefixMismatch);
                }
                Ok(())
            }
            None => self
                .dispatch_custody_admission
                .set(admission)
                .map_err(|_| Denial::OwnerUnavailable),
        }
    }
}
