//! Exact registration differences at the original role admission boundary.
use super::value_layout::{lower, schema};
use super::*;
use crate::denial::WorthQuerySchemaLayoutDenialKind;
use worth_foundational::facade::{aspects, AspectKey, FieldKey, ScalarAspectType};
use worth_relational::facade::{
    config::{CascadeDeletePolicy, CrossContextPolicy},
    schema::{
        AspectBinding, DeclaredAspectContractBinding, EntityKindRegistration,
        KindAspectContractDeclarations, RelationKindRegistration, SchemaId, SchemaVersionId,
    },
};

#[test]
fn original_entity_aspect_refusal_names_both_revisions() {
    let stored = entity(vec![aspect("facts", 4, "count", false)], 1);
    let installed = entity(vec![aspect("facts", 5, "count", false)], 1);
    assert_mismatch(
        &stored,
        &installed,
        "entity Parcel: aspect facts revision 4 stored, 5 installed",
    );
}

#[test]
fn original_relation_aspect_refusal_names_both_revisions() {
    let stored = relation(4, CrossContextPolicy::Forbid);
    let installed = relation(5, CrossContextPolicy::Forbid);
    assert_mismatch(
        &stored,
        &installed,
        "relation AssignedTo: aspect weight revision 4 stored, 5 installed",
    );
}

#[test]
fn original_relation_refusal_names_a_changed_endpoint_role() {
    let contract = aspects()
        .contract()
        .for_key(AspectKey::new("assignee").unwrap())
        .identified_by(AspectIdentity(1))
        .at_revision(aspects().vocabulary().revision(4))
        .reference_entity();
    let stored = relation_with(
        DeclaredAspectContractBinding {
            binding: AspectBinding::RelationSourceEndpoint,
            contract: contract.clone(),
        },
        CrossContextPolicy::Forbid,
    );
    let installed = relation_with(
        DeclaredAspectContractBinding {
            binding: AspectBinding::RelationTargetEndpoint,
            contract,
        },
        CrossContextPolicy::Forbid,
    );
    assert_mismatch(
        &stored,
        &installed,
        "relation AssignedTo: aspect assignee binding relation-source-endpoint stored, relation-target-endpoint installed (revision 4 stored, 4 installed)",
    );
}

#[test]
fn original_application_role_lookup_preserves_the_candidate_aspect_difference() {
    let stored = RelationalSchemaRegistry::new()
        .register_entity_kind(EntityKindRegistration {
            kind_id: KindId(1),
            kind_name: "Zulu".to_owned(),
            schema_id: SchemaId("Delivery".to_owned()),
            schema_version_id: SchemaVersionId(1),
            aspect_contract_declarations: KindAspectContractDeclarations::new(vec![aspect(
                "facts", 4, "count", false,
            )]),
        })
        .unwrap();
    let mut installed = super::value_layout::contracts();
    installed.by_entity.insert(
        "Zulu".to_owned(),
        KindAspectContractDeclarations::new(vec![aspect("facts", 5, "count", false)]),
    );
    // This declaration also has a provider lookalike. Register its exact
    // equivalent so lookup reaches the changed authored role.
    let stored = stored
        .register_entity_kind(EntityKindRegistration {
            kind_id: KindId(2),
            kind_name: "worth-query-provider-idempotency".to_owned(),
            schema_id: SchemaId("Delivery".to_owned()),
            schema_version_id: SchemaVersionId(1),
            aspect_contract_declarations: KindAspectContractDeclarations::default(),
        })
        .unwrap();
    let denial = source_application::resolve(
        &schema(false, false, false),
        &installed,
        &stored,
        &stored.authority_snapshot(),
    )
    .unwrap_err();
    assert_eq!(
        denial.kind(),
        WorthQuerySchemaLayoutDenialKind::InvalidSchemaMember
    );
    assert_eq!(
        denial.subject(),
        "entity Zulu: aspect facts revision 4 stored, 5 installed"
    );
}

