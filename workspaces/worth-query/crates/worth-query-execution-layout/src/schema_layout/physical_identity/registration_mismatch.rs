//! The first incompatible member of a stored Native registration.
mod aspects;

use crate::denial::{WorthQuerySchemaLayoutDenial as Denial, WorthQuerySchemaLayoutDenialKind};
use worth_relational::facade::schema::{
    EntityKindRegistration, RelationIntegrityDeclarations, RelationKindRegistration,
};

pub(super) fn entity(
    stored: &EntityKindRegistration,
    installed: &EntityKindRegistration,
) -> Option<Denial> {
    let EntityKindRegistration {
        kind_id,
        kind_name,
        schema_id,
        schema_version_id,
        aspect_contract_declarations,
    } = stored;
    let difference = if kind_id != &installed.kind_id {
        format!(
            "kind ID {} stored, {} installed",
            kind_id.0, installed.kind_id.0
        )
    } else if kind_name != &installed.kind_name {
        format!(
            "kind name {kind_name} stored, {} installed",
            installed.kind_name
        )
    } else if schema_id != &installed.schema_id {
        format!(
            "schema {} stored, {} installed",
            schema_id.0, installed.schema_id.0
        )
    } else if schema_version_id != &installed.schema_version_id {
        format!(
            "schema version {} stored, {} installed",
            schema_version_id.0, installed.schema_version_id.0
        )
    } else {
        aspects::difference(
            aspect_contract_declarations,
            &installed.aspect_contract_declarations,
        )?
    };
    Some(mismatch(format!(
        "entity {}: {difference}",
        installed.kind_name
    )))
}

pub(super) fn relation(
    stored: &RelationKindRegistration,
    installed: &RelationKindRegistration,
) -> Option<Denial> {
    let RelationKindRegistration {
        kind_id,
        kind_name,
        schema_id,
        schema_version_id,
        cross_context_policy,
        cascade_delete_policy,
        aspect_contract_declarations,
        relation_integrity,
    } = stored;
    let difference = if kind_id != &installed.kind_id {
        format!(
            "kind ID {} stored, {} installed",
            kind_id.0, installed.kind_id.0
        )
    } else if kind_name != &installed.kind_name {
        format!(
            "kind name {kind_name} stored, {} installed",
            installed.kind_name
        )
    } else if schema_id != &installed.schema_id {
        format!(
            "schema {} stored, {} installed",
            schema_id.0, installed.schema_id.0
        )
    } else if schema_version_id != &installed.schema_version_id {
        format!(
            "schema version {} stored, {} installed",
            schema_version_id.0, installed.schema_version_id.0
        )
    } else if cross_context_policy != &installed.cross_context_policy {
        format!(
            "cross-context policy {cross_context_policy:?} stored, {:?} installed",
            installed.cross_context_policy
        )
    } else if cascade_delete_policy != &installed.cascade_delete_policy {
        format!(
            "cascade-delete policy {cascade_delete_policy:?} stored, {:?} installed",
            installed.cascade_delete_policy
        )
    } else if let Some(aspect) = aspects::difference(
        aspect_contract_declarations,
        &installed.aspect_contract_declarations,
    ) {
        aspect
    } else {
        integrity_difference(relation_integrity, &installed.relation_integrity)?
    };
    Some(mismatch(format!(
        "relation {}: {difference}",
        installed.kind_name
    )))
}

fn integrity_difference(
    stored: &RelationIntegrityDeclarations,
    installed: &RelationIntegrityDeclarations,
) -> Option<String> {
    let RelationIntegrityDeclarations {
        plan_revision,
        endpoint_kind_contracts,
        cardinality_contracts,
        uniqueness_contracts,
        symmetry_contracts,
        endpoint_deletion_integrity_contracts,
        acyclicity_contracts,
        partition_isolation_contracts,
        connectivity_minimum_contracts,
        aggregate_identity,
        current_publication_storage,
    } = stored;
    let member = [
        (
            "endpoint kind contracts",
            endpoint_kind_contracts != &installed.endpoint_kind_contracts,
        ),
        (
            "cardinality contracts",
            cardinality_contracts != &installed.cardinality_contracts,
        ),
        (
            "uniqueness contracts",
            uniqueness_contracts != &installed.uniqueness_contracts,
        ),
        (
            "symmetry contracts",
            symmetry_contracts != &installed.symmetry_contracts,
        ),
        (
            "endpoint deletion contracts",
            endpoint_deletion_integrity_contracts
                != &installed.endpoint_deletion_integrity_contracts,
        ),
        (
            "acyclicity contracts",
            acyclicity_contracts != &installed.acyclicity_contracts,
        ),
        (
            "partition isolation contracts",
            partition_isolation_contracts != &installed.partition_isolation_contracts,
        ),
        (
            "connectivity minimum contracts",
            connectivity_minimum_contracts != &installed.connectivity_minimum_contracts,
        ),
        (
            "aggregate identity",
            aggregate_identity != &installed.aggregate_identity,
        ),
        (
            "current publication storage",
            current_publication_storage != &installed.current_publication_storage,
        ),
    ]
    .into_iter()
    .find_map(|(member, changed)| changed.then_some(member));
    if let Some(member) = member {
        Some(format!(
            "{member} differ between stored and installed registrations"
        ))
    } else if plan_revision != &installed.plan_revision {
        Some(format!(
            "relation integrity plan revision {} stored, {} installed",
            plan_revision.0, installed.plan_revision.0
        ))
    } else {
        None
    }
}

pub(super) fn mismatch(subject: String) -> Denial {
    Denial::new(
        WorthQuerySchemaLayoutDenialKind::InvalidSchemaMember,
        subject,
    )
}
