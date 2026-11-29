use super::WorthQueryApplicationObservedFact as Fact;
use worth_foundational::facade::{
    AspectFieldLocator, AspectKey, CanonicalFieldPath, FieldKey, LocatorAuthority,
};
use worth_relational::facade::{
    identity::{EntityId, KindId, PartitionId, VersionId},
    runtime::RelationalAdjacencyDirection,
};

fn field_fact(entity_id: EntityId, aspect: &str, field: &str) -> Fact {
    Fact::SourceFieldRevision {
        entity_id,
        locator: AspectFieldLocator::new(
            LocatorAuthority::Authoritative,
            AspectKey::new(aspect).expect("valid aspect"),
            CanonicalFieldPath::single(FieldKey::new(field).expect("valid field")),
        ),
        native_revision: None,
    }
}

#[test]
fn structural_source_merge_key_matches_dependency_key_for_same_variant_facts() {
    let e1 = EntityId::new(PartitionId::main(), 1, 1);
    let e2 = EntityId::new(PartitionId::main(), 2, 1);
    let (f1, f2, f3) = (
        field_fact(e1, "task", "status"),
        field_fact(e1, "task", "status"),
        field_fact(e1, "task", "due"),
    );
    assert!(f1.same_source_merge_key(&f2) && f1.dependency_key() == f2.dependency_key());
    assert!(!f1.same_source_merge_key(&f3) && f1.dependency_key() != f3.dependency_key());
    let (sep_l, sep_r) = (field_fact(e1, "a/b", "c"), field_fact(e1, "a", "b/c"));
    assert_eq!(sep_l.dependency_key(), sep_r.dependency_key());
    assert!(sep_l.same_source_merge_key(&sep_r));

    let adj = |anchor, rev, limit| {
        Fact::SourceAdjacencyRevision {
        relation_kind: KindId::new(9),
        anchor,
        direction: RelationalAdjacencyDirection::Outgoing,
        native_revision: Some(VersionId(rev)),
        comparison_work_limit: limit,
        endpoints: crate::domain_computation::primary_graph::WorthQueryApplicationSourceAdjacencyEndpoints::empty(),
    }
    };
    assert!(adj(e1, 1, 4).same_source_merge_key(&adj(e1, 2, 8)));
    assert!(!adj(e1, 1, 4).same_source_merge_key(&adj(e2, 1, 4)));
    assert!(!adj(e1, 1, 4).same_source_merge_key(&f1));
}
