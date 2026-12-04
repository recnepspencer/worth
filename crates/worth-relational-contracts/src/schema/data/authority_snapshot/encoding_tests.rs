//! The positional snapshot wire: exact shape, primary-schema interning,
//! canonical refusals, and the conformance vectors of
//! `specs/lean/schema_authority_interning`.
use super::*;
use crate::content::schema::RelationalContentSchemaSnapshot;

fn entity(kind_id: u32, schema: &str, version: u32) -> SchemaAuthorityKindSnapshot {
    SchemaAuthorityKindSnapshot {
        kind_id: KindId(kind_id),
        kind_name: format!("kind-{kind_id}"),
        schema_id: SchemaId(schema.to_owned()),
        schema_version_id: SchemaVersionId(version),
        aspect_plan_revision: AspectContractPlanRevision(u128::from(kind_id)),
    }
}

fn relation(kind_id: u32, schema: &str, version: u32) -> SchemaAuthorityRelationSnapshot {
    SchemaAuthorityRelationSnapshot {
        kind_id: KindId(kind_id),
        kind_name: format!("relation-{kind_id}"),
        schema_id: SchemaId(schema.to_owned()),
        schema_version_id: SchemaVersionId(version),
        aspect_plan_revision: AspectContractPlanRevision(7),
        relation_integrity_plan_revision: RelationIntegrityPlanRevision(9),
        cross_context_policy: CrossContextPolicy::SchemaControlled,
        cascade_delete_policy: CascadeDeletePolicy::CascadeDeleteRelations,
    }
}

fn parts(
    primary: Option<(&str, u32)>,
    entity_kinds: Vec<SchemaAuthorityKindSnapshot>,
    relation_kinds: Vec<SchemaAuthorityRelationSnapshot>,
) -> SchemaAuthoritySnapshotParts {
    SchemaAuthoritySnapshotParts {
        primary_schema_id: primary.map(|(schema, _)| SchemaId(schema.to_owned())),
        primary_schema_version_id: primary.map(|(_, version)| SchemaVersionId(version)),
        entity_kinds,
        relation_kinds,
        derived_relations: Vec::new(),
        projected_member_domains: Vec::new(),
        content_formats: Default::default(),
        persistent_name_schemes: Vec::new(),
        kind_name_schemes: Vec::new(),
    }
}

type Schema<'a> = Option<(&'a str, u32)>;
type EntityWire<'a> = (u32, &'a str, Schema<'a>, u128);
type RelationWire<'a> = (u32, &'a str, Schema<'a>, u128, u128, u8, u8);

