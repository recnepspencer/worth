use super::{ErasedApplicationQueryDefinition, WorthQueryPortableApplicationQueryParts};
use crate::application_query::{
    validate_portable_application_query_freshly, ApplicationQueryBasisSupport,
    ApplicationQueryCardinality, ApplicationQueryDefinitionBuilder,
    ApplicationQueryDefinitionDenial, ApplicationQueryDisclosureContract,
    ApplicationQueryDisclosurePosture, ApplicationQueryDisclosureRule,
    ApplicationQueryDisclosureSelector, ApplicationQueryInfluenceContract,
    ApplicationQueryLaneEligibility, ApplicationQueryParameterDefinition,
    ApplicationQueryResultShape, ApplicationQueryResultShapeBuilder,
    WorthQueryPortableApplicationQueryDisclosureParts,
    WorthQueryPortableApplicationQueryResultShapeParts,
};
use crate::application_schema::{
    validate_portable_application_schema_freshly, ApplicationAbilityRef, ApplicationEntityRef,
    ApplicationSchemaMember, WorthQueryPortableApplicationSchemaParts,
    WorthQueryPortableApplicationSchemaRecord,
};
use crate::archive_decode_authority::ARCHIVE_DECODE;
use crate::portable_identity::WorthQueryPortableTypeIdentity;
use worth_foundational::facade::{
    AspectMask, AspectValue, CanonicalFieldPath, FieldKey, ScalarAspectType,
};

struct Schema;
struct Entity;
struct Parameters;
struct Result;

crate::worth_query_structured_value_binding!(QueryParametersBinding for Parameters { identity: "worth.query.test.portable-query-parameters.v1" });
crate::worth_query_structured_value_binding!(QueryResultBinding for Result { identity: "worth.query.test.portable-query-result.v1" });
crate::worth_query_application_query!(
    Query for Schema,
    identity "worth.query.test.portable-query.v1",
    parameters QueryParametersBinding,
    result QueryResultBinding,
    scope Entity => "worth.query.test.portable-query-scope.v1",
    name "portable_query"
);
crate::worth_query_portable_type!(Result => "worth.query.test.portable-query-result.v1");

#[test]
fn typed_definition_round_trips_through_owned_untrusted_parts() {
    let original = typed_definition();
    let canonical = original.canonical_basis().clone();
    let parts = original.clone().into_parts();

    let reconstructed =
        ErasedApplicationQueryDefinition::from_untrusted_parts(ARCHIVE_DECODE, parts.clone());

    assert_eq!(reconstructed, original);
    assert_eq!(reconstructed.parts(), &parts);
    assert_eq!(reconstructed.canonical_basis(), &canonical);
}

#[test]
fn reconstructed_definition_owns_runtime_text_without_static_promotion() {
    let mut parts = typed_definition().into_parts();
    let dynamic_entity = ["Owned", "Entity"].join("");
    parts.name = format!("{}_query", dynamic_entity.to_lowercase());
    parts.root_entity = dynamic_entity.clone();
    parts.scope_entity = dynamic_entity.clone();
    parts.result_shape = ApplicationQueryResultShape::from_untrusted_parts(
        ARCHIVE_DECODE,
        WorthQueryPortableApplicationQueryResultShapeParts {
            query_type: parts.query_type.clone(),
            root_entity: dynamic_entity.clone(),
            result_type: parts.result_type.clone(),
            fields: Vec::new(),
            relations: Vec::new(),
        },
    );

    let reconstructed =
        ErasedApplicationQueryDefinition::from_untrusted_parts(ARCHIVE_DECODE, parts);

    assert_eq!(reconstructed.name(), "ownedentity_query");
    assert_eq!(reconstructed.root_entity(), dynamic_entity);
    assert_eq!(
        validate_portable_application_query_freshly(reconstructed.parts()),
        Ok(())
    );
}

