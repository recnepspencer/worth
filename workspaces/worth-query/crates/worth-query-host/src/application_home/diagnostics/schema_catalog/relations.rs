//! Relations with every declared integrity law, payload field and merge policy.

use std::collections::BTreeMap;

use worth_query_declaration::facade::application_schema::{
    ApplicationRelationCardinality as Cardinality,
    ApplicationRelationCrossContextPolicy as CrossContext,
    ApplicationRelationDeletionPolicy as Deletion, ApplicationRelationIntegrityRecord,
    ApplicationRelationUniquenessScope as Uniqueness, ApplicationSchemaMember as Member,
};
use worth_query_execution::facade::branch_merge::{
    DeclaredColumnOwner, MergePoliciesDescription, WorthQuerySetDiscipline,
};

use super::super::catalog::{
    CrossContextSummary, EdgeUniquenessSummary, FieldDescriptor, GraphLawSummary,
    RelationDeletionPolicySummary, RelationDescriptor, RelationMergePolicySummary,
};
use super::{sort_fields, ColumnPolicies};

pub(super) fn relations(
    members: &[Member],
    columns: &ColumnPolicies,
    policies: &MergePoliciesDescription,
) -> Vec<RelationDescriptor> {
    let sets: BTreeMap<&str, WorthQuerySetDiscipline> = policies
        .sets
        .iter()
        .map(|set| (set.relation.as_str(), set.discipline))
        .collect();
    let mut payloads = payload_fields(members, columns);
    let mut relations: Vec<_> = members
        .iter()
        .filter_map(|member| match member {
            Member::Relation {
                relation,
                from,
                to,
                integrity,
            } => Some(RelationDescriptor {
                name: relation.clone(),
                from_entity: from.clone(),
                to_entity: to.clone(),
                deletion: deletion(integrity.deletion),
                graph_laws: graph_laws(integrity),
                payload_fields: payloads.remove(relation.as_str()).unwrap_or_default(),
                merge_policy: merge_policy(sets.get(relation.as_str()).copied()),
            }),
            _ => None,
        })
        .collect();
    relations.sort_by(|a, b| a.name.cmp(&b.name));
    relations
}

fn payload_fields<'m>(
    members: &'m [Member],
    columns: &ColumnPolicies,
) -> BTreeMap<&'m str, Vec<FieldDescriptor>> {
    let mut payloads = BTreeMap::<&str, Vec<FieldDescriptor>>::new();
    for member in members {
        let Member::RelationAspect { definition } = member else {
            continue;
        };
        let parts = definition.parts();
        let fields = payloads.entry(parts.relation.as_str()).or_default();
        fields.extend(parts.fields.iter().map(|field| FieldDescriptor {
            aspect: parts.aspect.clone(),
            name: field.field.clone(),
            value_type: field.value_type.clone(),
            scalar_family: format!("{:?}", field.scalar_family),
            unique: false,
            equality_queryable: field.equality_queryable,
            writable: field.writable,
            merge_policy: columns.field(
                DeclaredColumnOwner::Relation,
                &parts.relation,
                &parts.aspect,
                &field.field,
            ),
        }));
    }
    for fields in payloads.values_mut() {
        sort_fields(fields);
    }
    payloads
}

fn merge_policy(discipline: Option<WorthQuerySetDiscipline>) -> RelationMergePolicySummary {
    match discipline {
        None => RelationMergePolicySummary::FailOnConflict,
        Some(WorthQuerySetDiscipline::UnionOnly) => RelationMergePolicySummary::UnionOnly,
        Some(WorthQuerySetDiscipline::TombstonedDelta(concurrent_rule)) => {
            RelationMergePolicySummary::TombstonedDelta { concurrent_rule }
        }
    }
}

