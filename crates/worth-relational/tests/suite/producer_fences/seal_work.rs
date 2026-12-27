//! Work owed by a fixed edit as unrelated declarations grow.
use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

#[test]
fn an_unchanged_draft_shares_one_ordered_change_image_until_the_next_write() {
    let db = Race::new(members().build().unwrap());
    let mut tx = db.begin(&db.genesis, 1);
    let row = tx.create(MEMBER, 0, ScopeKey::DEFAULT).unwrap();
    tx.put(row, SCORE, vec![Value::Int(1)]).unwrap();
    let first = tx.branch_draft().changes().unwrap();
    let same = tx.branch_draft().changes().unwrap();
    assert!(!first.is_empty());
    assert_eq!(first.as_ptr(), same.as_ptr());
    tx.put(row, SCORE, vec![Value::Int(2)]).unwrap();
    let next = tx.branch_draft().changes().unwrap();
    assert_ne!(first, next);
    assert!(next.windows(2).all(|p| p[0].key < p[1].key));
    tx.remove(row, SCORE).unwrap();
    assert!(!tx
        .branch_draft()
        .changes()
        .unwrap()
        .iter()
        .any(|c| c.key.aspect() == SCORE));
}

#[test]
fn settlement_feeds_postings_without_extracting_discarded_crossings() {
    for width in [4, 40] {
        let calls = Arc::new(AtomicUsize::new(0));
        let count = calls.clone();
        let mut builder = Schema::builder()
            .table(MEMBER)
            .aspect(AspectDecl::field(SCORE, MEMBER, FieldPolicy::Open))
            .aspect(AspectDecl::field(WINNER, MEMBER, FieldPolicy::Open))
            .derived(
                DerivedDecl::tracked(WINNER, |_, _| Ok(DerivedOutput::Absent))
                    .reads_authored_indexes(),
            )
            .index(IndexDecl::Multikey { aspect: SCORE })
            .extract(
                SCORE,
                worth_relational::Extractor::new(move |row| {
                    count.fetch_add(1, Ordering::Relaxed);
                    Ok(row.fields().to_vec())
                }),
            );
        for i in 100..100 + width {
            let aspect = SchemaAspectId::new(i);
            builder = builder
                .aspect(AspectDecl::field(aspect, MEMBER, FieldPolicy::Open))
                .index(IndexDecl::Ordered { aspect, field: 0 })
                .relation(RelationDecl::new(i, MEMBER, MEMBER));
        }
        let db = Race::new(builder.build().unwrap());
        let scope = ScopeKey::named("indexed");
        let base = db.seeded(scope, |_| {});
        let mut tx = db.begin(&base, 2);
        let mut rows = Vec::new();
        for n in 0..8 {
            let row = tx.create(MEMBER, 0, scope).unwrap();
            tx.put(row, SCORE, vec![Value::Int(n)]).unwrap();
            rows.push((row, n));
        }
        let prepared = db.seal(tx);
        // Posting and graph invalidation each need the new keys. Building
        // another image for a prefix with no speculative readers adds a third pass.
        assert!(calls.load(Ordering::Relaxed) <= 2 * rows.len());
        let root = db.publish(&base, &prepared, 2);
        let view = worth_relational::ReadView::at(db.schema.clone(), root, actor().unwrap(), None)
            .unwrap();
        for (row, n) in rows {
            assert_eq!(view.probe_exact(SCORE, &Value::Int(n)).unwrap(), [row]);
        }
    }
}

#[test]
fn identified_edges_follow_each_rewrite_before_graph_reads_and_after_publication() {
    let mut builder = Schema::builder()
        .table(MEMBER)
        .table(TEAM)
        .aspect(AspectDecl::fields(OWNER, TEAM, &[FieldPolicy::Open; 2]))
        .aspect(AspectDecl::field(SCORE, TEAM, FieldPolicy::Open));
    for kind in 1..=64 {
        let relation = RelationDecl::new(kind, MEMBER, MEMBER);
        builder = builder.relation(if kind == VIA {
            relation.identified_by(OWNER)
        } else {
            relation
        });
    }
    let db = Race::new(builder.build().unwrap());
    let mut tx = db.begin(&db.genesis, 1);
    let source = tx.create(MEMBER, 0, ScopeKey::DEFAULT).unwrap();
    let a = tx.create(MEMBER, 0, ScopeKey::DEFAULT).unwrap();
    let b = tx.create(MEMBER, 0, ScopeKey::DEFAULT).unwrap();
    let edge = tx.create(TEAM, 0, ScopeKey::DEFAULT).unwrap();
    for target in [a, b, a, b] {
        tx.put(
            edge,
            OWNER,
            vec![Value::Entity(source), Value::Entity(target)],
        )
        .unwrap();
        tx.put(edge, SCORE, vec![Value::Int(1)]).unwrap();
        assert_eq!(tx.targets(VIA, source).unwrap(), [target]);
        assert!(tx.targets(VIA + 1, source).unwrap().is_empty());
    }
    let root = db.publish(&db.genesis, &db.seal(tx), 1);
    let mut next = db.begin(&root, 2);
    assert_eq!(next.targets(VIA, source).unwrap(), [b]);
    next.remove(edge, OWNER).unwrap();
    assert!(next.targets(VIA, source).unwrap().is_empty());
}

#[test]
fn validated_index_slots_still_refuse_an_incompatible_schema_of_the_same_width() {
    let db = Race::new(members().build().unwrap());
    let head = db.genesis.head(MAIN).unwrap();
    let indexes = &head.snapshot.indexes;
    let other = Schema::builder()
        .table(MEMBER)
        .aspect(AspectDecl::field(SCORE, MEMBER, FieldPolicy::Open))
        .index(IndexDecl::Multikey { aspect: SCORE })
        .build()
        .unwrap();
    indexes.check_slots(&db.schema).unwrap();
    assert!(matches!(
        indexes.check_slots(&other),
        Err(Error::Corrupt(_))
    ));
    indexes.check_slots(&db.schema).unwrap();
}
