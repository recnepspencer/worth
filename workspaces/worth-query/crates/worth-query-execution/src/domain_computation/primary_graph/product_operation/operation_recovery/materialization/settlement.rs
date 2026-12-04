//! Retire prior World custody and finish only the effects already published.
use super::*;
use crate::domain_computation::execution_runtime::product_world::OwnerCleanupRetirements;
use crate::domain_computation::primary_graph::product_operation::operation_recovery::RecoveryFailure;
use crate::domain_computation::WorthQueryProductUnpublishedRecoveryReleaseFailure as ReleaseFailure;
use SettlementCustody as Custody;

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    pub(super) fn settle_materialization<Op, Producer>(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        operation: Op,
        state: SettlementCustody,
        retirements: &mut OwnerCleanupRetirements,
    ) -> Result<Op::Output, RecoveryFailure<Op>>
    where
        Op: MaterializationOperation<Schema, Producer>,
    {
        let retained = |operation, custody| {
            Recovery::new(operation, MaterializationCustody::Settling(custody))
        };
        match state {
            Custody::HandoffWorld { old, next } => {
                let (stage, state) = match self.release_product_recovery_in_request(
                    execution,
                    old,
                    0,
                    retirements,
                ) {
                    Ok(_) => (
                        RecoveryStage::AdoptionPublication,
                        MaterializationCustody::World(next),
                    ),
                    Err(ReleaseFailure::Recovery(failed)) => (
                        RecoveryStage::RecoveryHandoff,
                        MaterializationCustody::Settling(Custody::HandoffWorld {
                            old: failed.into_recovery(),
                            next,
                        }),
                    ),
                    Err(ReleaseFailure::OwnerCleanup(failed)) => (
                        RecoveryStage::OwnerCleanup,
                        MaterializationCustody::Settling(Custody::HandoffCleanup {
                            cleanup: failed.into_cleanup(),
                            next,
                        }),
                    ),
                };
                Err(Recovery::new(operation, state).fail(stage))
            }
            Custody::HandoffCleanup { cleanup, next } => {
                let (stage, state) =
                    match cleanup.retry_in_request_with_retirements(execution, retirements) {
                        Ok(_) => (
                            RecoveryStage::AdoptionPublication,
                            MaterializationCustody::World(next),
                        ),
                        Err(failed) => (
                            RecoveryStage::OwnerCleanup,
                            MaterializationCustody::Settling(Custody::HandoffCleanup {
                                cleanup: failed.into_cleanup(),
                                next,
                            }),
                        ),
                    };
                Err(Recovery::new(operation, state).fail(stage))
            }
            Custody::PublishedWorld {
                recovery,
                publication,
            } => {
                match self.release_product_recovery_in_request(execution, recovery, 0, retirements)
                {
                    Ok(_) => Ok(operation.finish(
                        self,
                        execution,
                        publication.observation,
                        publication.commit,
                    )),
                    Err(ReleaseFailure::Recovery(failed)) => Err(retained(
                        operation,
                        Custody::PublishedWorld {
                            recovery: failed.into_recovery(),
                            publication,
                        },
                    )
                    .fail(RecoveryStage::RecoveryHandoff)),
                    Err(ReleaseFailure::OwnerCleanup(failed)) => Err(retained(
                        operation,
                        Custody::PublishedCleanup {
                            cleanup: failed.into_cleanup(),
                            publication,
                        },
                    )
                    .fail(RecoveryStage::OwnerCleanup)),
                }
            }
            Custody::PublishedCleanup {
                cleanup,
                publication,
            } => match cleanup.retry_in_request_with_retirements(execution, retirements) {
                Ok(_) => Ok(operation.finish(
                    self,
                    execution,
                    publication.observation,
                    publication.commit,
                )),
                Err(failed) => Err(retained(
                    operation,
                    Custody::PublishedCleanup {
                        cleanup: failed.into_cleanup(),
                        publication,
                    },
                )
                .fail(RecoveryStage::OwnerCleanup)),
            },
        }
    }
}
