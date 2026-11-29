use worth_foundational::facade::{ScalarAspectType, ValueDecodeBounds};
use worth_query_declaration::archive_decode_authority::ARCHIVE_DECODE;
use worth_query_declaration::facade::application_schema::{
    ApplicationCanonicalValueContract, ApplicationSchemaMember,
    WorthQueryPortableApplicationSchemaParts, WorthQueryPortableApplicationSchemaRecord,
};

use crate::limits::WorthQueryPackageArchiveLimits;

#[test]
fn structured_canonical_metadata_survives_the_schema_frame() {
    let source = super::fixture::complete_untrusted_schema_record();
    let mut field = source.members()[2].clone();
    let ApplicationSchemaMember::Field {
        canonical,
        scalar_family,
        ..
    } = &mut field
    else {
        panic!("fixture field must be present")
    };
    *canonical = Some(ApplicationCanonicalValueContract::of::<String>(
        ValueDecodeBounds::new(2048, 128, 8, 12),
    ));
    *scalar_family = ScalarAspectType::String;
    let record = WorthQueryPortableApplicationSchemaRecord::from_untrusted_parts(
        ARCHIVE_DECODE,
        WorthQueryPortableApplicationSchemaParts {
            owner: source.owner().to_owned(),
            name: source.name().to_owned(),
            major: source.major(),
            minor: source.minor(),
            members: vec![source.members()[0].clone(), field.clone()],
            contributions: Vec::new(),
        },
    );
    let limits = WorthQueryPackageArchiveLimits::DEFAULT;
    let frame = super::frame_payload(&super::encode_payload(&record, limits));
    let mut decoder = crate::facade::WorthQueryPackageArchiveRecordDecoder::new(limits);
    let decoded = decoder.decode_frame(&frame).unwrap();
    assert_eq!(
        decoded.record(),
        &worth_query_installation::facade::WorthQueryPortablePackageRecord::ApplicationSchema(
            record
        ),
    );
}
