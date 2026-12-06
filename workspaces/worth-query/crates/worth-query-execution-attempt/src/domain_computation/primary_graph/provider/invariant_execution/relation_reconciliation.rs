//! Lower standalone fresh relations before native validation.
use super::super::application_attempt_state::WorthQueryStagedApplicationAttempt;
use super::{
    closure_failure, map_validation_failure, WorthQueryInvariantExecutionFailure as Failure,
    WorthQueryPrimaryGraphProvider,
};
use crate::domain_computation::execution_runtime::product_world::WorthQueryProductPublicationBinding;
use crate::domain_computation::primary_graph::schema_layout::WorthQueryPrimaryGraphLayout;
use worth_execution::ExecutionRequest;
use worth_foundational::facade::ProducerPublicationOwnership as Ownership;
use worth_foundational_identities::facade::CanonicalDigestId;
use worth_query_execution_lineage::facade::ports::PrimaryGraphIntegrationHandleInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductPublicationBindingInternalPort as _;
use worth_query_installation::facade::WorthQueryOperationTouchScope;
use worth_relational::facade::{
    identity::{EntityId, KindId, PartitionId},
    mvcc::RequiredOutputPublicationMeaning,
    transactions::{CommitExecutionDenial, CommitExecutionDenialKind, WorkerIntentBatch},
};

pub(super) struct FreshRelationReplacement {
    kinds: Vec<KindId>,
    meaning: RequiredOutputPublicationMeaning,
    producer: String,
    ownership: Ownership,
}

impl FreshRelationReplacement {
    pub(super) fn of(
        staged: &WorthQueryStagedApplicationAttempt<'_>,
        layout: &WorthQueryPrimaryGraphLayout,
    ) -> Result<Option<Self>, Failure> {
        use worth_query_declaration::facade::application_program::WorthQueryProducerLifecyclePosture;
        let attempt = staged.appendix_attempt();
        let Some(demand) = attempt.fresh_relation_demand() else {
            return Ok(None);
        };
        if demand.key().applicability().lifecycle() != WorthQueryProducerLifecyclePosture::Preserve
        {
            return Ok(None);
        }
        let missing = || closure_failure("fresh relation replacement lost its installed route");
        let kinds = staged
            .application_read_touch_contracts()
            .ok_or_else(missing)?
            .touches()
            .scopes()
            .iter()
            .filter_map(|touch| match touch {
                WorthQueryOperationTouchScope::UnlinkRelation(relation) => {
                    Some(relation.relation())
                }
                _ => None,
            })
            .map(|name| {
                layout
                    .relation(name)
                    .map(|relation| relation.kind)
                    .ok_or_else(missing)
            })
            .collect::<Result<Vec<_>, _>>()?;
        if kinds.is_empty() {
            return Ok(None);
        }
        let scope = attempt.affinity().operation_scope().scope();
        let identity = attempt.idempotency();
        Ok(Some(Self {
            kinds,
            producer: demand.native_producer().to_owned(),
            ownership: demand
                .fresh_relation_ownership()
                .expect("fresh relation demand"),
            meaning: RequiredOutputPublicationMeaning {
                family: demand.publication_family().to_owned(),
                implementation: identity.producing_implementation().ok_or_else(missing)?,
                source_scope: EntityId::new(
                    PartitionId::new(scope.partition_id()),
                    scope.local_slot(),
                    scope.generation(),
                ),
                source_partition: CanonicalDigestId::new(
                    identity.source_partition_identity().ok_or_else(missing)?,
                ),
                source_epoch: CanonicalDigestId::new(
                    demand.key().source_epoch().checkpoint_identity().bytes(),
                ),
            },
        }))
    }

    pub(super) fn lower(
        self,
        provider: &WorthQueryPrimaryGraphProvider,
        execution: &ExecutionRequest<'_, '_>,
        product: &WorthQueryProductPublicationBinding,
        batch: &mut WorkerIntentBatch,
    ) -> Result<(), Failure> {
        let publisher = provider
            .graph
            .application_publication_ref()
            .ok_or_else(|| {
                closure_failure("fresh relation replacement lost its installed publisher")
            })?;
        let basis = product.observation().basis().relational_basis();
        let predecessor = provider
            .graph
            .with_runtime(execution, |native| {
                if let Some(prior) = native.readmit_native_output_transition_successor(
                    execution,
                    &publisher.native,
                    basis,
                    &self.meaning,
                )? {
                    return Ok(Some(prior));
                }
                match self.ownership {
                    Ownership::SourceScopeCascade => native.readmit_current_owned_output_successor(
                        execution,
                        &publisher.native,
                        basis,
                        &self.producer,
                        &self.meaning,
                    ),
                    Ownership::Independent => native.readmit_current_independent_output_successor(
                        execution,
                        &publisher.native,
                        basis,
                        &self.producer,
                        &self.meaning,
                    ),
                }
            })
            .map_err(map_validation_failure)?;
        if let Some(predecessor) = predecessor {
            predecessor
                .replace_owned_relation_sets(execution, &self.kinds, batch)
                .map_err(|cause| {
                    super::super::invariant_execution_failure::map_execution_failure(
                        CommitExecutionDenial {
                            kind: CommitExecutionDenialKind::Cause(cause.into()),
                            partition_identity: None,
                        },
                    )
                })?;
        }
        Ok(())
    }
}