/// Independently written wire bytes under the frames' named configuration:
/// plain tuples, no snapshot codec.
fn handwritten(
    primary: Option<(&str, u32)>,
    kinds: &[EntityWire<'_>],
    relations: &[RelationWire<'_>],
) -> Vec<u8> {
    let empty: [(); 0] = [];
    rmp_serde::to_vec_named(&(
        primary.map(|(schema, _)| schema),
        primary.map(|(_, version)| version),
        kinds,
        relations,
        empty,
        empty,
        RelationalContentSchemaSnapshot::default(),
        empty,
        empty,
    ))
    .unwrap()
}

fn decode(bytes: &[u8]) -> Result<SchemaAuthoritySnapshotParts, String> {
    rmp_serde::from_slice(bytes).map_err(|error| error.to_string())
}

#[test]
fn primary_schema_kinds_write_no_schema_identity_and_round_trip_in_every_codec() {
    let snapshot: SchemaAuthoritySnapshot = parts(
        Some(("s", 0)),
        vec![entity(1, "s", 0), entity(2, "t", 0), entity(3, "s", 1)],
        vec![relation(4, "s", 0), relation(5, "t", 3)],
    )
    .into();
    let named = rmp_serde::to_vec_named(&snapshot).unwrap();
    assert_eq!(
        named,
        handwritten(
            Some(("s", 0)),
            &[
                (1, "kind-1", None, 1),
                (2, "kind-2", Some(("t", 0)), 2),
                (3, "kind-3", Some(("s", 1)), 3),
            ],
            &[
                (4, "relation-4", None, 7, 9, 1, 1),
                (5, "relation-5", Some(("t", 3)), 7, 9, 1, 1),
            ],
        )
    );
    for bytes in [named, rmp_serde::to_vec(&snapshot).unwrap()] {
        let restored: SchemaAuthoritySnapshot = rmp_serde::from_slice(&bytes).unwrap();
        assert_eq!(*restored, *snapshot);
        assert_eq!(restored.digest(), snapshot.digest());
    }
    let json: SchemaAuthoritySnapshot =
        serde_json::from_slice(&serde_json::to_vec(&snapshot).unwrap()).unwrap();
    assert_eq!(*json, *snapshot);
}

#[test]
fn primary_schema_identity_is_written_once_however_many_kinds_share_it() {
    let encoded = |schema: &str, kinds: u32| {
        let snapshot = parts(
            Some((schema, 1)),
            (1..=kinds).map(|kind| entity(kind, schema, 1)).collect(),
            (1..=kinds)
                .map(|kind| relation(100 + kind, schema, 1))
                .collect(),
        );
        rmp_serde::to_vec_named(&snapshot).unwrap().len()
    };
    let short = "s".repeat(40);
    let long = "s".repeat(240);
    for kinds in [1, 10, 50] {
        // 40 -> 240 bytes changes only the primary slot's text (both `str8`).
        assert_eq!(encoded(&long, kinds) - encoded(&short, kinds), 200);
    }
}

#[test]
fn a_kind_naming_the_primary_schema_or_lacking_one_is_refused() {
    let explicit = handwritten(Some(("s", 0)), &[(1, "kind-1", Some(("s", 0)), 1)], &[]);
    assert!(decode(&explicit)
        .unwrap_err()
        .contains("repeats the primary schema"));
    let explicit_relation = handwritten(
        Some(("s", 0)),
        &[],
        &[(4, "relation-4", Some(("s", 0)), 7, 9, 1, 1)],
    );
    assert!(decode(&explicit_relation)
        .unwrap_err()
        .contains("repeats the primary schema"));
    let orphan = handwritten(None, &[(1, "kind-1", None, 1)], &[]);
    assert!(decode(&orphan)
        .unwrap_err()
        .contains("without a primary schema"));
    let unknown_tag = handwritten(Some(("s", 0)), &[], &[(4, "relation-4", None, 7, 9, 3, 1)]);
    assert!(decode(&unknown_tag).unwrap_err().contains("policy tag"));
}

#[test]
fn a_snapshot_or_kind_with_a_missing_or_added_slot_is_refused() {
    let empty: [(); 0] = [];
    let short = rmp_serde::to_vec(&(Some("s"), Some(0_u32), empty, empty)).unwrap();
    assert!(decode(&short).is_err());
    let long = rmp_serde::to_vec(&(
        Some("s"),
        Some(0_u32),
        empty,
        empty,
        empty,
        empty,
        RelationalContentSchemaSnapshot::default(),
        empty,
        empty,
        empty,
    ))
    .unwrap();
    assert!(decode(&long).is_err());
    let long_kind = rmp_serde::to_vec(&(
        Some("s"),
        Some(0_u32),
        [(1_u32, "kind-1", Option::<(&str, u32)>::None, 1_u128, 0_u8)],
        empty,
        empty,
        empty,
        RelationalContentSchemaSnapshot::default(),
        empty,
        empty,
    ))
    .unwrap();
    assert!(decode(&long_kind).is_err());
}

/// `SchemaAuthorityInterning.lean` vectors: the primary is `([5], 0)`.
#[test]
fn schema_interning_matches_lean_conformance_vectors() {
    let primary = Some((&SchemaId("5".into()), SchemaVersionId(0)));
    let member = SchemaId("5".into());
    let foreign = SchemaId("6".into());
    // Vector 1: a member writes nothing, a foreign kind writes its pair.
    assert_eq!(
        encoding::schema_ref(primary, &member, SchemaVersionId(0)),
        None
    );
    assert_eq!(
        encoding::schema_ref(primary, &foreign, SchemaVersionId(0)),
        Some((&foreign, SchemaVersionId(0)))
    );
    assert_eq!(
        encoding::schema_ref(primary, &member, SchemaVersionId(1)),
        Some((&member, SchemaVersionId(1)))
    );
    // Vector 2: resolution restores both, and refuses the primary written out.
    assert_eq!(
        decoding::resolve_schema(primary, None),
        Ok((member.clone(), SchemaVersionId(0)))
    );
    assert_eq!(
        decoding::resolve_schema(primary, Some((foreign.clone(), SchemaVersionId(0)))),
        Ok((foreign.clone(), SchemaVersionId(0)))
    );
    assert!(decoding::resolve_schema(primary, Some((member, SchemaVersionId(0)))).is_err());
    // Vector 3: without a primary every kind writes its pair; nil is refused.
    assert_eq!(
        encoding::schema_ref(None, &foreign, SchemaVersionId(0)),
        Some((&foreign, SchemaVersionId(0)))
    );
    assert!(decoding::resolve_schema(None, None).is_err());
}
