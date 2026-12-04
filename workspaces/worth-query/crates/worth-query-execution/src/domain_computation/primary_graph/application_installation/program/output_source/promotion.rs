//! Checked promotion of the original program-source carrier.

use crate::equality_type_id::EqualityTypeId as TypeId;
use std::sync::Arc;
use worth_query_execution_attempt::facade::ports::RecoveredProgramOutputSourceInternalPort as _;
use worth_query_execution_lineage::facade::ports::CommittedProductPublicationInternalPort as _;
use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;
use worth_query_execution_runtime::facade::request_execution::phase_custody::execution_request_for;

use worth_query_declaration::facade::application_operation::ApplicationMutationBinding;
use worth_query_declaration::facade::application_program::{
    ApplicationOutputGraphShape, ApplicationProgramDefinition, ApplicationProgramOutputsShape,
};
use worth_query_installation::facade::ApplicationSchema;

use super::super::{WorthQueryProgramApplicationRuntime, WorthQuerySelectedProgramOwner};
use super::{
    PreparedProgramSource, RootConnection, WorthQueryBoundProgramRecoverySource,
    WorthQueryRecoveredProgramOutputSource, WorthQueryUnpublishedProgramOutputSource,
};
use crate::domain_computation::primary_graph::application_output_demand::PreparedOutputRootKind;
use crate::domain_computation::primary_graph::{
    WorthQueryApplicationDiscoveredOutputConnection, WorthQueryOutputDemandDenial,
    WorthQueryOutputDemandDenialKind, WorthQueryOutputSourceEvidence,
};
use crate::publication_boundary::WorthQueryProgramPublicationAccess;

