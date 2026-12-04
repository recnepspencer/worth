use worth_query_host::{
    facade::local_calendar::WorthQueryUtcOffset,
    packages::{decode_package_archive, WorthQueryPackageArchiveLimits},
};

#[test]
fn default_profile_exposes_archive_admission_and_civil_time() {
    assert!(decode_package_archive(&[], WorthQueryPackageArchiveLimits::DEFAULT).is_err());
    assert_eq!(
        WorthQueryUtcOffset::from_seconds_east(0).unwrap(),
        WorthQueryUtcOffset::UTC
    );
}
