//! Prepare the whole settlement's cold-recovery facts before World submission.
use super::*;
use crate::domain_computation::primary_graph::{
    application_attempt::{
        WorthQueryApplicationOutputPosture as Posture, WorthQueryCheckpointOutputRole,
    },
    application_checkpoint::{accepted_output, facts},
    application_output_demand::{
        WorthQueryAcceptedOutputCheckpointIdentity as Identity,
        WorthQueryAcceptedOutputCheckpointPosture,
    },
    query_obligations::QueryAcceptedOutputRecord,
};
use worth_foundational::facade::DurableCompositeCommitIdentity;
use worth_query_execution_contracts::facade::WorthQueryOperationScopeEntityBinding;

impl WorthQueryReservedSettlementCommit {
    /// Encode seed facts separately from accepted postconditions. The durable
    /// open fixes this commit identity before Query journals the entire group.
    pub fn prepare_durable_group(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        commit: &worth_runtime_world::facade::CompositeCommitIdentity,
    ) -> Result<Vec<QueryAcceptedOutputRecord>, WorthQuerySettlementPublicationDenial> {
        let unavailable = || {
            WorthQuerySettlementPublicationDenial::PreEffect(pre_effect_failure(
                "could not prepare durable settlement group evidence",
            ))
        };
        let owner = commit.owner_identity().durable().ok_or_else(unavailable)?;
        let commit = DurableCompositeCommitIdentity::from_recorded(owner, commit.ordinal());
        let prepared = &self.qualified.prepared;
        let branch = prepared
            .before_observation
            .branch_identity()
            .name()
            .as_str();
        let Some(publications) = &prepared.prepared_group_publications else {
            return Ok(Vec::new());
        };
        prepared
            .members
            .iter()
            .filter_map(|member| {
                let (producer, meaning) = member.producer_route()?;
                let owned = member.owned.as_ref()?;
                let prepared = owned.commit.as_ref()?;
                prepared
                    .publication_required
                    .then_some((producer, meaning, owned, prepared))
            })
            .map(|(producer, meaning, owned, prepared)| {
                let native = publications
                    .output_members_for(producer, meaning)
                    .ok_or_else(unavailable)?;
                let roles = native
                    .map(|(role, entity_name, posture, entity)| {
                        use worth_relational::facade::mvcc::RequiredOutputRolePosture as Native;
                        WorthQueryCheckpointOutputRole {
                            role: role.to_owned(),
                            entity_name: entity_name.to_owned(),
                            posture: match posture {
                                Native::Create => Posture::Create,
                                Native::Preserve => Posture::Preserve,
                                Native::Retire => Posture::Retire,
                            },
                            entity,
                        }
                    })
                    .collect();
                let idempotency = owned.attempt.idempotency();
                let (seed, moved) = if owned.attempt.consumed_outputs().is_empty() {
                    prepared
                        .rebase
                        .as_ref()
                        .ok_or_else(unavailable)?
                        .settlement_checkpoint_seed()
                } else {
                    (None, &[][..])
                };
                let moved = if seed.is_some() { moved } else { &[] };
                let identity = Identity {
                    origin_commit: publications.origin_commit_for(producer, meaning),
                    implementation: meaning.implementation,
                    producer: Arc::new(producer.to_owned()),
                    posture: WorthQueryAcceptedOutputCheckpointPosture::StableReused,
                    source: *meaning.source_epoch.bytes(),
                    scope: WorthQueryOperationScopeEntityBinding::from_entity(meaning.source_scope),
                    source_partition: *meaning.source_partition.bytes(),
                    producer_dependency: idempotency.producer_dependency_identity(),
                    idempotency_key: *idempotency.key_identity(),
                    roles: Arc::new(roles),
                    producer_fact_wire_version: if seed.is_some() {
                        facts::WIRE_VERSION
                    } else {
                        0
                    },
                    producer_facts: seed.map(Arc::new),
                    metadata: None,
                };
                let body = accepted_output::encode(&identity, execution.allocation_policy())
                    .map_err(|_| unavailable())?;
                let count = u32::try_from(moved.len()).map_err(|_| unavailable())?;
                let mut payload = count.to_be_bytes().to_vec();
                for &ordinal in moved {
                    let ordinal = u32::try_from(ordinal).map_err(|_| unavailable())?;
                    payload.extend_from_slice(&ordinal.to_be_bytes());
                }
                payload.extend_from_slice(&body);
                Ok(QueryAcceptedOutputRecord {
                    commit,
                    branch: branch.to_owned(),
                    producer: producer.to_owned(),
                    scope: (
                        identity.scope.partition_id(),
                        identity.scope.local_slot(),
                        identity.scope.generation(),
                    ),
                    partition: identity.source_partition,
                    source_scope_owned: publications.source_scope_owned(producer, meaning),
                    payload,
                })
            })
            .collect()
    }
}
