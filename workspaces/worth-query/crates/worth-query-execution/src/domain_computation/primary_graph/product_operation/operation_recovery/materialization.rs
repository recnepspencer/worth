//! World and Relational custody shared by generated materialization operations.
mod advancement;
mod settlement;

use super::{
    sealed, RecoverableOperation, Recovery, RecoveryRelease, RecoveryReleaseFailure, RecoveryStage,
};
use crate::domain_computation::execution_runtime::product_world::{
    WorthQueryProductBranchOwnerCleanup, WorthQueryProductPublicationBinding,
};
use crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime;
use crate::domain_computation::{
    WorthQueryProductUnpublishedApplication, WorthQueryProductUnpublishedRecovery,
};
use worth_execution::ExecutionRequest;
use worth_query_installation::facade::ApplicationSchema;
use worth_relational::facade::transactions::CommitResult;
use worth_runtime_world::facade::{
    ProductBranchObservation, ProductUnpublishedNextAction, RuntimeWorldRecoveryDenial,
};

/// The physical custody carried by a generated materialization recovery.
pub(in crate::domain_computation::primary_graph::product_operation) enum MaterializationCustody {
    Unpublished(WorthQueryProductUnpublishedApplication),
    World(WorthQueryProductUnpublishedRecovery),
    Settling(SettlementCustody),
}

pub(in crate::domain_computation::primary_graph::product_operation) enum SettlementCustody {
    HandoffWorld {
        old: WorthQueryProductUnpublishedRecovery,
        next: WorthQueryProductUnpublishedRecovery,
    },
    HandoffCleanup {
        cleanup: WorthQueryProductBranchOwnerCleanup,
        next: WorthQueryProductUnpublishedRecovery,
    },
    PublishedWorld {
        recovery: WorthQueryProductUnpublishedRecovery,
        publication: PublishedMaterialization,
    },
    PublishedCleanup {
        cleanup: WorthQueryProductBranchOwnerCleanup,
        publication: PublishedMaterialization,
    },
}

pub(in crate::domain_computation::primary_graph::product_operation) struct PublishedMaterialization
{
    observation: ProductBranchObservation,
    commit: CommitResult,
}

pub(in crate::domain_computation::primary_graph::product_operation) trait MaterializationOperation<
    Schema: ApplicationSchema,
    Producer,
>:
    RecoverableOperation<Denial = std::convert::Infallible>
    + sealed::Sealed<Custody = MaterializationCustody>
    + Sized
{
    fn matches_identity(&self, runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>) -> bool;

    fn publication_binding(
        &self,
        runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        execution: &ExecutionRequest<'_, '_>,
    ) -> Result<WorthQueryProductPublicationBinding, RecoveryStage<Self>>;

    fn is_prepared(&self) -> bool;

    fn finish(
        self,
        runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        execution: &ExecutionRequest<'_, '_>,
        observation: ProductBranchObservation,
        commit: CommitResult,
    ) -> Self::Output;
}

#[allow(
    private_bounds,
    reason = "Materialization custody is sealed inside Query"
)]
impl<
        Op: RecoverableOperation<Released = WorthQueryProductUnpublishedRecovery>
            + sealed::Sealed<Custody = MaterializationCustody>,
    > Recovery<Op>
{
    /// The next World actions for the record held by this recovery.
    pub fn next_actions(
        &self,
    ) -> Result<Vec<ProductUnpublishedNextAction>, RuntimeWorldRecoveryDenial> {
        match &self.state {
            MaterializationCustody::Unpublished(product) => Ok(product.next_actions().to_vec()),
            MaterializationCustody::World(recovery)
            | MaterializationCustody::Settling(
                SettlementCustody::HandoffWorld { next: recovery, .. }
                | SettlementCustody::HandoffCleanup { next: recovery, .. }
                | SettlementCustody::PublishedWorld { recovery, .. },
            ) => Ok(recovery.inspect()?.next_actions().to_vec()),
            MaterializationCustody::Settling(SettlementCustody::PublishedCleanup { .. }) => {
                Ok(Vec::new())
            }
        }
    }

    /// Abandons the operation and returns its single unpublished World record.
    /// Pending publication settlement or handoff retains the recovery intact.
    pub fn release(self) -> Result<RecoveryRelease<Op>, RecoveryReleaseFailure<Op>> {
        match self.state {
            MaterializationCustody::Unpublished(product) => {
                Ok(RecoveryRelease::new(product.into_recovery()))
            }
            MaterializationCustody::World(recovery) => Ok(RecoveryRelease::new(recovery)),
            _ => Err(RecoveryReleaseFailure::PendingSettlement(self)),
        }
    }
}