#[test]
fn noncanonical_untrusted_sequences_are_preserved_and_fail_fresh_schema_readmission() {
    let mut parts = dynamically_owned_parts();
    parts.parameters = vec![parameter("zeta"), parameter("alpha")];
    let reconstructed =
        ErasedApplicationQueryDefinition::from_untrusted_parts(ARCHIVE_DECODE, parts);
    assert_eq!(reconstructed.parameters()[0].name(), "zeta");
    assert_eq!(reconstructed.parameters()[1].name(), "alpha");
    assert_eq!(
        validate_portable_application_query_freshly(reconstructed.parts()),
        Err(ApplicationQueryDefinitionDenial::InvalidCanonicalOrdering)
    );

    let mut members = vec![
        ApplicationSchemaMember::Entity {
            entity: "OwnedEntity".to_owned(),
        },
        ApplicationSchemaMember::ApplicationQuery {
            definition: reconstructed,
        },
    ];
    members.sort();
    let record = WorthQueryPortableApplicationSchemaRecord::from_untrusted_parts(
        ARCHIVE_DECODE,
        WorthQueryPortableApplicationSchemaParts {
            owner: "WORTH.tests".to_owned(),
            name: "portable-query-readmission".to_owned(),
            major: 1,
            minor: 0,
            members,
            contributions: Vec::new(),
        },
    );

    assert_eq!(
        validate_portable_application_schema_freshly(record),
        Err(crate::application_schema::ApplicationSchemaDeclarationDenial::InvalidApplicationQuery)
    );
}

#[test]
fn incomplete_disclosure_capability_is_total_to_construct_but_fails_fresh_validation() {
    let mut parts = dynamically_owned_parts();
    parts.disclosure = ApplicationQueryDisclosureContract::from_untrusted_parts(
        ARCHIVE_DECODE,
        WorthQueryPortableApplicationQueryDisclosureParts {
            posture: ApplicationQueryDisclosurePosture::Governed,
            classification: "restricted".to_owned(),
            capability_name: Some("ReadRestricted".to_owned()),
            capability_type: None,
            rules: Vec::new(),
        },
    );

    let reconstructed =
        ErasedApplicationQueryDefinition::from_untrusted_parts(ARCHIVE_DECODE, parts);

    assert_eq!(
        validate_portable_application_query_freshly(reconstructed.parts()),
        Err(ApplicationQueryDefinitionDenial::InvalidDisclosureContract)
    );
}

#[test]
fn row_disclosure_refuses_field_governance() {
    struct ReadRow;
    crate::worth_query_capability!(ReadRestricted in Schema);
    crate::worth_query_disclosure_classification!(Restricted);

    let ability = ApplicationAbilityRef::<Schema, ReadRow, Entity>::from_schema_identifiers(
        "ReadRow", "Entity",
    );
    assert!(typed_query(ApplicationQueryDisclosureContract::public())
        .disclose_rows_by(ability)
        .build()
        .is_ok());

    for disclosure in [
        ApplicationQueryDisclosureContract::governed_by(Restricted, ReadRestricted::reference()),
        ApplicationQueryDisclosureContract::installed_policy(Restricted),
    ] {
        assert!(typed_query(disclosure.clone()).build().is_ok());
        assert!(matches!(
            typed_query(disclosure).disclose_rows_by(ability).build(),
            Err(ApplicationQueryDefinitionDenial::InvalidDisclosureContract)
        ));
    }
}

#[test]
fn disclosure_field_masks_must_match_the_typed_selector_contract() {
    let mut parts = dynamically_owned_parts();
    let field = FieldKey::new("HiddenField").expect("fixture field key is valid");
    let selector = ApplicationQueryDisclosureSelector::InternalField {
        entity: "OwnedEntity".to_owned(),
        aspect: "HiddenFacts".to_owned(),
        field: "HiddenField".to_owned(),
        projection_mask: AspectMask::whole_aspect(),
        diagnostic_mask: AspectMask::new([CanonicalFieldPath::single(field)]),
    };
    parts.disclosure = ApplicationQueryDisclosureContract::from_untrusted_parts(
        ARCHIVE_DECODE,
        WorthQueryPortableApplicationQueryDisclosureParts {
            posture: ApplicationQueryDisclosurePosture::Public,
            classification: "public".to_owned(),
            capability_name: None,
            capability_type: None,
            rules: vec![ApplicationQueryDisclosureRule::from_untrusted_fields(
                ARCHIVE_DECODE,
                selector,
                AspectValue::Bool(true),
                ApplicationQueryInfluenceContract::forbid_all(),
            )],
        },
    );

    let reconstructed =
        ErasedApplicationQueryDefinition::from_untrusted_parts(ARCHIVE_DECODE, parts);

    assert_eq!(
        validate_portable_application_query_freshly(reconstructed.parts()),
        Err(ApplicationQueryDefinitionDenial::DisclosureSelectorMismatch)
    );
}

