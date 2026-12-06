use worth_foundational::facade::{AspectContractRevision, AspectIdentity, ScalarAspectType};
use worth_query_declaration::archive_decode_authority::ARCHIVE_DECODE;
use worth_query_declaration::facade::application_schema::*;
use worth_query_declaration::facade::portable_identity::WorthQueryPortableTypeIdentity;

mod capability;
mod operation;
mod query;

use capability::{application_capability, authorization_path};
use operation::{aftermath_contract, external_effect};
use query::application_query;

pub(super) const EXPECTED_MEMBER_COUNT: usize = 28;

pub(super) fn complete_untrusted_schema_record() -> WorthQueryPortableApplicationSchemaRecord {
    schema_record_with_projection_budget(Some(11))
}

pub(super) fn schema_record_with_projection_budget(
    projection_work: Option<usize>,
) -> WorthQueryPortableApplicationSchemaRecord {
    let members = members(projection_work);
    let member_count = u32::try_from(members.len()).unwrap();
    WorthQueryPortableApplicationSchemaRecord::from_untrusted_parts(
        ARCHIVE_DECODE,
        WorthQueryPortableApplicationSchemaParts {
            owner: "archive.tests".to_owned(),
            name: "CompleteUntrustedSchema".to_owned(),
            major: 4,
            minor: 2,
            members,
            contributions: contributions(member_count),
        },
    )
}

fn contributions(member_count: u32) -> Vec<ApplicationSchemaContributionProvenance> {
    vec![
        ApplicationSchemaContributionProvenance::from_untrusted_parts(
            ARCHIVE_DECODE,
            "worth.archive.tests.foundation.v1".to_owned(),
            (0..13).collect(),
        ),
        ApplicationSchemaContributionProvenance::from_untrusted_parts(
            ARCHIVE_DECODE,
            "worth.archive.tests.operations.v1".to_owned(),
            (13..member_count).collect(),
        ),
    ]
}

fn members(projection_work: Option<usize>) -> Vec<ApplicationSchemaMember> {
    let mut members = vec![
        ApplicationSchemaMember::Entity {
            entity: text("Entity"),
        },
        ApplicationSchemaMember::Aspect {
            absence: worth_foundational::facade::AbsenceLaw::Required,
            entity: text("Entity"),
            aspect: text("Aspect"),
            identity: AspectIdentity(17),
            revision: AspectContractRevision(3),
        },
        ApplicationSchemaMember::Field {
            content_format: None,
            entity: text("Entity"),
            aspect: text("Aspect"),
            field: text("field"),
            presence: ApplicationFieldPresence::Optional,
            scalar_family: ScalarAspectType::UInt64,
            canonical: None,
            value_type: text("worth.rust.u64"),
            unit: Some(text("count")),
            frame: Some(text("worth.tests.frame.v1")),
            writable: true,
            equality_queryable: true,
            unique: true,
        },
        ApplicationSchemaMember::Relation {
            relation: text("relates"),
            from: text("Entity"),
            to: text("Other"),
            integrity: worth_query_installation::facade::ApplicationRelationIntegrity::same_context_unbounded_retain_dangling().into(),
        },
        principal_binding("PrincipalBinding", None),
        ApplicationSchemaMember::ApplicationQuery {
            definition: application_query(),
        },
        ApplicationSchemaMember::ApplicationCapability {
            contract: application_capability(),
        },
        ApplicationSchemaMember::ApplicationCapabilityContext {
            context: text("Context"),
            context_type: type_id("context"),
        },
        ApplicationSchemaMember::ApplicationCapabilityContextEntitySlot {
            context: text("Context"),
            context_type: type_id("context"),
            slot: text("ResourceSlot"),
            slot_type: type_id("resource-slot"),
            entity: text("Entity"),
        },
        ApplicationSchemaMember::ApplicationCapabilityProvenance {
            provenance: text("Provenance"),
            provenance_type: type_id("provenance"),
        },
        ApplicationSchemaMember::Operation {
            operation: text("Apply"),
            input_type: type_id("input"),
        },
        ApplicationSchemaMember::OperationProgram {
            operation: text("Apply"),
            target: ApplicationOperationProgramTarget::Write {
                entity: text("Entity"),
                aspect: text("Aspect"),
                field: text("field"),
            },
        },
        ApplicationSchemaMember::OperationDecisionRead {
            operation: text("Apply"),
            target: ApplicationOperationDecisionReadTarget::Relation {
                relation: text("relates"),
                from: text("Entity"),
                to: text("Other"),
            },
        },
        ApplicationSchemaMember::OperationMutationPrecondition {
            operation: text("Apply"),
            target: ApplicationMutationPreconditionTarget::from_untrusted_fields(ARCHIVE_DECODE,
                ApplicationMutationPreconditionFamily::ExpectedFact,
                text("Entity"),
                text("Aspect"),
                text("field"),
            ),
        },
        external_effect(),
        ApplicationSchemaMember::OperationAftermath {
            operation: text("Apply"),
            contract: aftermath_contract(),
        },
        ApplicationSchemaMember::Policy {
            policy: text("Policy"),
        },
        ApplicationSchemaMember::Ability {
            ability: text("Read"),
            scope_entity: text("Entity"),
        },
        ApplicationSchemaMember::OperationAbility {
            operation: text("Apply"),
            ability: text("Read"),
            scope_entity: text("Entity"),
        },
        ApplicationSchemaMember::AbilityPolicy {
            ability: text("Read"),
            scope_entity: text("Entity"),
            policy: text("Policy"),
            paths: vec![authorization_path()],
        },
        ApplicationSchemaMember::Unit {
            unit: text("count"),
        },
        ApplicationSchemaMember::Effect {
            effect: text("Changed"),
            payload_type: type_id("effect-payload"),
        },
        ApplicationSchemaMember::OperationAftermath {
            operation: text("Reverse"),
            contract: aftermath_contract(),
        },
        ApplicationSchemaMember::Operation {
            operation: text("Refresh"),
            input_type: type_id("refresh-input"),
        },
        ApplicationSchemaMember::OperationPrincipalOnly {
            operation: text("Refresh"),
        },
        ApplicationSchemaMember::AbilityMaterialization {
            ability: text("Read"),
            index: text("read_materialized"),
            max_pairs: 4_096,
        },
    ];
    if let Some(maximum_work_units) = projection_work {
        members.insert(
            14,
            ApplicationSchemaMember::OperationProjectionWorkBudget {
                operation: text("Apply"),
                maximum_work_units,
            },
        );
    }
    members.push(principal_binding("BranchGrantSubject", Some("PrincipalBinding")));
    members
}

fn principal_binding(binding: &str, source: Option<&str>) -> ApplicationSchemaMember {
    ApplicationSchemaMember::PrincipalBinding {
        binding: text(binding),
        global_source: source.map(text),
        mapping_entity: text("Mapping"),
        identity_aspect: text("Identity"),
        identity_field: text("external"),
        status_aspect: text("Status"),
        status_field: text("enabled"),
        target_relation: text("maps-to"),
        principal_entity: text("Principal"),
        principal_identity_aspect: text("Identity"),
        principal_identity_field: text("principal-id"),
        principal_identity_scalar_family: ScalarAspectType::String,
        principal_identity_value_type: text("worth.rust.string"),
    }
}

fn type_id(name: &str) -> WorthQueryPortableTypeIdentity {
    WorthQueryPortableTypeIdentity::from_untrusted(ARCHIVE_DECODE, format!("worth.tests.{name}.v1"))
}

fn text(value: &str) -> String {
    value.to_owned()
}
