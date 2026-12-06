//! One fixed-width binary value derives and archives under both field owners.
use worth_query_testkit_package_archive::facade::package_archive::archive_protocol::application_schema_record::{
    decode_package_archive, encode_package_archive, schema_view, WorthQueryPackageArchiveLimits,
    WorthQueryPortableDomainIdentity, WorthQueryPortableDomainPackage,
    WorthQueryPortablePackageRecord,
};
use worth_query_decl::facade::application_schema::{fragment::*, *};
use worth_query_decl::facade::{
    worth_query_native_scalar_bindings, WorthQueryRecord,
};

mod binary_values;
use binary_values::{Measurement, MeasurementBinding, Position};

worth_query_native_scalar_bindings!(Values);
impl Scalar<Measurement> for Values {
    type Binding = MeasurementBinding;
}

struct BinarySchema;
struct Measurements;
struct Reading;
struct LinkFacts;
struct Link;

impl Fragment for Measurements {
    type Truth = worth_query_decl::facade::application_schema::fragment::Branched;
    const NAME: &'static str = "measurements";
    type Bindings = Values;
    type Members = (Reading,);
}
impl Entity for Reading {
    type Placement = worth_query_decl::facade::application_schema::fragment::Inherited;
    const NAME: &'static str = "Reading";
    type Aspects = (ReadingFacts,);
    type Relations = (WithAspects<Link, (LinkFacts,)>,);
}
impl Aspect for LinkFacts {
    const NAME: &'static str = "LinkFacts";
    type Row = ReadingRow;
}
impl Relation for Link {
    const NAME: &'static str = "Link";
    type To = Reading;
}
#[derive(WorthQueryRecord)]
#[worth_query(bindings = Values, aspect = ReadingFacts, fragment = Measurements, entity = Reading)]
struct ReadingRow {
    sample: Measurement,
}
impl ApplicationSchema for BinarySchema {
    const OWNER: &'static str = "archive.tests";
    const NAME: &'static str = "BinarySchema";

    fn declaration(
    ) -> Result<ApplicationSchemaDeclaration<Self>, ApplicationSchemaDeclarationDenial> {
        ApplicationSchemaDeclarationBuilder::from_fragment(Measurements)?.build()
    }
}

#[test]
fn nested_binary_value_and_both_archived_field_owners_round_trip() {
    let value = Measurement {
        position: Position(257),
        valid: true,
    };
    let encoded = MeasurementBinding::encode(&value).unwrap();
    let ApplicationValue::InlineBytes(bytes) = &encoded else {
        panic!("binary binding emits inline bytes")
    };
    assert_eq!(bytes.as_bytes(), &[3, 2, 1, 1, 1]);
    assert_eq!(MeasurementBinding::decode(&encoded), Ok(value));
    assert!(MeasurementBinding::encode(&Measurement {
        position: Position(0),
        ..value
    })
    .is_err());
    let malformed =
        ApplicationValue::InlineBytes(InlineBytes::try_new(vec![3, 2, 0, 0, 1]).unwrap());
    assert!(MeasurementBinding::decode(&malformed).is_err());

    let package = WorthQueryPortableDomainPackage::new(WorthQueryPortableDomainIdentity::new(
        BinarySchema::OWNER,
        1,
        0,
    ))
    .application_schema(BinarySchema::declaration().unwrap())
    .validate()
    .unwrap();
    let exported = package.export_typed_records().unwrap();
    let source = schema_view(&exported);
    let limits = WorthQueryPackageArchiveLimits::DEFAULT;
    let archive = encode_package_archive(&exported, limits).unwrap();
    let decoded_archive = decode_package_archive(&archive, limits).unwrap();
    let decoded = decoded_archive
        .frames()
        .iter()
        .find(|frame| {
            matches!(
                frame.record(),
                WorthQueryPortablePackageRecord::ApplicationSchema(_)
            )
        })
        .expect("archive carries the application schema");
    assert_eq!(decoded.record(), source.record());
    let WorthQueryPortablePackageRecord::ApplicationSchema(schema) = decoded.record() else {
        panic!("schema frame decodes as an application schema")
    };
    let reference = MeasurementBinding::canonical_contract().unwrap();
    assert!(schema.members().iter().any(|member| matches!(member,
        ApplicationSchemaMember::Field { entity, canonical: Some(contract), .. }
            if entity == "Reading" && contract == &reference
    )));
    assert!(schema.members().iter().any(|member| matches!(member,
        ApplicationSchemaMember::RelationAspect { definition }
            if definition.parts().relation == "Link"
                && definition.parts().fields.iter().any(|field| field.canonical.as_ref() == Some(&reference))
    )));
}
