use worth_foundational::facade::{AspectFieldLocator, LocatorAuthority};
use worth_relational_branch::internal_port::visibility::materialization::read_records::projection::RelationalBorrowedRecordReadDenial;

use worth_relational_contracts::internal_port::identity::data::record_ids::{EntityId, RelationId};
use worth_relational_contracts::internal_port::storage::data::read_records::RecordLifecycleState;
use worth_relational_contracts::internal_port::visibility::materialization::read_records::projection::contracts::projection_aspect_scope::ProjectionAspectScope;
use worth_relational_branch::internal_port::visibility::materialization::read_records::projection::adjacency_revision_read::{AdjacencyStructuralRevisionDenial, RelationalAdjacencyDirection};
use worth_relational_branch::internal_port::visibility::materialization::read_records::projection::view::VisibilityProjectionView;

use super::{
    AdjacencyDependency, EntityDependency, FieldDependency, FieldLocatorAuthority,
    PathDependencies, RelationDependency, RelationalAuthorizationDependencyDenial as Denial,
    RelationalAuthorizationDurableDependencies, RelationalAuthorizationObservationEvidence,
    RelationalAuthorizationTraversalDirection, DURABLE_DEPENDENCY_VERSION,
    MAXIMUM_AUTHORIZATION_DEPENDENCIES, MAXIMUM_AUTHORIZATION_DEPENDENCY_BYTES,
};

pub fn capture(
    view: &VisibilityProjectionView,
    closures: &crate::authorization::RelationalAuthorizationReachabilityIndexes,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    evidence: &RelationalAuthorizationObservationEvidence,
) -> Result<RelationalAuthorizationDurableDependencies, Denial> {
    if !view.is_exact_basis() {
        return Err(Denial::InexactSnapshot);
    }
    if evidence.paths().len() > MAXIMUM_AUTHORIZATION_DEPENDENCIES {
        return Err(Denial::DependencyBudgetExceeded);
    }
    execution
        .consult()
        .map_err(|stop| Denial::Execution(stop.into()))?;
    let storage = super::storage::capture_quote(evidence)?.admit(execution)?;
    let mut remaining = MAXIMUM_AUTHORIZATION_DEPENDENCIES;
    let mut string_bytes = 0usize;
    let principal = capture_entity(execution, view, evidence.principal(), &mut remaining)?;
    let scope = capture_entity(execution, view, evidence.scope(), &mut remaining)?;
    let mut paths = Vec::with_capacity(evidence.paths().len());
    for path in evidence.paths() {
        if !path.exhaustive() || path.matched() != path.witness().is_some() {
            return Err(Denial::IncompleteObservation);
        }
        consume(&mut remaining)?;
        if let Some(witness) = path.witness() {
            consume_many(&mut remaining, witness.entities().len())?;
        }
        let witness = path.witness().map(|witness| witness.entities().to_vec());
        let entities = super::storage::capture_list(
            path.entities().len(),
            path.entities()
                .iter()
                .map(|&entity| capture_entity(execution, view, entity, &mut remaining)),
        )?;
        let relations = super::storage::capture_list(
            path.relations().len(),
            path.relations()
                .iter()
                .map(|&relation| capture_relation(execution, view, relation, &mut remaining)),
        )?;
        let adjacencies = super::storage::capture_list(
            path.adjacency_lists().len(),
            path.adjacency_lists().iter().map(|dependency| {
                consume(&mut remaining)?;
                let direction = match dependency.direction() {
                    RelationalAuthorizationTraversalDirection::Forward => {
                        RelationalAdjacencyDirection::Outgoing
                    }
                    RelationalAuthorizationTraversalDirection::Reverse => {
                        RelationalAdjacencyDirection::Incoming
                    }
                };
                let revision = view
                    .bounded_adjacency_structural_revision(
                        execution,
                        dependency.entity(),
                        dependency.relation_kind(),
                        direction,
                        1,
                    )
                    .map_err(adjacency_denial)?
                    .revision();
                Ok(AdjacencyDependency {
                    entity: dependency.entity(),
                    relation_kind: dependency.relation_kind(),
                    direction: dependency.direction(),
                    revision,
                })
            }),
        )?;
        let fields = super::storage::capture_list(
            path.fields().len(),
            path.fields().iter().map(|(entity, locator)| {
                consume(&mut remaining)?;
                let locator_authority = match locator.aspect().authority() {
                    LocatorAuthority::Authoritative => FieldLocatorAuthority::Authoritative,
                    LocatorAuthority::Derived => FieldLocatorAuthority::Derived,
                    LocatorAuthority::Projected => FieldLocatorAuthority::Projected,
                    LocatorAuthority::SupportOnly => FieldLocatorAuthority::SupportOnly,
                    LocatorAuthority::Planned => FieldLocatorAuthority::Planned,
                    LocatorAuthority::ReceiptBearing => FieldLocatorAuthority::ReceiptBearing,
                };
                let [field] = locator.field_path().fields() else {
                    return Err(Denial::UnsupportedFieldLocator);
                };
                let aspect = locator.aspect().aspect_key().as_str();
                string_bytes = string_bytes
                    .checked_add(aspect.len())
                    .and_then(|sum| sum.checked_add(field.as_str().len()))
                    .ok_or(Denial::ByteBudgetExceeded)?;
                if string_bytes > MAXIMUM_AUTHORIZATION_DEPENDENCY_BYTES {
                    return Err(Denial::ByteBudgetExceeded);
                }
                let _locator_storage =
                    super::storage::locator_storage(execution, aspect, field.as_str())?;
                let authoritative_locator = AspectFieldLocator::new(
                    LocatorAuthority::Authoritative,
                    locator.aspect().aspect_key().clone(),
                    locator.field_path().clone(),
                );
                let revision = view
                    .entity_field_revision(execution, *entity, &authoritative_locator)
                    .map_err(Denial::Execution)?
                    .ok_or(Denial::DependencyUnavailable)?;
                Ok(FieldDependency {
                    entity: *entity,
                    locator_authority,
                    aspect: aspect.to_owned(),
                    field: field.as_str().to_owned(),
                    revision,
                })
            }),
        )?;
        let reachability = super::storage::capture_list(
            path.reachability_reads().len(),
            path.reachability_reads().iter().map(|read| {
                consume(&mut remaining)?;
                super::reachability::stamp(closures, *read)
            }),
        )?;
        paths.push(PathDependencies {
            matched: path.matched(),
            witness,
            entities,
            relations,
            adjacencies,
            fields,
            reachability,
        });
    }
    let data = super::DependencyData {
        version: DURABLE_DEPENDENCY_VERSION,
        principal,
        scope,
        paths,
    };
    let stamp = RelationalAuthorizationDurableDependencies {
        owned: std::sync::Arc::new(super::OwnedDependencies {
            data,
            _storage: storage,
        }),
    };
    stamp.check_wire_limits(execution)?;
    Ok(stamp)
}