impl<Schema, Program> WorthQueryProgramApplicationRuntime<Schema, Program>
where
    Schema: ApplicationSchema,
    Program: ApplicationProgramDefinition<Schema>,
    Program::Outputs: ApplicationProgramOutputsShape<Schema>,
{
    /// Checks the same installed root, source binding, original request and
    /// selected canonical program before admitting a discovered recovery.
    pub fn validate_unpublished_discovered_source<Root, Source>(
        &self,
        _: &WorthQueryProgramPublicationAccess,
        owner: &WorthQuerySelectedProgramOwner<'_, Schema>,
        bound: &WorthQueryBoundProgramRecoverySource<'_>,
        branch: crate::basis::WorthQueryProductBranch,
    ) -> Result<(), WorthQueryOutputDemandDenial>
    where
        Root: ApplicationOutputGraphShape<Schema>,
        Source: ApplicationMutationBinding<Schema>,
        RootConnection<Schema, Root>:
            WorthQueryApplicationDiscoveredOutputConnection<Schema, Source = Source>,
    {
        let source = bound.source;
        let presented = self
            .selected_source_owner::<Source>(owner, TypeId::of::<Root>())
            .map_err(|cause| {
                denied(
                    WorthQueryOutputDemandDenialKind::ForeignSource,
                    "selected program does not own the original discovered source",
                )
                .with_commit_denial_kind(cause.kind())
            })?;
        if source.runtime_authority != self.backing.runtime().inner.runtime.authority_identity().as_u64()
            || source.program != *presented.rendering()
            || source.binding != TypeId::of::<Source>()
            || source.payload.root_kind() != PreparedOutputRootKind::Discovered(TypeId::of::<Root>())
            || source.branch != branch
            || source.idempotency != bound.binding
            || !source.payload.has_discovery::<<RootConnection<Schema, Root> as WorthQueryApplicationDiscoveredOutputConnection<Schema>>::Discovery>()
        {
            return Err(denied(WorthQueryOutputDemandDenialKind::ForeignSource,
                "recovery differs from the original discovered source admission"));
        }
        Ok(())
    }

    /// Checks the same installed root, source binding, original request and
    /// selected canonical program before admitting a required recovery.
    pub fn validate_unpublished_required_source<Root, Source>(
        &self,
        _: &WorthQueryProgramPublicationAccess,
        owner: &WorthQuerySelectedProgramOwner<'_, Schema>,
        bound: &WorthQueryBoundProgramRecoverySource<'_>,
        branch: crate::basis::WorthQueryProductBranch,
    ) -> Result<(), WorthQueryOutputDemandDenial>
    where
        Root: ApplicationOutputGraphShape<Schema>,
        Source: ApplicationMutationBinding<Schema>,
        RootConnection<Schema, Root>:
            crate::domain_computation::primary_graph::WorthQueryApplicationRequiredOutputConnection<
                Schema,
            >,
        Source: crate::domain_computation::primary_graph::WorthQueryApplicationRequiredOutputSource<
            Schema,
            RootConnection<Schema, Root>,
        >,
    {
        let source = bound.source;
        let presented = self
            .selected_source_owner::<Source>(owner, TypeId::of::<Root>())
            .map_err(|cause| {
                denied(
                    WorthQueryOutputDemandDenialKind::ForeignSource,
                    "selected program does not own the original required source",
                )
                .with_commit_denial_kind(cause.kind())
            })?;
        if source.runtime_authority
            != self
                .backing
                .runtime()
                .inner
                .runtime
                .authority_identity()
                .as_u64()
            || source.program != *presented.rendering()
            || source.binding != TypeId::of::<Source>()
            || source.payload.root_kind() != PreparedOutputRootKind::Required(TypeId::of::<Root>())
            || source.branch != branch
            || source.idempotency != bound.binding
        {
            return Err(denied(
                WorthQueryOutputDemandDenialKind::ForeignSource,
                "recovery differs from the original required source admission",
            ));
        }
        Ok(())
    }

    /// Joins a fresh keyed read to the original recovery's retained delivery.
    pub fn confirm_performed_program_source(
        &self,
        access: &WorthQueryProgramPublicationAccess,
        carrier: &WorthQueryRecoveredProgramOutputSource,
        performed: &crate::domain_computation::primary_graph::WorthQueryManagedApplicationRecoveryPerformed,
        recorded: crate::domain_computation::primary_graph::WorthQueryRecoveredApplicationCommitReceipt,
        scope: worth_query_execution_contracts::facade::WorthQueryOperationScopeEntityBinding,
    ) -> Option<WorthQueryOutputSourceEvidence> {
        let observation = carrier.observation_ref()?;
        if !performed.matches_original_receipt(access, &recorded)
            || !carrier.publication_ref().corresponds_to_recorded(&recorded)
            || !carrier.publication_ref().is_selected_at(observation)
        {
            return None;
        }
        Some(WorthQueryOutputSourceEvidence::readmitted(
            recorded,
            observation.clone(),
            scope,
        ))
    }

    /// Transfers the original carrier only after a matching published keyed
    /// receipt exists. Every refusal returns both native owners unchanged.
    pub fn promote_program_output_source(
        &self,
        phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
        _: &WorthQueryProgramPublicationAccess,
        source: WorthQueryUnpublishedProgramOutputSource,
        carrier: WorthQueryRecoveredProgramOutputSource,
        receipt: WorthQueryOutputSourceEvidence,
    ) -> Result<
        PreparedProgramSource,
        (
            WorthQueryOutputDemandDenial,
            WorthQueryUnpublishedProgramOutputSource,
            WorthQueryRecoveredProgramOutputSource,
        ),
    > {
        let retained = (|| {
            let execution =
                execution_request_for(phase, self.runtime().inner.runtime.product_runtime_ref())
                    .map_err(|cause| {
                        WorthQueryOutputDemandDenial::new(
                            WorthQueryOutputDemandDenialKind::ExecutionRequest(cause.into()),
                            "source promotion",
                        )
                    })?;
            execution.check_live().map_err(|stop| {
                let kind = match stop {
                    worth_execution::MapKernelStop::Cancelled => {
                        WorthQueryOutputDemandDenialKind::Cancelled
                    }
                    worth_execution::MapKernelStop::DeadlineElapsed => {
                        WorthQueryOutputDemandDenialKind::TimedOut
                    }
                    _ => WorthQueryOutputDemandDenialKind::WorkBudgetExceeded,
                };
                denied(kind, "source promotion")
            })?;
            if source.runtime_authority
                != self
                    .backing
                    .runtime()
                    .inner
                    .runtime
                    .authority_identity()
                    .as_u64()
                || source.branch != receipt.product_branch()
                || carrier.publication_ref().composite_commit() != receipt.source_commit()
            {
                return Err(denied(
                    WorthQueryOutputDemandDenialKind::ForeignSource,
                    "published receipt does not name the original recovered source",
                ));
            }
            let change = carrier.change_ref().ok_or_else(|| {
                denied(
                    WorthQueryOutputDemandDenialKind::RetainedBasisUnavailable,
                    "original recovered source has no one-use performed carrier",
                )
            })?;
            let observation = carrier.observation_ref().ok_or_else(|| {
                denied(
                    WorthQueryOutputDemandDenialKind::RetainedBasisUnavailable,
                    "original recovered source has no retained output observation",
                )
            })?;
            if let Some(owner) = observation.owner_identity().durable() {
                let commit =
                    worth_foundational::facade::DurableCompositeCommitIdentity::from_recorded(
                        owner,
                        observation.selected_commit().ordinal(),
                    );
                let support = self.runtime().installed_program_support().ok_or_else(|| {
                    denied(
                        WorthQueryOutputDemandDenialKind::ForeignSource,
                        "source has no installed support owner",
                    )
                })?;
                let _pin_guard = self
                    .runtime()
                    .inner
                    .runtime
                    .recovered_outputs_ref()
                    .pin_obligation_basis_in_flight(
                        commit,
                        observation.clone(),
                        support.obligation_history(),
                    );
                let (key, intent) = receipt.subject();
                support.lifecycle().retain_output_source(&execution,
                    crate::domain_computation::primary_graph::query_obligations::QueryOutputSourceObligation {
                        commit, revision: source.revision, root: source.root_identity.to_owned(),
                        branch: observation.branch_identity().name().as_str().to_owned(),
                        lifecycle: observation.lifecycle_incarnation().ordinal(),
                        generation: observation.reference_generation().get(),
                        scope: { let scope = receipt.scope(); (scope.partition_id(), scope.local_slot(), scope.generation()) },
                        key, intent, bindings: None, discovery_recipe: source.discovery_recipe.clone(),
                    })
                    .map_err(|cause| {
                        WorthQueryOutputDemandDenial::new(
                            WorthQueryOutputDemandDenialKind::ObligationPublication(cause),
                            "required source retention",
                        )
                    })?;
            }
            self.runtime().inner.retain_coupled_output_records(
                &execution,
                &receipt,
                observation,
            )?;
            self.backing
                .runtime()
                .inner
                .retain_required_output_source_carrier(
                    &execution,
                    receipt,
                    Arc::clone(change),
                    observation.clone(),
                    &source.preparation,
                    source.payload.root_kind(),
                    source.payload.discovery(),
                )
        })();
        retained.map_err(|denial| (denial, source, carrier))
    }
}

fn denied(
    kind: WorthQueryOutputDemandDenialKind,
    message: &'static str,
) -> WorthQueryOutputDemandDenial {
    WorthQueryOutputDemandDenial::new(kind, message)
}
