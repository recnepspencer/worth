pub use worth_query_declaration::facade::application_schema::{
    ApplicationEntityRef, ApplicationSchema, ApplicationSchemaDeclaration,
    ApplicationSchemaDeclarationBuilder,
};
pub use worth_query_declaration::facade::{
    application_query::ApplicationQueryDisclosurePosture,
    application_schema::ApplicationSchemaMember,
};
pub use worth_query_installation::facade::{
    WorthQueryExpectedPortablePackageIdentity, WorthQueryPortableDomainIdentity,
    WorthQueryPortableDomainPackage, WorthQueryPortablePackageReconstruction,
    WorthQueryPortablePackageReconstructionLimits, WorthQueryPortablePackageRecord,
    WorthQueryPortablePackageRecordFamily as Family,
};
pub use worth_query_package_archive::facade::*;

pub const CURRENT_MINIMAL_SCHEMA_HEX: &str = "0015000800000001000000380000000d617263686976652e74657374730000000d4d696e696d616c536368656d610000000100000000000000010001000000044974656d";

pub struct Schema;
pub struct Entity;

impl worth_query_declaration::facade::application_schema::fragment::Entity for Entity {
    type Placement = worth_query_declaration::facade::application_schema::fragment::Inherited;
    const NAME: &'static str = "Item";
    type Aspects = ();
    type Relations = ();
}

impl ApplicationSchema for Schema {
    const OWNER: &'static str = "archive.tests";
    const NAME: &'static str = "MinimalSchema";
    const MAJOR: u32 = 1;
    const MINOR: u32 = 0;

    fn declaration() -> Result<
        ApplicationSchemaDeclaration<Self>,
        worth_query_declaration::facade::application_schema::ApplicationSchemaDeclarationDenial,
    > {
        ApplicationSchemaDeclarationBuilder::from_fragment(FixtureRecords)?.build()
    }
}

pub fn schema_package() -> worth_query_installation::facade::WorthQueryValidatedPortableDomainPackage
{
    WorthQueryPortableDomainPackage::new(WorthQueryPortableDomainIdentity::new(
        "archive.tests",
        1,
        0,
    ))
    .application_schema(Schema::declaration().unwrap())
    .validate()
    .unwrap()
}

pub fn schema_view<'a>(
    exported: &'a worth_query_installation::facade::WorthQueryPortablePackageRecordSet,
) -> worth_query_installation::facade::WorthQueryPortablePackageRecordView<'a> {
    exported
        .views()
        .find(|view| view.family() == Family::ApplicationSchema)
        .unwrap()
}

pub fn encode_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub fn decode_hex(encoded: &str) -> Vec<u8> {
    encoded
        .as_bytes()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| {
            let pair = std::str::from_utf8(pair).unwrap();
            u8::from_str_radix(pair, 16).unwrap()
        })
        .collect()
}

pub use worth_query_declaration::facade::application_schema::validate_portable_application_schema_freshly;
pub use worth_query_installation::facade::WorthQueryPortablePackageReconstructionCandidate;

struct FixtureRecords;
impl worth_query_declaration::facade::application_schema::fragment::Fragment for FixtureRecords {
    type Truth = worth_query_declaration::facade::application_schema::fragment::Branched;
    const NAME: &'static str = "fixture_records";
    type Bindings = worth_query_declaration::facade::application_schema::fragment::NoBindings;
    type Members = (Entity,);
}