pub(super) fn capture_entity(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    view: &VisibilityProjectionView,
    entity: EntityId,
    remaining: &mut usize,
) -> Result<EntityDependency, Denial> {
    consume(remaining)?;
    view.entity_record_with_projection_scope(
        execution,
        entity,
        ProjectionAspectScope::empty(),
        |record| {
            (record.lifecycle() == RecordLifecycleState::Live).then_some(EntityDependency {
                entity,
                kind: record.kind_id(),
                created_at: record.created_at_version(),
            })
        },
    )
    .map_err(Denial::Execution)?
    .ok_or(Denial::DependencyUnavailable)
}

pub(super) fn capture_relation(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    view: &VisibilityProjectionView,
    relation: RelationId,
    remaining: &mut usize,
) -> Result<RelationDependency, Denial> {
    consume(remaining)?;
    // Exact relation metadata admits the selected region head. A reopened
    // partition can answer this point read without loading its earlier history.
    let record = view
        .read_exact_relation_metadata(execution, relation)
        .map_err(|cause| match cause {
            RelationalBorrowedRecordReadDenial::ExactBasisRequired => Denial::InexactSnapshot,
            RelationalBorrowedRecordReadDenial::Execution(cause) => Denial::Execution(cause),
        })?
        .filter(|record| record.relation_id == relation)
        .ok_or(Denial::DependencyUnavailable)?;
    let (created_at, structural_revision) = view
        .read_exact_relation_versions(execution, relation)
        .map_err(|cause| match cause {
            RelationalBorrowedRecordReadDenial::ExactBasisRequired => Denial::InexactSnapshot,
            RelationalBorrowedRecordReadDenial::Execution(cause) => Denial::Execution(cause),
        })?
        .ok_or(Denial::DependencyUnavailable)?;
    Ok(RelationDependency {
        relation,
        kind: record.kind_id,
        created_at,
        structural_revision,
        source: record.source,
        target: record.target,
    })
}

pub(super) const fn adjacency_denial(denial: AdjacencyStructuralRevisionDenial) -> Denial {
    match denial {
        AdjacencyStructuralRevisionDenial::Execution(cause) => Denial::Execution(cause),
        AdjacencyStructuralRevisionDenial::WorkBudgetExceeded => Denial::DependencyBudgetExceeded,
        AdjacencyStructuralRevisionDenial::AnchorUnavailable => Denial::DependencyUnavailable,
        AdjacencyStructuralRevisionDenial::BasisUnavailable => Denial::SnapshotUnavailable,
    }
}

pub(super) fn consume(remaining: &mut usize) -> Result<(), Denial> {
    consume_many(remaining, 1)
}

pub(super) fn consume_many(remaining: &mut usize, amount: usize) -> Result<(), Denial> {
    *remaining = remaining
        .checked_sub(amount)
        .ok_or(Denial::DependencyBudgetExceeded)?;
    Ok(())
}
