use super::*;
use worth_foundational::facade::{
    AbsenceLaw, AspectContractRevision, AspectIdentity, ScalarAspectType,
};

#[test]
fn relation_aspect_compilation_refuses_equality_for_inline_bytes_and_domain_values() {
    for (scalar, binding, canonical) in [
        (ScalarAspectType::InlineBytes, "bytes", None),
        (
            ScalarAspectType::String,
            "test.relation-domain-value",
            Some(ApplicationCanonicalValueContract::domain_of::<String>(
                BOUNDS,
            )),
        ),
    ] {
        let field = ApplicationRelationFieldDefinition {
            field: "value".into(),
            presence: ApplicationFieldPresence::Required,
            scalar_family: scalar,
            value_type: binding.into(),
            canonical,
            unit: None,
            frame: None,
            writable: false,
            equality_queryable: true,
        };
        let declaration = relation_schema(field.clone());
        assert_eq!(
            collect_declared_fields(&declaration).unwrap_err().kind(),
            DenialKind::ContractMismatch
        );

        let declaration = relation_schema(ApplicationRelationFieldDefinition {
            equality_queryable: false,
            ..field
        });
        let fields = collect_declared_fields(&declaration).unwrap();
        let locus = ApplicationFieldBindingLocus::for_relation("Connects", "Payload", "value");
        assert_eq!(fields[&locus].0, scalar);
    }
}

fn relation_schema(
    field: ApplicationRelationFieldDefinition,
) -> ErasedApplicationSchemaDeclaration {
    let source = NestedSchema::declaration().unwrap();
    let mut parts =
        WorthQueryPortableApplicationSchemaRecord::project(source.erased()).into_parts();
    parts.members.extend([
        ApplicationSchemaMember::Relation {
            relation: "Connects".into(),
            from: "Entity".into(),
            to: "Entity".into(),
            integrity: ApplicationRelationIntegrity::same_context_unbounded_retain_dangling()
                .into(),
        },
        ApplicationSchemaMember::RelationAspect {
            definition: ErasedApplicationRelationAspectDefinition::from_untrusted_parts(
                ARCHIVE_DECODE,
                WorthQueryPortableRelationAspectParts {
                    relation: "Connects".into(),
                    from: "Entity".into(),
                    to: "Entity".into(),
                    aspect: "Payload".into(),
                    identity: AspectIdentity(0x423d),
                    revision: AspectContractRevision(1),
                    absence: AbsenceLaw::Required,
                    fields: vec![field],
                },
            ),
        },
    ]);
    parts.members.sort();
    validate_portable_application_schema_freshly(
        WorthQueryPortableApplicationSchemaRecord::from_untrusted_parts(ARCHIVE_DECODE, parts),
    )
    .unwrap()
}
