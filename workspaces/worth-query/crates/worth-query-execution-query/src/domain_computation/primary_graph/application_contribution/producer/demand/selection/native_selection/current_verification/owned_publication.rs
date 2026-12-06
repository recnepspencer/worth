//! An owned computation is eligible only if Native still selects its publication.
use super::*;

use crate::domain_computation::primary_graph::WorthQueryApplicationOutputPosture;

use worth_foundational_identities::facade::CanonicalDigestId;
use worth_relational::facade::mvcc::{
    RecordedRequiredOutputRole, RequiredOutputPublicationMeaning, RequiredOutputRolePosture,
};

pub(super) fn matches<Schema, Family>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    runtime: &worth_relational::facade::runtime::RelationalRuntime,
    basis: &worth_relational::facade::branch::AdmittedRelationalBranchBasis,
    candidate: &WorthQueryRetainedOutputCandidate,
) -> Result<bool, WorthQueryOutputDemandDenial>
where
    Schema: ApplicationSchema + 'static,
    Family: WorthQueryProducerOutputFamily<Schema>,
{
    let (_, installed) = application
        .installed_producers
        .select_exact::<Family>(candidate.binding)?;
    if installed.declaration.owned_scope_entity.is_none() {
        return Ok(true);
    }
    let graph = application.primary_provider.graph_ref();
    let publisher = graph.application_publication_ref().ok_or_else(|| {
        WorthQueryOutputDemandDenial::new(
            WorthQueryOutputDemandDenialKind::ForeignSource,
            Family::IDENTITY,
        )
    })?;
    if let Some(publication) = candidate.required_publication.as_ref() {
        return publication
            .matches_current_ownership_at(execution, &publisher.native, basis)
            .map_err(super::super::super::native_restoration::native_denial);
    }
    let Some(checkpoint) = candidate.recovered_checkpoint.as_ref() else {
        return Ok(false);
    };
    let Some(dependency) = checkpoint.producer_dependency else {
        return Ok(false);
    };
    let meaning = RequiredOutputPublicationMeaning {
        implementation: checkpoint.implementation,
        family: Family::IDENTITY.to_owned(),
        source_scope: worth_relational::facade::identity::EntityId::new(
            worth_relational::facade::identity::PartitionId::new(checkpoint.scope.partition_id()),
            checkpoint.scope.local_slot(),
            checkpoint.scope.generation(),
        ),
        source_partition: CanonicalDigestId::new(checkpoint.source_partition),
        source_epoch: CanonicalDigestId::new(checkpoint.source),
    };
    let publication = runtime
        .readmit_current_owned_output_successor(
            execution,
            &publisher.native,
            basis,
            &checkpoint.producer,
            &meaning,
        )
        .map_err(super::super::super::native_restoration::native_denial)?;
    let Some(publication) = publication else {
        return Ok(false);
    };
    let roles = checkpoint
        .roles
        .iter()
        .map(|role| RecordedRequiredOutputRole {
            role: &role.role,
            entity_name: &role.entity_name,
            kind: graph
                .layout_ref()
                .entity_kind(&role.entity_name)
                .expect("the installed checkpoint admitted the entity"),
            posture: match role.posture {
                WorthQueryApplicationOutputPosture::Create => RequiredOutputRolePosture::Create,
                WorthQueryApplicationOutputPosture::Preserve => RequiredOutputRolePosture::Preserve,
                WorthQueryApplicationOutputPosture::Retire => RequiredOutputRolePosture::Retire,
            },
            entity: Some(role.entity),
        });
    publication
        .matches_recorded_description(
            execution,
            &checkpoint.producer,
            &dependency,
            &meaning,
            roles,
        )
        .map_err(super::super::super::native_restoration::native_denial)
}
