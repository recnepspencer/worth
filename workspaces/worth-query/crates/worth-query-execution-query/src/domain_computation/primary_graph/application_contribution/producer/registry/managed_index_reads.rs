//! Resolve declared producer Parents against compiled Source dependencies.
use super::super::ProducerIndexBasis as Basis;
use super::{denial, DeclaredProducerBinding, DenialKind};
use crate::domain_computation::primary_graph::WorthQueryPrimaryGraphInstallationDenial;
use worth_query_declaration::facade::{
    application_query::{
        ApplicationQueryBindingReferenceParts, ApplicationQueryRootPathSourceKind,
    },
    application_schema::{ApplicationOperationProgramTarget, ApplicationSchemaMember},
};
use worth_query_installation::facade::{
    ApplicationSchema, WorthQueryCompiledApplicationOperationContracts,
    WorthQueryInstalledApplicationSchema, WorthQueryInstalledGraphReadContract,
};

pub(super) fn check<S: ApplicationSchema>(
    producer: &DeclaredProducerBinding,
    inventory: &std::collections::BTreeMap<String, DeclaredProducerBinding>,
    operation: &WorthQueryCompiledApplicationOperationContracts,
    schema: &WorthQueryInstalledApplicationSchema<S>,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    let refuse = || {
        denial(
            DenialKind::ProducerBindingMeaningMismatch,
            &producer.identity,
        )
    };
    let declared = &producer.managed_index_reads;
    let installed = operation.managed_index_reads();
    if producer.fresh_evaluation
        && (operation.has_shared_owner_managed_index_reads()
            || !installed
                .iter()
                .all(|parent| declared.iter().any(|(_, read)| read == parent)))
    {
        return Err(refuse());
    }

    if declared.is_empty() {
        return Ok(());
    }

    let authored = |entity: &str| !inventory.values().any(|item| item.outputs_entity(entity));
    let producer_operations: std::collections::BTreeSet<_> = inventory
        .values()
        .map(|item| item.operation_name.as_str())
        .collect();
    let mut parents = std::collections::BTreeSet::new();
    for (basis, parent) in declared {
        if !installed.contains(parent) || !parents.insert(parent) {
            return Err(refuse());
        }
        let access = schema
            .managed_index_parent_meaning(parent)
            .ok_or_else(refuse)?;
        let meaning = access.meaning();
        let entity = &meaning.definition().parts().entity;
        let authored_source = authored(entity);
        let own_output = producer.outputs_entity(entity)
            && !inventory.values().any(|other| {
                other.output_family_type != producer.output_family_type
                    && other.outputs_entity(entity)
            });
        if !admits_basis(
            *basis,
            producer.fresh_evaluation,
            producer.merge_only,
            authored_source,
            own_output,
        ) {
            return Err(refuse());
        }
        let admitted = |entity: &str| {
            authored(entity) || (*basis != Basis::AuthoredSource && producer.outputs_entity(entity))
        };
        if !authored(&parent.parts().scope_entity)
            || !reads_admitted(meaning.source_graph(), &admitted)
            || !reads_admitted(meaning.parent_graph(), &admitted)
            || (*basis == Basis::AuthoredSource
                && schema
                    .installed_declaration()
                    .members()
                    .iter()
                    .any(|member| {
                        let ApplicationSchemaMember::OperationProgram { operation, target } =
                            member
                        else {
                            return false;
                        };
                        producer_operations.contains(operation.as_str())
                            && (changes_source(
                                target,
                                meaning.source_graph(),
                                meaning.definition().parts().source.binding.parts(),
                            ) || changes_source(target, meaning.parent_graph(), parent.parts()))
                    }))
        {
            return Err(refuse());
        }
    }
    Ok(())
}

fn admits_basis(
    basis: Basis,
    fresh: bool,
    merge_only: bool,
    authored: bool,
    own_output: bool,
) -> bool {
    match basis {
        Basis::AuthoredSource => authored,
        Basis::PriorCommittedOutput => !fresh && !merge_only && own_output,
        Basis::SettledParent => fresh && merge_only && own_output,
    }
}

/// These read bases admit the indexed root and the stored paths that reach
/// it. A derived traversal or indirect selection has its own input authority.
fn reads_admitted(
    graph: &WorthQueryInstalledGraphReadContract,
    admitted: &impl Fn(&str) -> bool,
) -> bool {
    admitted(graph.root_entity())
        && graph
            .projections()
            .iter()
            .all(|projection| admitted(projection.entity()))
        && graph
            .predicates()
            .iter()
            .all(|predicate| admitted(predicate.field().0))
        && graph
            .ordering()
            .iter()
            .all(|ordering| admitted(ordering.field().0))
        && graph
            .root_paths()
            .iter()
            .flat_map(|path| path.steps())
            .all(|step| {
                step.source_kind() == ApplicationQueryRootPathSourceKind::Stored
                    && admitted(step.from())
                    && admitted(step.to())
            })
        && graph
            .root_paths()
            .iter()
            .all(|path| path.guards().is_empty())
        && graph.component_selection().is_none()
        && graph.orbit().is_none()
        && graph.relations().is_empty()
        && graph.related_predicates().is_empty()
}

/// An authored Source can still depend on a producer through its fields or
/// stored relations, even if that producer publishes a different entity kind.
fn changes_source(
    target: &ApplicationOperationProgramTarget,
    graph: &WorthQueryInstalledGraphReadContract,
    scope: &ApplicationQueryBindingReferenceParts,
) -> bool {
    use ApplicationOperationProgramTarget as Touch;
    match target {
        Touch::Create { entity } | Touch::Delete { entity } => {
            entity == &scope.scope_entity
                || entity == graph.root_entity()
                || graph
                    .root_paths()
                    .iter()
                    .flat_map(|path| path.steps())
                    .any(|step| step.from() == entity || step.to() == entity)
        }
        Touch::Write {
            entity,
            aspect,
            field,
        }
        | Touch::InitializeField {
            entity,
            aspect,
            field,
        } => {
            (entity == &scope.scope_entity
                && aspect == &scope.scope_aspect
                && field == &scope.scope_field)
                || graph.projections().iter().any(|read| {
                    read.entity() == entity && read.aspect() == aspect && read.field() == field
                })
                || graph
                    .predicates()
                    .iter()
                    .any(|read| read.field() == (entity.as_str(), aspect.as_str(), field.as_str()))
                || graph
                    .ordering()
                    .iter()
                    .any(|read| read.field() == (entity.as_str(), aspect.as_str(), field.as_str()))
        }
        Touch::RemoveAspect { entity, aspect } => {
            (entity == &scope.scope_entity && aspect == &scope.scope_aspect)
                || graph
                    .projections()
                    .iter()
                    .any(|read| read.entity() == entity && read.aspect() == aspect)
                || graph.predicates().iter().any(|read| {
                    let (owner, target, _) = read.field();
                    owner == entity && target == aspect
                })
                || graph.ordering().iter().any(|read| {
                    let (owner, target, _) = read.field();
                    owner == entity && target == aspect
                })
        }
        Touch::Link { relation, .. } | Touch::Unlink { relation, .. } => graph
            .root_paths()
            .iter()
            .flat_map(|path| path.steps())
            .any(|step| step.relation() == relation),
        _ => false,
    }
}