const fn deletion(policy: Deletion) -> RelationDeletionPolicySummary {
    match policy {
        Deletion::RetainDanglingForAudit => RelationDeletionPolicySummary::RetainDanglingForAudit,
        Deletion::CascadeDeleteRelations => RelationDeletionPolicySummary::CascadeDeleteRelations,
        Deletion::RejectDeleteWithLiveRelations => {
            RelationDeletionPolicySummary::RejectDeleteWithLiveRelations
        }
        Deletion::RequireRelationDeletionInSameCommit => {
            RelationDeletionPolicySummary::RequireRelationDeletionInSameCommit
        }
        Deletion::RequireRelationRetirement => {
            RelationDeletionPolicySummary::RequireRelationRetirement
        }
        Deletion::CascadeDeleteEntities => RelationDeletionPolicySummary::CascadeDeleteEntities,
    }
}

/// The declared laws, in `GraphLawSummary` order.
fn graph_laws(integrity: &ApplicationRelationIntegrityRecord) -> Vec<GraphLawSummary> {
    let laws = [
        integrity.acyclic.then_some(GraphLawSummary::Acyclic),
        (!integrity.endpoints.self_edges_allowed).then_some(GraphLawSummary::NoSelfEdges),
        integrity
            .unique
            .map(|scope| GraphLawSummary::Unique(uniqueness(scope))),
        integrity
            .owned
            .as_ref()
            .map(|owned| GraphLawSummary::OwnedParentChild {
                child: owned.child.clone(),
                aspect: owned.aspect.clone(),
                field: owned.field.clone(),
                cascade_delete: owned.cascade_delete,
            }),
        cardinality(&integrity.cardinality),
        integrity.symmetric.then_some(GraphLawSummary::Symmetric),
        integrity
            .same_partition_endpoints
            .then_some(GraphLawSummary::SamePartition),
        cross_context(integrity.cross_context_policy()).map(GraphLawSummary::CrossContext),
        integrity.orbit.then_some(GraphLawSummary::Orbit),
        integrity
            .reaches_at_least
            .as_ref()
            .map(|reach| GraphLawSummary::MinReachability {
                minimum_reachable_targets: reach.minimum_reachable_targets,
                target_kinds: canonical_kinds(&reach.target_kinds),
            }),
        integrity
            .recursive
            .as_ref()
            .map(|closure| GraphLawSummary::ReachabilityClosure {
                index: closure.index.clone(),
                max_depth: closure.max_depth,
                max_pairs: closure.max_pairs,
            }),
    ];
    laws.into_iter().flatten().collect()
}

/// Target kinds in one canonical order, each named once.
fn canonical_kinds(kinds: &[String]) -> Vec<String> {
    let mut kinds = kinds.to_vec();
    kinds.sort();
    kinds.dedup();
    kinds
}

/// A cardinality law exists where any bound is declared.
fn cardinality(bounds: &Cardinality) -> Option<GraphLawSummary> {
    let law = GraphLawSummary::Cardinality {
        source_min: bounds.source_min,
        source_max: bounds.source_max,
        target_min: bounds.target_min,
        target_max: bounds.target_max,
        pair_min: bounds.pair_min,
        pair_max: bounds.pair_max,
    };
    let declared = [
        bounds.source_min,
        bounds.source_max,
        bounds.target_min,
        bounds.target_max,
        bounds.pair_min,
        bounds.pair_max,
    ]
    .iter()
    .any(Option::is_some);
    declared.then_some(law)
}

const fn uniqueness(scope: Uniqueness) -> EdgeUniquenessSummary {
    match scope {
        Uniqueness::DirectedSemanticEdge => EdgeUniquenessSummary::DirectedSemanticEdge,
        Uniqueness::NormalizedSymmetricEdge => EdgeUniquenessSummary::NormalizedSymmetricEdge,
    }
}

const fn cross_context(policy: CrossContext) -> Option<CrossContextSummary> {
    match policy {
        CrossContext::Forbid => None,
        CrossContext::AllowExplicit => Some(CrossContextSummary::AllowExplicit),
        CrossContext::SchemaControlled => Some(CrossContextSummary::SchemaControlled),
    }
}
