use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};
use worth_exec::{issue_root_work, unbounded_budget, uncancellable_token};
use worth_ptree::Aabb;
use worth_relational::{cell, Draft, RowChange, RowKey, RowSpace, Scope, AUTHORED};

#[test]
fn sequential_cold_before_images_cost_one_tree_walk() {
    let db = Race::new(Schema::builder().table(MEMBER).build().unwrap());
    let pages = &db.genesis.pages;
    pages.activate(&db.store).unwrap();
    let mut rows = RowSpace::new(pages);
    let changes: Vec<_> = (1..=4096)
        .map(|i| RowChange {
            key: RowKey::new(Scope::Branch, 1, EntityId::new(MEMBER, i, 0), SCORE),
            before: None,
            after: Some(cell(vec![Value::UInt(i)])),
            phase: AUTHORED,
        })
        .collect();
    let stamp = Stamp::new(RecoveryEpoch::FIRST, CommitSeq::new(1));
    rows.apply(&changes, stamp).unwrap();
    let tree = rows.tree().flush().unwrap();
    let nodes = tree.visit(.., |_| true, |_, _| {}).unwrap() as u64;
    let mut draft = Draft::new(RowSpace::from_tree(tree));
    for change in &changes {
        draft.delete(change.key).unwrap();
    }
    let before = pages.loads();
    let actual = draft.changes().unwrap();
    let loads = pages.loads() - before;
    assert_eq!(actual.len(), changes.len());
    for (change, old) in actual.iter().zip(&changes) {
        assert_eq!(
            change.before.as_ref().unwrap().cell(),
            old.after.as_ref().unwrap()
        );
    }
    assert!(loads <= nodes, "nodes={nodes}, loads={loads}");
}

#[test]
fn an_unchanged_cold_grid_answers_both_the_fence_and_evaluator_once() {
    let grid = SchemaAspectId::new(45);
    let db = Race::new(
        Schema::builder()
            .table(MEMBER)
            .aspect(AspectDecl::fields(grid, MEMBER, &[FieldPolicy::Open; 6]))
            .index(IndexDecl::Spatial { aspect: grid })
            .build()
            .unwrap(),
    );
    db.genesis.pages.activate(&db.store).unwrap();
    let scope = ScopeKey::__from_raw_storage(1);
    let root = db.seeded(scope, |tx| {
        for i in [1, 3] {
            let id = EntityId::new(MEMBER, i, 0);
            tx.insert(id, i, scope).unwrap();
            tx.put(id, grid, vec![Value::Int(i as i64); 6]).unwrap();
        }
    });
    let root = ranked_probes::cold(&root);
    let mut tx = db.begin_as(actor(), &root, 2);
    let query = IndexQuery::Spatial(Aabb::new([2; 3], [2; 3]).unwrap());
    let mut reader = tx.field_reader().unwrap();
    let before = root.pages.loads();
    assert!(reader.probe(grid, query.clone(), None).unwrap().is_empty());
    let loads = root.pages.loads() - before;
    assert_eq!(loads, 1);

    // A wave has separate IndexSets sharing the same immutable slot.
    let work = issue_root_work(
        ExecutionRequestPolicy::Serial,
        unbounded_budget(),
        uncancellable_token(),
    );
    tx.edit_fields(
        &work,
        &[()],
        |_, mut view, ()| {
            let before = root.pages.loads();
            assert!(view.probe(grid, query.clone(), None)?.is_empty());
            Ok::<_, Error>(root.pages.loads() - before)
        },
        |_, wave_loads| {
            assert_eq!(wave_loads, loads);
            Ok(())
        },
    )
    .unwrap();
}

#[test]
fn independent_field_edits_check_only_their_own_dependencies() {
    let db = Race::new(
        Schema::builder()
            .table(MEMBER)
            .aspect(AspectDecl::field(SCORE, MEMBER, FieldPolicy::Open))
            .build()
            .unwrap(),
    );
    let scope = ScopeKey::__from_raw_storage(1);
    let ids: Vec<_> = (1..=5000).map(|i| EntityId::new(MEMBER, i, 0)).collect();
    let root = db.seeded(scope, |tx| {
        for &id in &ids {
            tx.insert(id, id.slot(), scope).unwrap();
        }
    });
    for size in [5000, 500] {
        let mut tx = db.begin_as(actor(), &root, 2);
        let work = issue_root_work(
            ExecutionRequestPolicy::Automatic(4.try_into().unwrap()),
            unbounded_budget(),
            uncancellable_token(),
        );
        let runs = AtomicUsize::new(0);
        tx.edit_fields(
            &work,
            &ids[..size],
            |_, mut view, &id| {
                runs.fetch_add(1, Ordering::Relaxed);
                assert_eq!(view.get(id, SCORE)?, None);
                Ok::<_, Error>(id)
            },
            |mut stage, id| stage.put(id, SCORE, vec![Value::UInt(id.slot())]),
        )
        .unwrap();
        let checks = tx.field_conflict_checks();
        assert_eq!(runs.into_inner(), size);
        assert!(
            checks >= size - 1 && checks < size * 8,
            "edits={size} checks={checks}"
        );
    }
}

#[test]
fn disjoint_grid_misses_prune_and_a_late_hit_retries_against_the_prefix() {
    let grid = SchemaAspectId::new(45);
    let db = Race::new(
        Schema::builder()
            .table(MEMBER)
            .aspect(AspectDecl::fields(grid, MEMBER, &[FieldPolicy::Open; 6]))
            .index(IndexDecl::Spatial { aspect: grid })
            .build()
            .unwrap(),
    );
    let scope = ScopeKey::__from_raw_storage(1);
    let id = |i| EntityId::new(MEMBER, i, 0);
    let root = db.seeded(scope, |tx| {
        for i in 1..=1024 {
            tx.insert(id(i), i, scope).unwrap();
        }
    });
    let mut tx = db.begin_as(actor(), &root, 2);
    let work = issue_root_work(
        ExecutionRequestPolicy::Automatic(4.try_into().unwrap()),
        unbounded_budget(),
        uncancellable_token(),
    );
    let items = (1..=1024).chain([1]).collect::<Vec<_>>();
    let runs = AtomicUsize::new(0);
    let mut hits = Vec::new();
    tx.edit_fields(
        &work,
        &items,
        |_, mut view, &i| {
            runs.fetch_add(1, Ordering::Relaxed);
            let p = [i as i64 * 2 - 1024; 3];
            let query = IndexQuery::Spatial(Aabb::new(p, p).unwrap());
            Ok::<_, Error>((i, p, view.probe(grid, query, None)?))
        },
        |mut stage, (i, p, found)| {
            hits.extend(found);
            stage.put(id(i), grid, vec![Value::Int(p[0]); 6])
        },
    )
    .unwrap();
    assert_eq!(hits, [id(1)]);
    assert_eq!(runs.into_inner(), items.len() + 1);
    let checks = tx.field_conflict_checks();
    assert!(checks < items.len() * 8, "region nodes={checks}");
}
