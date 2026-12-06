//! The public authoring route and the distinct canonical transport meet here.
use super::*;
use crate::facade::WorthQueryPackageArchiveDenialKind as Kind;
use worth_query_declaration::archive_decode_authority::ARCHIVE_DECODE;
use worth_query_declaration::facade::application_schema::*;

struct Fixture;
struct Carrier;
struct Uses;
struct Negative;
struct Positive;
struct Coupling;
struct Cohorts;
impl worth_query_declaration::facade::application_schema::fragment::Entity for Carrier {
    type Placement = worth_query_declaration::facade::application_schema::fragment::Inherited;
    const NAME: &'static str = "E";
    type Aspects = ();
    type Relations = ();
}
impl ApplicationSchema for Fixture {
    const OWNER: &'static str = "archive.tests";
    const NAME: &'static str = "Logical";
    const MAJOR: u32 = 1;
    const MINOR: u32 = 0;
    fn declaration() -> Result<ApplicationSchemaDeclaration<Self>, Denial> {
        let carrier = ApplicationEntityRef::<Self, Carrier>::from_schema_identifier("E");
        let domain =
            ApplicationProjectedMemberDomainRef::<Self, Uses, Carrier>::new("Uses", carrier);
        let negative =
            ApplicationProjectedMemberCaseRef::<Self, Uses, Negative>::new(domain, "Negative");
        let positive =
            ApplicationProjectedMemberCaseRef::<Self, Uses, Positive>::new(domain, "Positive");
        let pair = || {
            ApplicationDerivedRelation::carrier_case(domain, negative)
                .unwrap()
                .reversed()
                .then(ApplicationDerivedRelation::carrier_case(domain, positive).unwrap())
        };
        let source = ApplicationDerivedRelationRef::<Self, Coupling, Uses, Uses>::projected(
            "Coupling", domain,
        );
        let reference =
            ApplicationComponentSetRef::<Self, Cohorts, Uses, Projected<Uses>>::projected(
                "Cohorts", domain,
            );
        ApplicationSchemaDeclarationBuilder::<Self>::from_fragment(FixtureRecords)?
            .projected_member_domain(
                ApplicationProjectedMemberDomainDefinition::new(domain)
                    .case(negative)
                    .unwrap()
                    .case(positive)
                    .unwrap(),
            )
            .derived_relation(
                source,
                pair()
                    .union(pair().reversed())
                    .intersection(pair().union(pair().reversed()))
                    .without_self_edges(),
                Laws::unbounded(),
            )
            .derived_components(ApplicationDerivedComponentSetDefinition::new(
                reference, source,
            ))
            .build()
    }
}

#[test]
fn logical_recipe_and_components_have_distinct_canonical_transport_and_real_carrier_closure() {
    let declaration = Fixture::declaration().unwrap();
    let record = WorthQueryPortableApplicationSchemaRecord::project(declaration.erased());
    let sources =
        application_derived_relation_source_closure(record.members(), "Coupling").unwrap();
    assert!(sources.physical.is_empty());
    assert_eq!(sources.projected_domains.len(), 1);
    assert_eq!(sources.projected_domains[0].carrier, "E");
    assert_eq!(sources.projected_domains[0].cases, ["Negative", "Positive"]);
    let mut restored = Vec::new();
    for member in record.members() {
        let bytes = encode_member(member);
        match member {
            Member::DerivedRelation { .. } => assert_eq!(&bytes[..4], &[0, 47, 0, 3]),
            Member::DerivedComponentSet { .. } => assert_eq!(&bytes[..4], &[0, 46, 0, 1]),
            _ => {}
        }
        restored.push(decode_member(&bytes));
    }
    assert_eq!(
        readmit(logical_schema(restored.clone())).unwrap().members(),
        readmit(logical_schema(record.members().to_vec()))
            .unwrap()
            .members()
    );
    let derived = restored
        .iter_mut()
        .find_map(|member| match member {
            Member::DerivedRelation { definition } => Some(definition),
            _ => None,
        })
        .unwrap();
    let mut parts = derived.parts().clone();
    let Node::CarrierLift { case, .. } = &mut parts.expression.nodes[0] else {
        unreachable!()
    };
    *case = "Foreign".into();
    *derived = Definition::from_untrusted_parts(ARCHIVE_DECODE, parts);
    assert!(matches!(
        readmit(logical_schema(restored)),
        Err(Denial::InvalidApplicationDerivedRelation {
            cause: Cause::ForeignCase,
            ..
        })
    ));
    for (tag, version) in [(46u16, 2u16), (47, 4)] {
        let bytes = [tag.to_be_bytes(), version.to_be_bytes()].concat();
        assert_eq!(
            try_decode_member(&bytes).unwrap_err().kind(),
            Kind::UnsupportedRecordVariant
        );
    }
}

#[test]
fn entity_paths_use_the_same_versioned_wire_grammar() {
    let relation = derived("Path", vec![source(SourceKind::Stored, "Edge")]);
    let mut expected = vec![0, 47, 0, 3];
    text(&mut expected, "Path");
    for _ in 0..2 {
        expected.extend_from_slice(&1u16.to_be_bytes());
        text(&mut expected, "E");
    }
    expected.extend_from_slice(&1u32.to_be_bytes());
    expected.extend_from_slice(&1u16.to_be_bytes());
    expected.extend_from_slice(&1u16.to_be_bytes());
    text(&mut expected, "Edge");
    for _ in 0..2 {
        expected.extend_from_slice(&1u16.to_be_bytes());
        text(&mut expected, "E");
    }
    for word in [3u16, 1, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0] {
        expected.extend_from_slice(&word.to_be_bytes());
    }
    assert_eq!(encode_member(&relation), expected);
    assert_eq!(decode_member(&expected), relation);
    assert_eq!(
        try_decode_member(&41u16.to_be_bytes()).unwrap_err().kind(),
        Kind::UnsupportedRecordVariant
    );
}

fn text(bytes: &mut Vec<u8>, value: &str) {
    bytes.extend_from_slice(&(value.len() as u32).to_be_bytes());
    bytes.extend_from_slice(value.as_bytes());
}

fn logical_schema(mut members: Vec<Member>) -> WorthQueryPortableApplicationSchemaRecord {
    members.sort();
    WorthQueryPortableApplicationSchemaRecord::from_untrusted_parts(
        ARCHIVE_DECODE,
        Parts {
            owner: Fixture::OWNER.into(),
            name: <Fixture as ApplicationSchema>::NAME.into(),
            major: 1,
            minor: 0,
            members,
            contributions: vec![],
        },
    )
}

struct FixtureRecords;
impl worth_query_declaration::facade::application_schema::fragment::Fragment for FixtureRecords {
    type Truth = worth_query_declaration::facade::application_schema::fragment::Branched;
    const NAME: &'static str = "fixture_records";
    type Bindings = worth_query_declaration::facade::application_schema::fragment::NoBindings;
    type Members = (Carrier,);
}
