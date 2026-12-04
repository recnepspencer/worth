use std::convert::Infallible;
use std::sync::Arc;
use worth_execution::ExecutionRequest;
use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;
use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;
use worth_query_execution_runtime::facade::ports::{
    ProductBranchLeaseInternalPort as _, ProductRuntimeInternalPort as _,
};
use worth_query_installation::facade::ApplicationSchema;
use worth_relational::facade::{
    branch::RelationalMaterializationSuspensionCompletion, transactions::CommitResult,
};
use worth_runtime_world::facade::ProductBranchObservation;

use super::super::super::operation_recovery::{
    retry_identity_matches, sealed, MaterializationCustody, MaterializationOperation,
    RecoverableOperation, Recovery, RecoveryFailure, RecoveryStage,
};
use super::super::{ProducerQualification, WorthQuerySuspendedGeneratedOutput};
use crate::basis::{WorthQueryProductBranch, WorthQueryProductBranchAdmissionDenial as Admission};
use crate::domain_computation::execution_runtime::product_world::{
    read_consult::NamedRead, WorthQueryProductPublicationBinding,
};
use crate::domain_computation::primary_graph::{
    application_contribution::advancement_denial, WorthQueryApplicationOutputCorrespondence,
    WorthQueryApplicationProducerBinding, WorthQueryApplicationProducerProvider,
    WorthQueryPrimaryGraphApplicationRuntime,
};
use crate::domain_computation::WorthQueryProductUnpublishedApplication;
use crate::equality_type_id::EqualityTypeId as TypeId;

/// Suspends the exact generated output retained by an interrupted publication.
pub struct GeneratedOutputSuspension {
    pub(in crate::domain_computation::primary_graph::product_operation::generated_materialization) completion:
        Option<RelationalMaterializationSuspensionCompletion>,
    pub(in crate::domain_computation::primary_graph::product_operation::generated_materialization) branch:
        WorthQueryProductBranch,
    pub(in crate::domain_computation::primary_graph::product_operation::generated_materialization) correspondence:
        Arc<WorthQueryApplicationOutputCorrespondence>,
    pub(in crate::domain_computation::primary_graph::product_operation::generated_materialization) producer:
        ProducerQualification,
}

impl sealed::Sealed for GeneratedOutputSuspension {
    type Custody = MaterializationCustody;
}

impl RecoverableOperation for GeneratedOutputSuspension {
    type Output = WorthQuerySuspendedGeneratedOutput;
    type Denial = Infallible;
    type Unpublished = Infallible;
    type Released = crate::domain_computation::WorthQueryProductUnpublishedRecovery;
    type ReleaseContext = Infallible;
}

impl<Schema, Producer> MaterializationOperation<Schema, Producer> for GeneratedOutputSuspension
where
    Schema: ApplicationSchema,
    Producer: WorthQueryApplicationProducerBinding<Schema>,
{
    fn matches_identity(&self, runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>) -> bool {
        let producer = &self.producer;
        retry_identity_matches(
            &(
                producer.runtime_authority,
                &producer.schema,
                producer.binding_type,
                producer.binding_identity,
                producer.provider_identity,
            ),
            &(
                runtime.inner.runtime.authority_identity().as_u64(),
                &runtime.inner.installed_schema.binding_identity(),
                TypeId::of::<Producer>(),
                Producer::IDENTITY,
                Producer::Provider::SEMANTIC_IDENTITY,
            ),
        ) && runtime
            .inner
            .installed_producers
            .provider::<Producer>()
            .is_some()
            && producer.matches_retained_lineage::<Schema, Producer>(runtime, &self.correspondence)
    }

    fn publication_binding(
        &self,
        runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        execution: &ExecutionRequest<'_, '_>,
    ) -> Result<WorthQueryProductPublicationBinding, RecoveryStage<Self>> {
        let selected = {
            let _read = runtime
                .inner
                .runtime
                .product_runtime_ref()
                .enter_named_read(NamedRead::GeneratedRecoverySourceSelection);
            execution
                .consult()
                .map_err(|cause| {
                    Admission::Stopped(advancement_denial(cause).provider_denial_cause())
                })
                .and_then(|()| {
                    runtime
                        .on_branch(self.branch)
                        .select_with_request(execution)
                })
        };
        let selected = match selected {
            Ok(selected) => selected,
            Err(cause @ Admission::Stopped(_)) => {
                return Err(RecoveryStage::SourceSelection(cause))
            }
            Err(Admission::Refused(_) | Admission::BridgeBasis(_) | Admission::Activation(_)) => {
                return Err(RecoveryStage::StaleOccurrence);
            }
        };
        let observation = selected.product().observation();
        if !retry_identity_matches(
            &(
                self.producer.output_occurrence,
                self.producer.output_generation,
            ),
            &(
                observation.lifecycle_incarnation(),
                observation.reference_generation().get(),
            ),
        ) {
            return Err(RecoveryStage::StaleOccurrence);
        }
        Ok(selected.product().publication_binding())
    }

    fn is_prepared(&self) -> bool {
        self.completion.is_some()
    }

    fn finish(
        self,
        runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        _execution: &ExecutionRequest<'_, '_>,
        observation: ProductBranchObservation,
        commit: CommitResult,
    ) -> Self::Output {
        super::super::suspended_output(
            runtime.materialization_publication_binding(observation),
            self.branch,
            self.correspondence,
            self.producer,
            self.completion
                .expect("performed suspension adoption carries prepared Relational completion"),
            commit,
        )
    }
}

impl Recovery<GeneratedOutputSuspension> {
    pub(in crate::domain_computation::primary_graph::product_operation::generated_materialization) fn from_unpublished_suspension(
        product: WorthQueryProductUnpublishedApplication,
        operation: GeneratedOutputSuspension,
    ) -> Self {
        Self::new(operation, MaterializationCustody::Unpublished(product))
    }

    pub const fn product_branch(&self) -> WorthQueryProductBranch {
        self.operation.branch
    }
}

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    pub fn continue_generated_output_suspension_recovery<Producer>(
        &self,
        recovery: Recovery<GeneratedOutputSuspension>,
        request: &WorthQueryRequestScope,
    ) -> Result<WorthQuerySuspendedGeneratedOutput, RecoveryFailure<GeneratedOutputSuspension>>
    where
        Producer: WorthQueryApplicationProducerBinding<Schema>,
    {
        self.continue_materialization::<_, Producer>(recovery, request)
    }
}

#[cfg(test)]
#[path = "recovery_inline_type_budget.rs"]
pub(crate) mod inline_type_budget;
