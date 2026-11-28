//! Flat record authoring and hostile scalar descriptors meet the same compiler.
use super::*;
use worth_query_declaration::archive_decode_authority::ARCHIVE_DECODE;
use worth_query_declaration::facade::application_schema::*;
mod installed_read_scope;
mod model;
use model::*;

fn scalar(extra: bool, optional: bool) -> ErasedApplicationSchemaDeclaration {
    let source = FlatSchema::declaration().unwrap();
    let mut parts =
        WorthQueryPortableApplicationSchemaRecord::project(source.erased()).into_parts();
    let field = value();
    parts
        .members
        .push(ApplicationSchemaMember::ScalarAspectField {
            entity: field.entity().into(),
            aspect: field.aspect().into(),
            field: field.field().into(),
        });
    if extra {
        let sibling = parts
            .members
            .iter()
            .find_map(|member| match member {
                ApplicationSchemaMember::Field { entity, .. } if entity == field.entity() => {
                    Some(member.clone())
                }
                _ => None,
            })
            .unwrap();
        let mut sibling = sibling;
        if let ApplicationSchemaMember::Field { field, .. } = &mut sibling {
            *field = "sibling".into();
        }
        parts.members.push(sibling);
    }
    if optional {
        for member in &mut parts.members {
            if let ApplicationSchemaMember::Field {
                entity, presence, ..
            } = member
                && entity == field.entity()
            {
                *presence = ApplicationFieldPresence::Optional;
            }
        }
    }
    parts.members.sort();
    parts.members.dedup();
    validate_portable_application_schema_freshly(
        WorthQueryPortableApplicationSchemaRecord::from_untrusted_parts(ARCHIVE_DECODE, parts),
    )
    .unwrap()
}

#[test]
fn scalar_compilation_checks_the_exact_required_sole_field() {
    let flat = FlatSchema::declaration().unwrap();
    let structures = compile_portable_native_contract_records(flat.erased()).unwrap();
    let flat_record = structures
        .iter()
        .find(|record| record.entity() == value().entity())
        .unwrap();
    assert!(matches!(
        flat_record.contract().shape(),
        worth_foundational::facade::AspectShape::Struct(_)
    ));
    let scalar = scalar(false, false);
    let records = compile_portable_native_contract_records(&scalar).unwrap();
    let [record]: [_; 1] = records
        .iter()
        .filter(|record| record.entity() == value().entity())
        .collect::<Vec<_>>()
        .try_into()
        .unwrap();
    assert!(matches!(
        record.contract().shape(),
        worth_foundational::facade::AspectShape::Scalar(ScalarAspectType::UInt64)
    ));
    assert!(
        matches!(record.binding(), AspectBinding::EntityField { field } if field.as_str() == "value")
    );
    let scalar_meaning = ApplicationAspectValueMeaning::from_members(scalar.members())
        .unwrap()
        .into_iter()
        .find(|record| record.entity() == value().entity())
        .unwrap();
    let struct_meaning = ApplicationAspectValueMeaning::from_members(flat.erased().members())
        .unwrap()
        .into_iter()
        .find(|record| record.entity() == value().entity())
        .unwrap();
    assert_eq!(
        scalar_meaning.compare_predecessor(&struct_meaning),
        Err(ApplicationAspectMeaningPredecessorDenial::MeaningChangedWithoutRevision)
    );
    for invalid in [self::scalar(true, false), self::scalar(false, true)] {
        assert_eq!(
            compile_portable_native_contract_records(&invalid)
                .unwrap_err()
                .kind(),
            DenialKind::InvalidAspectShape
        );
    }
}
