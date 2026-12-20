//! Declaration checks without a running home.
#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet};
use worth_authz::{Ability, Hop, PathRule, RebacPolicy, RelationKind, Rights};
use worth_id::{SchemaAspectId, TableId};
use worth_schema::{
    validate_authority, validate_schemes, validate_shapes, Error, NamingScheme, RelationDecl,
};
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

#[test]
fn authority_rejects_reserved_record_reference_relation_kind() {
    let reserved = RelationKind::new(u32::MAX);
    let read = Rights::of(&[Ability::Read]);
    let policies = [
        RebacPolicy::new().inherit_through(reserved),
        RebacPolicy::new().deny_on_relation(reserved, read),
        RebacPolicy::new().path(PathRule::allow(read).hop(Hop::out(reserved))),
    ];
    let (tables, aspects) = (BTreeSet::new(), BTreeMap::new());
    for policy in policies {
        assert!(matches!(
            validate_authority(None, &tables, &policy, &aspects),
            Err(Error::Schema(
                "a policy rule cannot use the reserved record-reference relation"
            ))
        ));
    }
}

#[test]
fn shape_validation_rejects_reserved_record_reference_relation_decl() {
    let node = TableId::new(1);
    let tables = BTreeSet::from([node]);
    let aspects = BTreeMap::new();
    let relations = BTreeMap::from([(u32::MAX, RelationDecl::new(u32::MAX, node, node))]);
    assert!(matches!(
        validate_shapes(&tables, &aspects, &relations, SchemaAspectId::new(0)),
        Err(Error::Schema(
            "relation kind u32::MAX is reserved for record references"
        ))
    ));
}
