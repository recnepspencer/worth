//! Admission and unpublished publication under one runtime-issued advancement.
use super::*;
use crate::domain_computation::execution_runtime::product_world::publication_denial::{
    WorthQueryProductPublicationDenial as PublicationDenial,
    WorthQueryProductPublicationOutcome as PublicationOutcome,
};
use crate::domain_computation::execution_runtime::product_world::{
    OwnerCleanupRetirements, ProductPublicationBindingPrimaryExt,
};
use crate::domain_computation::primary_graph::application_contribution::advancement_denial;
use crate::domain_computation::primary_graph::WorthQueryManagedComputationResourceDenial;
use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;
use worth_query_execution_contracts::facade::WorthQueryAdvancementDenial;
use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;
use worth_query_execution_runtime::facade::request_execution::phase_custody::execution_request_for;

use crate::domain_computation::primary_graph::product_operation::operation_recovery::RecoveryFailure;
use MaterializationCustody as Custody;

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    pub(in crate::domain_computation::primary_graph::product_operation) fn continue_materialization<
        Op,
        Producer,
    >(
        &self,
        recovery: Recovery<Op>,
        request: &WorthQueryRequestScope,
    ) -> Result<Op::Output, RecoveryFailure<Op>>
    where
        Op: MaterializationOperation<Schema, Producer>,
    {
        // Native retirement receipts notify only after the advancement's guards close.
        let mut retirements = OwnerCleanupRetirements::default();
        super::super::advance_retaining(
            self,
            recovery,
            request,
            |phase, recovery| {
                let execution =
                    match execution_request_for(&phase, self.inner.runtime.product_runtime_ref()) {
                        Ok(execution) => execution,
                        Err(cause) => {
                            return Err(recovery.fail(RecoveryStage::ExecutionDenied(cause.into())))
                        }
                    };
                if !recovery.operation.matches_identity(self) {
                    return Err(recovery.fail(RecoveryStage::StaleOccurrence));
                }
                self.advance_materialization::<Op, Producer>(
                    &execution,
                    recovery,
                    request,
                    &mut retirements,
                )
            },
            |cause, recovery| Err(recovery.fail(RecoveryStage::ExecutionDenied(cause))),
        )
    }

    fn advance_materialization<Op, Producer>(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        recovery: Recovery<Op>,
        request: &WorthQueryRequestScope,
        retirements: &mut OwnerCleanupRetirements,
    ) -> Result<Op::Output, RecoveryFailure<Op>>
    where
        Op: MaterializationOperation<Schema, Producer>,
    {
        let Recovery { operation, state } = recovery;
        let (world, needs_settlement) = match state {
            Custody::Unpublished(product) => {
                let needs_settlement = product.relational_requires_settlement();
                let reopen = product
                    .next_actions()
                    .contains(&ProductUnpublishedNextAction::ReopenRequired);
                let world = product.into_recovery();
                if reopen {
                    return Err(Recovery::new(operation, Custody::World(world))
                        .fail(RecoveryStage::ReopenRequired));
                }
                (world, needs_settlement)
            }
            Custody::World(world) => {
                let product = match world.inspect() {
                    Ok(product) => product,
                    Err(_) => {
                        return Err(Recovery::new(operation, Custody::World(world))
                            .fail(RecoveryStage::Inspection))
                    }
                };
                if product
                    .next_actions()
                    .contains(&ProductUnpublishedNextAction::ReopenRequired)
                {
                    return Err(Recovery::new(operation, Custody::World(world))
                        .fail(RecoveryStage::ReopenRequired));
                }
                let needs_settlement = product.relational_requires_settlement();
                (world, needs_settlement)
            }
            Custody::Settling(state) => {
                return self.settle_materialization::<Op, Producer>(
                    execution,
                    operation,
                    state,
                    retirements,
                )
            }
        };
        self.publish_materialization::<Op, Producer>(
            execution,
            UnpublishedMaterialization {
                operation,
                world,
                needs_settlement,
            },
            request,
            retirements,
        )
    }

    fn publish_materialization<Op, Producer>(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        unpublished: UnpublishedMaterialization<Op>,
        request: &WorthQueryRequestScope,
        retirements: &mut OwnerCleanupRetirements,
    ) -> Result<Op::Output, RecoveryFailure<Op>>
    where
        Op: MaterializationOperation<Schema, Producer>,
    {
        let UnpublishedMaterialization {
            operation,
            world,
            needs_settlement,
        } = unpublished;
        let failure =
            |stage, operation, world| Recovery::new(operation, Custody::World(world)).fail(stage);
        if needs_settlement && world.continue_owner_settlement().is_err() {
            return Err(failure(RecoveryStage::OwnerSettlement, operation, world));
        }
        let binding = match operation.publication_binding(self, execution) {
            Ok(binding) => binding,
            Err(stage) => return Err(failure(stage, operation, world)),
        };
        let unpublished = match world.inspect() {
            Ok(unpublished) => unpublished,
            Err(_) => return Err(failure(RecoveryStage::Inspection, operation, world)),
        };
        let actions = unpublished.next_actions();
        if actions.contains(&ProductUnpublishedNextAction::ReopenRequired) {
            return Err(failure(RecoveryStage::ReopenRequired, operation, world));
        }
        if !operation.is_prepared() {
            let stage = if actions.contains(&ProductUnpublishedNextAction::ReleaseObligations) {
                RecoveryStage::ReleaseRequired
            } else {
                RecoveryStage::AdoptionPreparation
            };
            return Err(failure(stage, operation, world));
        }
        let prepared = match binding.prepare_settled_relational_adoption(&unpublished, request) {
            Ok(prepared) => prepared,
            Err(denial) => {
                return Err(failure(
                    publication_stop(denial, RecoveryStage::AdoptionPreparation),
                    operation,
                    world,
                ))
            }
        };
        drop(unpublished);
        let next = match prepared.execute(*execution) {
            Ok(PublicationOutcome::Performed(performed)) => {
                let commit = performed
                    .component_results()
                    .relational_commit_result()
                    .cloned()
                    .expect("settled adoption carries the exact Relational result");
                let observation = performed
                    .consume()
                    .take_successor_observation()
                    .expect("settled generated adoption reserves its successor observation");
                SettlementCustody::PublishedWorld {
                    recovery: world,
                    publication: PublishedMaterialization {
                        observation,
                        commit,
                    },
                }
            }
            Ok(PublicationOutcome::ProductUnpublished(effects)) => {
                let next = self
                    .unpublished_materialization_from_binding(effects, &binding)
                    .into_recovery();
                SettlementCustody::HandoffWorld { old: world, next }
            }
            Err(denial) => {
                return Err(failure(
                    publication_stop(denial, RecoveryStage::AdoptionPublication),
                    operation,
                    world,
                ))
            }
        };
        self.settle_materialization::<Op, Producer>(execution, operation, next, retirements)
    }
}

struct UnpublishedMaterialization<Op> {
    operation: Op,
    world: WorthQueryProductUnpublishedRecovery,
    needs_settlement: bool,
}

fn publication_stop<Op: RecoverableOperation, Denial>(
    denial: PublicationDenial<Denial>,
    refused: RecoveryStage<Op>,
) -> RecoveryStage<Op> {
    match denial {
        PublicationDenial::ClockMismatch => {
            RecoveryStage::ExecutionDenied(WorthQueryAdvancementDenial::Resource(
                WorthQueryManagedComputationResourceDenial::ForeignAdmissionClock,
            ))
        }
        PublicationDenial::Stopped(stop) => {
            RecoveryStage::ExecutionDenied(advancement_denial(stop))
        }
        PublicationDenial::Refused(_) => refused,
    }
}