fn typed_definition() -> ErasedApplicationQueryDefinition {
    typed_query(ApplicationQueryDisclosureContract::public())
        .build()
        .expect("the typed fixture is valid")
        .into_erased()
}

fn typed_query(
    disclosure: ApplicationQueryDisclosureContract,
) -> ApplicationQueryDefinitionBuilder<Schema, Query, Parameters, Result, Entity> {
    let entity = ApplicationEntityRef::<Schema, Entity>::from_schema_identifier("Entity");
    let shape = ApplicationQueryResultShapeBuilder::<
        Schema,
        Query,
        Entity,
        Result,
        QueryResultBinding,
    >::new(entity)
    .build();
    ApplicationQueryDefinitionBuilder::declare(Query::reference())
        .root(entity)
        .scope(entity)
        .result_shape(shape)
        .cardinality(ApplicationQueryCardinality::ExactlyOne)
        .disclosure(disclosure)
        .basis_support(ApplicationQueryBasisSupport::current_and_pinned())
        .lanes(ApplicationQueryLaneEligibility::one_shot())
        .public()
}

fn dynamically_owned_parts() -> WorthQueryPortableApplicationQueryParts {
    let mut parts = typed_definition().into_parts();
    parts.name = "owned_query".to_owned();
    parts.root_entity = "OwnedEntity".to_owned();
    parts.scope_entity = "OwnedEntity".to_owned();
    parts.result_shape = ApplicationQueryResultShape::from_untrusted_parts(
        ARCHIVE_DECODE,
        WorthQueryPortableApplicationQueryResultShapeParts {
            query_type: parts.query_type.clone(),
            root_entity: "OwnedEntity".to_owned(),
            result_type: parts.result_type.clone(),
            fields: Vec::new(),
            relations: Vec::new(),
        },
    );
    parts
}

fn parameter(name: &str) -> ApplicationQueryParameterDefinition {
    ApplicationQueryParameterDefinition::from_untrusted_fields(
        ARCHIVE_DECODE,
        name.to_owned(),
        ScalarAspectType::String,
        WorthQueryPortableTypeIdentity::from_untrusted(
            ARCHIVE_DECODE,
            "worth.rust.string".to_owned(),
        ),
        None,
        None,
    )
}

#[test]
fn query_parameter_dimensions_change_canonical_meaning_and_reject_malformed_identity() {
    let source = typed_definition();
    let mut parts = source.clone().into_parts();
    parts.parameters = vec![ApplicationQueryParameterDefinition::from_untrusted_fields(
        ARCHIVE_DECODE,
        "distance".to_owned(),
        ScalarAspectType::UInt64,
        WorthQueryPortableTypeIdentity::declared("worth.tests.distance.v1"),
        Some("worth.units.metre.v1".to_owned()),
        Some("worth.frames.model.v1".to_owned()),
    )];
    let framed =
        ErasedApplicationQueryDefinition::from_untrusted_parts(ARCHIVE_DECODE, parts.clone());
    assert_eq!(
        validate_portable_application_query_freshly(framed.parts()),
        Ok(())
    );
    parts.parameters = vec![ApplicationQueryParameterDefinition::from_untrusted_fields(
        ARCHIVE_DECODE,
        "distance".to_owned(),
        ScalarAspectType::UInt64,
        WorthQueryPortableTypeIdentity::declared("worth.tests.distance.v1"),
        Some("worth.units.millimetre.v1".to_owned()),
        Some("worth.frames.model.v1".to_owned()),
    )];
    let changed =
        ErasedApplicationQueryDefinition::from_untrusted_parts(ARCHIVE_DECODE, parts.clone());
    assert_ne!(framed.canonical_basis(), changed.canonical_basis());
    parts.parameters = vec![ApplicationQueryParameterDefinition::from_untrusted_fields(
        ARCHIVE_DECODE,
        "distance".to_owned(),
        ScalarAspectType::UInt64,
        WorthQueryPortableTypeIdentity::declared("worth.tests.distance.v1"),
        Some(" ".to_owned()),
        None,
    )];
    let invalid = ErasedApplicationQueryDefinition::from_untrusted_parts(ARCHIVE_DECODE, parts);
    assert_eq!(
        validate_portable_application_query_freshly(invalid.parts()),
        Err(ApplicationQueryDefinitionDenial::InvalidPortableIdentity)
    );
}

#[path = "tests/closure.rs"]
mod closure;
#[path = "tests/managed_live.rs"]
mod managed_live;
#[path = "tests/root_paths.rs"]
mod root_paths;
