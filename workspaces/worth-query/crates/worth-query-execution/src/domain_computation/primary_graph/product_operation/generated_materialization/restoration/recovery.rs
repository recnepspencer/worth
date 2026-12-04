use std::convert::Infallible;
use std::sync::Arc;
use worth_execution::ExecutionRequest;
use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;
use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;
use worth_query_installation::facade::ApplicationSchema;
use worth_relational::facade::{
    branch::RelationalRematerializationCompletion, transactions::CommitResult,
};
use worth_runtime_world::facade::ProductBranchObservation;

use super::super::super::operation_recovery::{
    retry_identity_matches, sealed, MaterializationCustody, MaterializationOperation,
    RecoverableOperation, Recovery, RecoveryFailure, RecoveryStage,
};
use super::{
    super::ProducerQualification, WorthQueryGeneratedOutputRestorationReceipt,
    WorthQueryRestoredGeneratedOutput,
};
use crate::basis::WorthQueryProductBranch;
use crate::domain_computation::execution_runtime::product_world::WorthQueryProductPublicationBinding;
use crate::domain_computation::primary_graph::{
    WorthQueryApplicationOutputCorrespondence, WorthQueryPrimaryGraphApplicationRuntime,
};

/// Restores the exact generated output retained by an interrupted publication.
pub struct GeneratedOutputRestoration {
    pub(super) publication: WorthQueryProductPublicationBinding,
    pub(super) branch: WorthQueryProductBranch,
    pub(super) correspondence: Arc<WorthQueryApplicationOutputCorrespondence>,
    pub(super) producer: ProducerQualification,
    pub(super) completion: Option<RelationalRematerializationCompletion>,
}

impl sealed::Sealed for GeneratedOutputRestoration {
    type Custody = MaterializationCustody;
}

impl RecoverableOperation for GeneratedOutputRestoration {
    type Output = WorthQueryRestoredGeneratedOutput;
    type Denial = Infallible;
    type Unpublished = Infallible;
    type Released = crate::domain_computation::WorthQueryProductUnpublishedRecovery;
    type ReleaseContext = Infallible;
}

impl<Schema: ApplicationSchema> MaterializationOperation<Schema, ()>
    for GeneratedOutputRestoration
{
    fn matches_identity(&self, runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>) -> bool {
        retry_identity_matches(
            &(self.producer.runtime_authority, &self.producer.schema),
            &(
                runtime.inner.runtime.authority_identity().as_u64(),
                &runtime.inner.installed_schema.binding_identity(),
            ),
        )
    }

    fn publication_binding(
        &self,
        _runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        _execution: &ExecutionRequest<'_, '_>,
    ) -> Result<WorthQueryProductPublicationBinding, RecoveryStage<Self>> {
        Ok(self.publication.clone())
    }

    fn is_prepared(&self) -> bool {
        self.completion.is_some()
    }

    fn finish(
        self,
        runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        execution: &ExecutionRequest<'_, '_>,
        observation: ProductBranchObservation,
        commit: CommitResult,
    ) -> Self::Output {
        let restored = self
            .completion
            .expect("performed restoration adoption carries prepared Relational completion")
            .complete(commit)
            .expect("World returns the exact prepared relational restoration result");
        runtime.record_restored_generated_output(
            execution,
            &observation,
            self.correspondence,
            self.producer,
        );
        WorthQueryRestoredGeneratedOutput {
            branch: self.branch,
            commit: WorthQueryGeneratedOutputRestorationReceipt::new(restored.commit.clone()),
        }
    }
}

impl Recovery<GeneratedOutputRestoration> {
    pub const fn product_branch(&self) -> WorthQueryProductBranch {
        self.operation.branch
    }
}

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    pub fn continue_generated_output_restoration_recovery(
        &self,
        recovery: Recovery<GeneratedOutputRestoration>,
        request: &WorthQueryRequestScope,
    ) -> Result<WorthQueryRestoredGeneratedOutput, RecoveryFailure<GeneratedOutputRestoration>>
    {
        self.continue_materialization::<_, ()>(recovery, request)
    }
}
