//! Derived cohorts consume actual before/after sources through the common coordinator.
use worth_relational_contracts::internal_port::schema::data::RelationalSchemaRegistryFieldsPort as _;
pub mod discovery;
pub mod partition;
use super::*;
use crate::derived_relation::{
    DerivedRelationDenial, DerivedRelationHandle, DerivedRelationReadDenial,
};
use discovery::Discovery;

pub(in crate::internal_port::aggregate_identity::cohorts) fn collect(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    contract: &AggregateIdentityContractDeclaration,
    registry: &RelationalSchemaRegistry,
    before: &InvariantStateView<'_>,
    after: &InvariantStateView<'_>,
    effect: &AggregateChanges,
    work: &mut AggregateWork<'_, '_, '_, '_>,
) -> BuildResult<Option<Cohorts>> {
    let handle = handle(registry, contract, work)?;
    let components = matches!(
        contract.source,
        AggregateIdentitySource::DerivedComponents { .. }
    );
    let prepared = super::super::derived_source::with_views(
        before,
        after,
        effect.has_entity_deletions,
        None,
        work,
        |old, new| {
            let affected = crate::derived_relation::affected::collect(
                registry,
                &handle,
                &effect.adjacency,
                &effect.records,
                old,
                new,
            )?;
            let mut seeds = affected.roots;
            for member in affected.targets {
                discovery::insert(&mut seeds, member, new)?;
            }
            if seeds.is_empty() {
                return Ok(None);
            }
            let prior = discovery::collect(registry, &handle, &seeds, components, old)?;
            // Every retained before cohort participates after severing; direct
            // source endpoints alone are insufficient for the detached fragment.
            for group in &prior.groups {
                for member in group {
                    discovery::insert(&mut seeds, member.clone(), new)?;
                }
            }
            let proposed = discovery::collect(registry, &handle, &seeds, components, new)?;
            // Prefix support remains alive with both source discoveries through
            // this complete candidate acquisition, before any identity transition.
            Ok(Some((prior, proposed, affected.support)))
        },
    )?;
    let Some((prior, proposed, _prefix_support)) = prepared else {
        return Ok(None);
    };
    let proposed_groups = if components {
        partition::maintain(execution, &prior, &proposed, work)?
    } else {
        proposed.groups
    };
    finish(
        contract,
        registry,
        before,
        prior.groups,
        proposed_groups,
        work,
    )
    .map(Some)
}

pub(in crate::internal_port::aggregate_identity) fn groups(
    registry: &RelationalSchemaRegistry,
    contract: &AggregateIdentityContractDeclaration,
    seeds: &BTreeSet<Member>,
    view: &InvariantStateView<'_>,
    endpoints: Option<&scoped::EndpointAvailability<'_, '_>>,
    work: &mut AggregateWork<'_, '_, '_, '_>,
) -> BuildResult<Vec<BTreeSet<Member>>> {
    let handle = handle(registry, contract, work)?;
    let components = matches!(
        contract.source,
        AggregateIdentitySource::DerivedComponents { .. }
    );
    super::super::derived_source::with_views(
        endpoints.map_or(view, |scope| scope.before),
        view,
        endpoints.is_some_and(|scope| scope.has_entity_deletions),
        endpoints.and_then(|scope| scope.mark_unavailable),
        work,
        |_, source| {
            source.capture_successors = !components;
            discovery::collect(registry, &handle, seeds, components, source)
                .map(|discovery| discovery.groups)
        },
    )
}

fn handle(
    registry: &RelationalSchemaRegistry,
    contract: &AggregateIdentityContractDeclaration,
    work: &mut AggregateWork<'_, '_, '_, '_>,
) -> BuildResult<DerivedRelationHandle> {
    let Some(identity) = contract.source.derived_relation() else {
        return work.invalid(PlanDenial::DefinitionUnavailable);
    };
    let bytes = identity
        .schema
        .0
        .len()
        .checked_add(identity.name.len())
        .ok_or(worth_execution::MapKernelFailure::ResultCapacityExceeded)?;
    let levels = u64::from(
        usize::BITS
            - (*registry.owner_derived_relations())
                .len()
                .max(1)
                .leading_zeros(),
    );
    work.checkpoint(
        (bytes as u64)
            .checked_mul(11)
            .and_then(|n| n.checked_mul(levels))
            .ok_or(worth_execution::MapKernelFailure::ResultCapacityExceeded)?,
    )?;
    registry
        .derived_relation(identity)
        .ok_or(worth_execution::MapKernelFailure::Domain(
            PlanDenial::DefinitionUnavailable,
        ))
}
