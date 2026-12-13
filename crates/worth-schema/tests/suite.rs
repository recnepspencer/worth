//! Declaration checks without a running home.
#![forbid(unsafe_code)]

use std::collections::BTreeSet;
use worth_id::TableId;
use worth_schema::{validate_schemes, Error, NamingScheme};
use worth_value::WorthBinaryValue;

#[test]
fn split_role_binds_type_and_column() -> Result<(), Error> {
    let scheme = NamingScheme::entity(
        "parts",
        "edge",
        1,
        "side",
        TableId::new(1),
        vec![(2, u64::FINGERPRINT)],
    );
    let left = scheme.label(2, &1_u64)?;
    let right = scheme.label(2, &2_u64)?;
    assert_ne!(left, right);
    assert!(matches!(scheme.label(2, &1_i64), Err(Error::Naming(_))));
    assert!(matches!(scheme.label(3, &1_u64), Err(Error::Naming(_))));
    Ok(())
}

#[test]
fn split_alphabet_requires_distinct_sides() {
    let tables = BTreeSet::new();
    let scheme = NamingScheme::new(1);
    assert!(validate_schemes(&[scheme.clone().split_into(&[1, 2])], &tables).is_ok());
    assert!(matches!(
        validate_schemes(&[scheme.split_into(&[1, 1])], &tables),
        Err(Error::Schema(
            "a naming scheme's split rule repeats a discriminator"
        ))
    ));
}
