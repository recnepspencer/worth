use std::collections::BTreeMap;

use super::{BlobError, BlobKey, BlobNamespace, BlobPutOptions};

#[test]
fn object_addresses_enforce_utf8_byte_lengths_and_namespace_alphabet() {
    for invalid in ["", ".assets", "assets.", "a/b", "Assets", "café", "a\0b"] {
        assert!(matches!(
            BlobNamespace::parse(invalid),
            Err(BlobError::InvalidNamespace)
        ));
    }
    assert!(BlobNamespace::parse(&"a".repeat(128)).is_ok());
    assert!(BlobNamespace::parse(&"a".repeat(129)).is_err());
    assert_eq!(
        BlobNamespace::parse("_assets.v2-test").unwrap().as_str(),
        "_assets.v2-test"
    );
    assert!(BlobKey::parse(&"é".repeat(512)).is_ok());
    assert!(BlobKey::parse(&"é".repeat(513)).is_err());
    assert!(matches!(BlobKey::parse(""), Err(BlobError::InvalidKey)));
    assert!(matches!(
        BlobKey::parse("tree/\0"),
        Err(BlobError::InvalidKey)
    ));
    assert_eq!(BlobKey::parse("tree/葉").unwrap().as_str(), "tree/葉");
}

#[test]
fn metadata_limit_counts_key_and_value_bytes() {
    let mut options = BlobPutOptions {
        metadata: BTreeMap::from([("a".to_owned(), "b".repeat(8191))]),
        ..Default::default()
    };
    assert!(options.validate().is_ok());
    options.metadata.insert("c".to_owned(), String::new());
    assert!(matches!(
        options.validate(),
        Err(worth_foundational::facade::BlobPutOptionsDenial::MetadataLimitExceeded)
    ));
}