#[test]
fn original_platform_role_lookup_names_its_missing_aspect() {
    let stored = entity(Vec::new(), 1);
    let denial = private_entity_role(
        &stored,
        &stored.authority_snapshot(),
        &BTreeSet::new(),
        "Parcel",
        "facts",
    )
    .unwrap_err();
    assert_eq!(
        denial.kind(),
        WorthQuerySchemaLayoutDenialKind::InvalidSchemaMember
    );
    assert_eq!(
        denial.subject(),
        "entity Parcel: required platform aspect facts is missing"
    );
}

#[test]
fn original_refusal_identifies_added_removed_and_changed_members() {
    let empty = entity(Vec::new(), 1);
    let facts = entity(vec![aspect("facts", 4, "count", false)], 1);
    let changed = entity(vec![aspect("facts", 4, "total", false)], 1);
    assert_mismatch(
        &empty,
        &facts,
        "entity Parcel: aspect facts missing from stored registration (revision 4 installed)",
    );
    assert_mismatch(
        &facts,
        &empty,
        "entity Parcel: aspect facts missing from installed registration (revision 4 stored)",
    );
    assert_mismatch(&facts, &changed, "entity Parcel: aspect facts field count missing from installed shape (revision 4 stored, 4 installed)");
    assert_mismatch(
        &empty,
        &entity(Vec::new(), 2),
        "entity Parcel: schema version 1 stored, 2 installed",
    );
    assert_mismatch(
        &relation(4, CrossContextPolicy::Forbid),
        &relation(4, CrossContextPolicy::AllowExplicit),
        "relation AssignedTo: cross-context policy Forbid stored, AllowExplicit installed",
    );
}

fn assert_mismatch(
    stored: &RelationalSchemaRegistry,
    installed: &RelationalSchemaRegistry,
    subject: &str,
) {
    let layout = lower(&schema(false, false, false), None);
    let denial = layout
        .roles
        .require_original(installed, stored)
        .unwrap_err();
    assert_eq!(
        denial.kind(),
        WorthQuerySchemaLayoutDenialKind::InvalidSchemaMember
    );
    assert_eq!(denial.subject(), subject);
}

fn entity(aspects: Vec<DeclaredAspectContractBinding>, version: u32) -> RelationalSchemaRegistry {
    RelationalSchemaRegistry::new()
        .register_entity_kind(EntityKindRegistration {
            kind_id: KindId(1),
            kind_name: "Parcel".to_owned(),
            schema_id: SchemaId("Delivery".to_owned()),
            schema_version_id: SchemaVersionId(version),
            aspect_contract_declarations: KindAspectContractDeclarations::new(aspects),
        })
        .unwrap()
}

fn relation(revision: u64, cross_context_policy: CrossContextPolicy) -> RelationalSchemaRegistry {
    relation_with(
        aspect("weight", revision, "pounds", true),
        cross_context_policy,
    )
}

fn relation_with(
    aspect: DeclaredAspectContractBinding,
    cross_context_policy: CrossContextPolicy,
) -> RelationalSchemaRegistry {
    RelationalSchemaRegistry::new()
        .register_relation_kind(RelationKindRegistration {
            kind_id: KindId(1),
            kind_name: "AssignedTo".to_owned(),
            schema_id: SchemaId("Delivery".to_owned()),
            schema_version_id: SchemaVersionId(1),
            cross_context_policy,
            cascade_delete_policy: CascadeDeletePolicy::RetainDanglingForAudit,
            aspect_contract_declarations: KindAspectContractDeclarations::new(vec![aspect]),
            relation_integrity: Default::default(),
        })
        .unwrap()
}

fn aspect(
    name: &str,
    revision: u64,
    column: &str,
    relation: bool,
) -> DeclaredAspectContractBinding {
    let field = FieldKey::new(name).unwrap();
    let binding = if relation {
        AspectBinding::RelationField { field }
    } else {
        AspectBinding::EntityField { field }
    };
    let contract = aspects()
        .contract()
        .for_key(AspectKey::new(name).unwrap())
        .identified_by(AspectIdentity(1))
        .at_revision(aspects().vocabulary().revision(revision))
        .struct_aspect(
            aspects()
                .struct_fields()
                .required(column, ScalarAspectType::UInt64)
                .finish()
                .unwrap(),
        );
    DeclaredAspectContractBinding { binding, contract }
}
